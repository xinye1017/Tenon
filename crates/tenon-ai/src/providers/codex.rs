//! Codex App Server。协议以 `codex app-server generate-ts`（0.180.0）的输出为准，见 ADR 0003。

mod user_config;

use std::{
    collections::{HashMap, VecDeque},
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, sync_channel},
    thread,
    time::{Duration, Instant},
};

use serde_json::{Value, json};

use user_config::UserConfig;

use super::{Patience, STALL_AFTER};
use crate::{
    executable,
    provider::{
        AgentProvider, Approval, Availability, Capabilities, Command, Decision, Detection,
        EVENT_CAPACITY, Error, Event, INPUT_CAPACITY, Input, Result, Session, SessionConfig, Usage,
    },
    redact::Redactor,
    rpc::{Connection, Dialect, Message},
};

const INSTALL_HINT: &str =
    "请运行 npm install -g @openai/codex，或在 settings.toml 的 [executables] 中指定 codex 的路径";
const LOGIN_HINT: &str = "请在终端运行 codex login";
/// 验证过的最低版本；app-server 仍是实验接口，更早的版本可能不兼容。
const MINIMUM_VERSION: (u32, u32, u32) = (0, 180, 0);
const QUERY_TIMEOUT: Duration = Duration::from_secs(20);
const CLOSE_TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Debug, Default)]
pub struct CodexProvider {
    configured: Option<PathBuf>,
}

impl CodexProvider {
    pub fn new(configured: Option<PathBuf>) -> Self {
        Self { configured }
    }

    fn executable(&self) -> Option<PathBuf> {
        executable::find("codex", self.configured.as_deref())
    }
}

impl AgentProvider for CodexProvider {
    fn id(&self) -> &'static str {
        "codex"
    }

    fn name(&self) -> &'static str {
        "Codex"
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            approvals: true,
            usage: true,
        }
    }

    fn install_command(&self) -> Option<&'static str> {
        Some("npm install -g @openai/codex@latest")
    }

    fn detect(&self) -> Detection {
        super::detect(
            self.executable(),
            INSTALL_HINT,
            MINIMUM_VERSION,
            query_status,
        )
    }

    fn start_session(&self, config: SessionConfig) -> Result<Session> {
        let executable = self.executable().ok_or_else(|| Error::NotInstalled {
            program: "Codex".into(),
            hint: INSTALL_HINT.into(),
        })?;
        let launch = |error: std::io::Error| Error::Launch {
            program: executable.display().to_string(),
            message: error.to_string(),
        };
        let (input, inputs) = sync_channel(INPUT_CAPACITY);
        let (events, receiver) = async_channel::bounded(EVENT_CAPACITY);
        let connection = Connection::spawn(
            std::process::Command::new(&executable)
                .arg("app-server")
                .current_dir(&config.working_directory),
            Dialect::Bare,
            input.clone(),
        )
        .map_err(launch)?;
        thread::Builder::new()
            .name("codex-session".into())
            .spawn(move || Worker::new(connection, config, events).run(&inputs))
            .map_err(launch)?;
        Ok(Session::new(input, receiver))
    }
}

/// `codex login status` 不考虑第三方接口，因此与会话一样询问 App Server。
fn query_status(executable: &Path) -> (Availability, Option<String>) {
    let Some((config, account)) = query(executable) else {
        return (Availability::Unknown, None);
    };
    let availability = match unusable(&config, &account) {
        Some(Unusable::MissingKey(reason)) => Availability::Misconfigured { reason },
        Some(Unusable::SignedOut) => Availability::Unauthenticated {
            hint: LOGIN_HINT.into(),
        },
        None => Availability::Ready,
    };
    (availability, Some(config.summary()))
}

