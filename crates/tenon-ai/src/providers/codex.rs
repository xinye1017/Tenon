//! Codex App Server。协议以 `codex app-server generate-ts`（0.180.0）的输出为准，见 ADR 0003。

use std::{
    collections::{HashMap, VecDeque},
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, sync_channel},
    thread,
    time::Duration,
};

use serde_json::{Value, json};

use crate::{
    executable::{self, parse_version},
    provider::{
        AgentProvider, Approval, Availability, Capabilities, Command, Decision, Detection,
        EVENT_CAPACITY, Error, Event, INPUT_CAPACITY, Input, Result, Session, SessionConfig, Usage,
    },
    rpc::{Connection, Dialect, Message},
};

const INSTALL_HINT: &str =
    "请运行 npm install -g @openai/codex，或在 settings.toml 的 [executables] 中指定 codex 的路径";
const LOGIN_HINT: &str = "请在终端运行 codex login";
/// 验证过的最低版本；app-server 仍是实验接口，更早的版本可能不兼容。
const MINIMUM_VERSION: (u32, u32, u32) = (0, 180, 0);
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

    fn detect(&self) -> Detection {
        let Some(executable) = self.executable() else {
            return Detection {
                availability: Availability::NotInstalled {
                    hint: INSTALL_HINT.into(),
                },
                version: None,
                executable: None,
            };
        };
        let (availability, version) = probe(&executable);
        Detection {
            availability,
            version,
            executable: Some(executable),
        }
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

fn probe(executable: &Path) -> (Availability, Option<String>) {
    let Some(version) =
        executable::probe(executable, ["--version"]).and_then(|probe| parse_version(&probe.output))
    else {
        let reason = "无法读取版本，请重新安装 Codex".into();
        return (Availability::Incompatible { reason }, None);
    };
    let (major, minor, patch) = version;
    let text = format!("{major}.{minor}.{patch}");
    let availability = if version < MINIMUM_VERSION {
        let (major, minor, patch) = MINIMUM_VERSION;
        Availability::Incompatible {
            reason: format!("需要 {major}.{minor}.{patch} 或更新版本"),
        }
    } else {
        match executable::probe(executable, ["login", "status"]) {
            Some(status) if status.succeeded => Availability::Ready,
            Some(_) => Availability::Unauthenticated {
                hint: LOGIN_HINT.into(),
            },
            None => Availability::Unknown,
        }
    };
    (availability, Some(text))
}

enum Call {
    Initialize,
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
            let _ = self.events.send_blocking(Event::Disconnected(reason));
        }
        self.connection.close(CLOSE_TIMEOUT);
    }

    fn serve(&mut self, inputs: &Receiver<Input>) -> Result<(), End> {
        self.call(
            Call::Initialize,
            "initialize",
            json!({
                "clientInfo": {
                    "name": "tenon",
                    "title": "Tenon",
                    "version": env!("CARGO_PKG_VERSION"),
                },
                "capabilities": null,
            }),
        )?;
        loop {
            match inputs.recv().map_err(|_| None)? {
                Input::Command(command) => self.command(command)?,
                Input::Message(message) => self.message(message)?,
                Input::Closed => return Err(Some("Codex 进程已退出".into())),
            }
        }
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
        let result =
            result.map_err(|error| error["message"].as_str().unwrap_or("未知错误").to_owned());
        match (call, result) {
            (Call::Initialize, Ok(_)) => {
                self.connection
                    .notify("initialized", None)
                    .map_err(broken)?;
                self.call(
                    Call::Account,
                    "account/read",
                    json!({ "refreshToken": false }),
                )
            }
            (Call::Account, Ok(account)) => {
                if account["account"].is_null() && account["requiresOpenaiAuth"] == true {
                    return Err(Some(format!("Codex 尚未登录。{LOGIN_HINT}，然后新建会话")));
                }
                let params = thread_params(&self.config);
                self.call(Call::StartThread, "thread/start", params)
            }
            (Call::StartThread, Ok(response)) => {
                let Some(id) = response["thread"]["id"].as_str() else {
                    return Err(Some("Codex 返回了无法识别的会话".into()));
                };
                self.thread = Some(id.to_owned());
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
        match method {
            "item/agentMessage/delta" => match params["delta"].as_str() {
                Some(delta) => self.emit(Event::TextDelta(delta.to_owned())),
                None => Ok(()),
            },
            "item/started" => match describe_tool(&params["item"]) {
                Some((id, title)) => self.emit(Event::ToolStarted { id, title }),
                None => Ok(()),
            },
            "item/completed" => self.item_completed(&params["item"]),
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
                        turn["error"]["message"]
                            .as_str()
                            .unwrap_or("本轮失败")
                            .to_owned(),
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
fn thread_params(config: &SessionConfig) -> Value {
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