fn query(executable: &Path) -> Option<(UserConfig, Value)> {
    let (input, inputs) = sync_channel(INPUT_CAPACITY);
    let directory = std::env::temp_dir();
    let mut command = std::process::Command::new(executable);
    command.arg("app-server").current_dir(&directory);
    let mut connection = Connection::spawn(&mut command, Dialect::Bare, input).ok()?;
    let deadline = Instant::now() + QUERY_TIMEOUT;
    let mut ask = |method: &str, params: Value| {
        let expected = connection.request(method, params).ok()?;
        loop {
            match inputs.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                Ok(Input::Message(Message::Response { id, result })) if id == expected => {
                    return result.ok();
                }
                Ok(Input::Message(_)) => {}
                _ => return None,
            }
        }
    };
    let answers = ask("initialize", initialize_params()).and_then(|_| {
        let config = ask("config/read", config_params(&directory))?;
        Some((
            UserConfig::new(&config),
            ask("account/read", account_params())?,
        ))
    });
    connection.close(CLOSE_TIMEOUT);
    answers
}

enum Unusable {
    MissingKey(String),
    SignedOut,
}

fn unusable(config: &UserConfig, account: &Value) -> Option<Unusable> {
    if let Some(name) = config.missing_key() {
        return Some(Unusable::MissingKey(format!(
            "config.toml 要求从环境变量 {name} 取得密钥，但没有设置它"
        )));
    }
    (account["account"].is_null() && account["requiresOpenaiAuth"] == true)
        .then_some(Unusable::SignedOut)
}

fn initialize_params() -> Value {
    json!({
        "clientInfo": {
            "name": "tenon",
            "title": "Tenon",
            "version": env!("CARGO_PKG_VERSION"),
        },
        "capabilities": null,
    })
}

fn config_params(directory: &Path) -> Value {
    json!({ "includeLayers": false, "excludeOrigins": true, "cwd": directory })
}

fn account_params() -> Value {
    json!({ "refreshToken": false })
}

enum Call {
    Initialize,
    Config,
    Account,
    StartThread,
    StartTurn,
    Interrupt,
}

enum Turn {
    Idle,
    /// 已发送 `turn/start`，还不知道编号；`cancelled` 表示得到编号后立即中断。
    Starting {
        cancelled: bool,
    },
    Running(String),
}

/// 会话结束的原因；`None` 表示界面主动关闭。
type End = Option<String>;

struct Worker {
    connection: Connection,
    config: SessionConfig,
    user: UserConfig,
    redactor: Redactor,
    patience: Patience,
    /// Codex 正在重试时报告的最近一次错误。
    retrying: Option<String>,
    events: async_channel::Sender<Event>,
    calls: HashMap<i64, Call>,
    thread: Option<String>,
    turn: Turn,
    /// 会话就绪前提交的问题。
    queue: VecDeque<String>,
    approvals: HashMap<String, Value>,
    next_approval: u64,
}

impl Worker {
    fn new(
        connection: Connection,
        config: SessionConfig,
        events: async_channel::Sender<Event>,
    ) -> Self {
        Self {
            connection,
            config,
            user: UserConfig::default(),
            redactor: Redactor::default(),
            patience: Patience::new(STALL_AFTER),
            retrying: None,
            events,
            calls: HashMap::new(),
            thread: None,
            turn: Turn::Idle,
            queue: VecDeque::new(),
            approvals: HashMap::new(),
            next_approval: 0,
        }
    }

    fn run(mut self, inputs: &Receiver<Input>) {
        let Err(end) = self.serve(inputs) else { return };
        if let Some(reason) = end {
            let _ = self
                .events
                .send_blocking(Event::Disconnected(self.redactor.apply(&reason)));
        }
        self.connection.close(CLOSE_TIMEOUT);
    }

    fn serve(&mut self, inputs: &Receiver<Input>) -> Result<(), End> {
        self.call(Call::Initialize, "initialize", initialize_params())?;
        loop {
            let running = !matches!(self.turn, Turn::Idle);
            let waiting = self.thread.is_none() || (running && self.approvals.is_empty());
            match self.patience.next(inputs, waiting).map_err(|_| None)? {
                None => self.stalled()?,
                Some(Input::Command(command)) => self.command(command)?,
                Some(Input::Message(message)) => self.message(message)?,
                Some(Input::Closed) => return Err(Some("Codex 进程已退出".into())),
            }
        }
    }

    fn stalled(&self) -> Result<(), End> {
        let stage = if self.thread.is_some() {
            "等待模型回复"
        } else {
            "启动会话"
        };
        let mut diagnostics = format!("{}；{}", self.user.summary(), self.user.diagnostics());
        if let Some(error) = &self.retrying {
            diagnostics.push_str(&format!("；最近的错误：{error}"));
        }
        let message = self.patience.message("Codex", stage, &diagnostics);
        self.emit(Event::Stalled(self.redactor.apply(&message)))
    }

    fn emit(&self, event: Event) -> Result<(), End> {
        self.events.send_blocking(event).map_err(|_| None)
    }

    fn call(&mut self, call: Call, method: &str, params: Value) -> Result<(), End> {
        let id = self.connection.request(method, params).map_err(broken)?;
        self.calls.insert(id, call);
        Ok(())
    }

    fn command(&mut self, command: Command) -> Result<(), End> {
        match command {
            Command::Send(prompt) if self.thread.is_some() => self.start_turn(&prompt),
            Command::Send(prompt) => {
                self.queue.push_back(prompt);
                Ok(())
            }
            Command::Cancel => self.cancel(),
            Command::Respond { id, decision } => self.respond(&id, decision),
            Command::Close => Err(None),
        }
    }

    fn start_turn(&mut self, prompt: &str) -> Result<(), End> {
        self.turn = Turn::Starting { cancelled: false };
        self.patience.restart();
        self.retrying = None;
        let params = json!({
            "threadId": self.thread,
            "input": [{ "type": "text", "text": prompt, "text_elements": [] }],
        });
        self.call(Call::StartTurn, "turn/start", params)
    }

    fn cancel(&mut self) -> Result<(), End> {
        match &mut self.turn {
            Turn::Idle if self.queue.is_empty() => Ok(()),
            Turn::Idle => {
                self.queue.clear();
                self.emit(Event::Cancelled)
            }
            Turn::Starting { cancelled } => {
                *cancelled = true;
                Ok(())
            }
            Turn::Running(_) => self.interrupt(),
        }
    }

    fn interrupt(&mut self) -> Result<(), End> {
        let Turn::Running(turn) = &self.turn else {
            return Ok(());
        };
        let params = json!({ "threadId": self.thread, "turnId": turn });
        self.call(Call::Interrupt, "turn/interrupt", params)
    }

    fn respond(&mut self, id: &str, decision: Decision) -> Result<(), End> {
        let Some(request) = self.approvals.remove(id) else {
            return Ok(());
        };
        let decision = match decision {
            Decision::Approve => "accept",
            Decision::Deny => "decline",
        };
        self.connection
            .respond(&request, json!({ "decision": decision }))
            .map_err(broken)
    }

    fn message(&mut self, message: Message) -> Result<(), End> {
        match message {
            Message::Response { id, result } => match self.calls.remove(&id) {
                Some(call) => self.response(&call, result),
                None => Ok(()),
            },
            Message::Request { id, method, params } => self.request(id, &method, &params),
            Message::Notification { method, params } => self.notification(&method, &params),
            Message::Malformed { .. } => Ok(()),
        }
    }

    fn response(&mut self, call: &Call, result: Result<Value, Value>) -> Result<(), End> {
        let result = result.map_err(|error| {
            self.redactor
                .apply(error["message"].as_str().unwrap_or("未知错误"))
        });
        match (call, result) {
            (Call::Initialize, Ok(_)) => {
                self.connection
                    .notify("initialized", None)
                    .map_err(broken)?;
                let params = config_params(&self.config.working_directory);
                self.call(Call::Config, "config/read", params)
            }
            (Call::Config, Ok(response)) => {
                self.user = UserConfig::new(&response);
                self.redactor = self.user.redactor();
                self.call(Call::Account, "account/read", account_params())
            }
            (Call::Account, Ok(account)) => {
                match unusable(&self.user, &account) {
                    Some(Unusable::MissingKey(reason)) => return Err(Some(reason)),
                    Some(Unusable::SignedOut) => {
                        return Err(Some(format!("Codex 尚未登录。{LOGIN_HINT}，然后新建会话")));
                    }
                    None => {}
                }
                let params = thread_params(&self.config, &self.user);
                self.call(Call::StartThread, "thread/start", params)
            }
            (Call::StartThread, Ok(response)) => {
                let Some(id) = response["thread"]["id"].as_str() else {
                    return Err(Some("Codex 返回了无法识别的会话".into()));
                };
                self.thread = Some(id.to_owned());
                if let Some(model) = response["model"].as_str() {
                    self.emit(Event::ModelSelected(model.to_owned()))?;
                }
                self.emit(Event::SessionReady)?;
                match self.queue.pop_front() {
                    Some(prompt) => self.start_turn(&prompt),
                    None => Ok(()),
                }
            }
            (Call::StartTurn, Ok(response)) => {
                let Turn::Starting { cancelled } = self.turn else {
                    return Ok(());
                };
                self.turn = Turn::Running(
                    response["turn"]["id"]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned(),
                );
                if cancelled { self.interrupt() } else { Ok(()) }
            }
            // 结果由 `turn/completed` 报告；失败通常是因为本轮刚好结束。
            (Call::Interrupt, _) => Ok(()),
            (Call::StartTurn, Err(message)) => {
                self.turn = Turn::Idle;
                self.emit(Event::Error(message))
            }
            (_, Err(message)) => Err(Some(message)),
        }
    }

    fn request(&mut self, id: Value, method: &str, params: &Value) -> Result<(), End> {
        if method == "item/permissions/requestApproval" {
            // Tenon 不提供扩大权限；协议没有拒绝选项，授予空权限等同于拒绝。
            return self
                .connection
                .respond(&id, json!({ "permissions": {}, "scope": "turn" }))
                .map_err(broken);
        }
        let Some((title, detail)) = describe_approval(method, params) else {
            return self
                .connection
                .reject(&id, "Tenon 不支持此请求")
                .map_err(broken);
        };
        self.next_approval += 1;
        let key = self.next_approval.to_string();
        self.approvals.insert(key.clone(), id);
        self.emit(Event::ApprovalRequested(Approval {
            id: key,
            title,
            detail,
        }))
    }

    fn notification(&mut self, method: &str, params: &Value) -> Result<(), End> {
        // 子会话的输出不属于当前对话。
        if params["threadId"].is_string() && params["threadId"].as_str() != self.thread.as_deref() {
            return Ok(());
        }
        // 用户消息由 Codex 立即回显，不代表模型已经响应。
        if method.starts_with("item/") && params["item"]["type"] != "userMessage" {
            self.patience.progress();
        }
        match method {
            "error" => {
                self.retrying = params["error"]["message"].as_str().map(str::to_owned);
                Ok(())
            }
            "item/agentMessage/delta" => match params["delta"].as_str() {
                Some(delta) => self.emit(Event::TextDelta(delta.to_owned())),
                None => Ok(()),
            },
            "item/started" => match describe_tool(&params["item"]) {
                Some((id, title)) => self.emit(Event::ToolStarted { id, title }),
                None => Ok(()),
            },
            "item/completed" => self.item_completed(&params["item"]),
            "account/rateLimits/updated" => self.emit(Event::QuotaUpdated(crate::quota::codex(
                &params["rateLimits"],
            ))),
            "thread/tokenUsage/updated" => {
                let usage = &params["tokenUsage"];
                match usage["last"]["totalTokens"].as_u64() {
                    Some(total_tokens) => self.emit(Event::UsageUpdated(Usage {
                        total_tokens,
                        context_window: usage["modelContextWindow"].as_u64(),
                    })),
                    None => Ok(()),
                }
            }
            "turn/completed" => {
                self.turn = Turn::Idle;
                self.approvals.clear();
                let turn = &params["turn"];
                self.emit(match turn["status"].as_str() {
                    Some("interrupted") => Event::Cancelled,
                    Some("failed") => Event::Error(
                        self.redactor
                            .apply(turn["error"]["message"].as_str().unwrap_or("本轮失败")),
                    ),
                    _ => Event::TurnCompleted,
                })
            }
            _ => Ok(()),
        }
    }

    fn item_completed(&mut self, item: &Value) -> Result<(), End> {
        if item["type"] == "agentMessage" {
            return match item["text"].as_str() {
                Some(text) => self.emit(Event::TextCompleted(text.to_owned())),
                None => Ok(()),
            };
        }
        match describe_tool(item) {
            Some((id, _)) => self.emit(Event::ToolCompleted {
                id,
                succeeded: !matches!(item["status"].as_str(), Some("failed" | "declined")),
            }),
            None => Ok(()),
        }
    }
}

fn broken(_: std::io::Error) -> End {
    Some("与 Codex 的连接已断开".into())
}

/// 只读沙箱仍能读取磁盘上的任意文件，因此未授权工作区时同时关闭命令工具。
/// 不设置模型与接口，沿用用户的 `config.toml`。
fn thread_params(config: &SessionConfig, user: &UserConfig) -> Value {
    json!({
        "cwd": config.working_directory,
        "sandbox": "read-only",
        "approvalPolicy": "on-request",
        "ephemeral": true,
        "developerInstructions": config.instructions,
        "config": {
            "features.shell_tool": config.workspace_access,
            "features.unified_exec": config.workspace_access,
            "features.view_image": config.workspace_access,
            "features.browser_use": false,
            "features.image_generation": false,
            "features.multi_agent": false,
            "features.goals": false,
            "web_search": "disabled",
            // 用户的 MCP 服务器、连接器与插件可以越过只读边界，也会占用上下文。
            "mcp_servers": user.disabled_servers(),
            "features.apps": false,
            "features.plugins": false,
            // 工作区内容是不可信资料，不作为指令加载。
            "project_doc_max_bytes": 0,
        },
    })
}

fn describe_approval(method: &str, params: &Value) -> Option<(String, String)> {
    let (title, subject) = match method {
        "item/commandExecution/requestApproval" => ("运行命令", params["command"].as_str()),
        "item/fileChange/requestApproval" => ("修改文件", params["grantRoot"].as_str()),
        _ => return None,
    };
    let mut lines: Vec<String> = subject.map(str::to_owned).into_iter().collect();
    if let Some(cwd) = params["cwd"].as_str() {
        lines.push(format!("目录：{cwd}"));
    }
    if let Some(reason) = params["reason"].as_str() {
        lines.push(format!("理由：{reason}"));
    }
    if let Some(host) = params["networkApprovalContext"]["host"].as_str() {
        lines.push(format!("网络：{host}"));
    }
    Some((title.to_owned(), lines.join("\n")))
}

fn describe_tool(item: &Value) -> Option<(String, String)> {
    let text = |name: &str| item[name].as_str().unwrap_or_default();
    let title = match item["type"].as_str()? {
        "commandExecution" => format!("运行命令：{}", text("command")),
        "fileChange" => {
            let paths: Vec<_> = item["changes"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|change| change["path"].as_str())
                .collect();
            format!("修改文件：{}", paths.join("、"))
        }
        "mcpToolCall" => format!("调用工具：{} / {}", text("server"), text("tool")),
        "webSearch" => format!("搜索网页：{}", text("query")),
        _ => return None,
    };
    Some((item["id"].as_str()?.to_owned(), title))
}
