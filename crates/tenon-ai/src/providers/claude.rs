//! Claude Agent ACP（协议版本 1），见 ADR 0004。

use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::PathBuf,
    sync::mpsc::{Receiver, sync_channel},
    thread,
    time::Duration,
};

use serde_json::{Value, json};

use crate::{
    executable,
    provider::{
        AgentProvider, Approval, Capabilities, Command, Decision, Detection, EVENT_CAPACITY, Error,
        Event, INPUT_CAPACITY, Input, Result, Session, SessionConfig, Usage,
    },
    rpc::{Connection, Dialect, Message},
};

const INSTALL_HINT: &str = "请运行 npm install -g @agentclientprotocol/claude-agent-acp，\
    或在 settings.toml 的 [executables] 中指定 claude 的路径";
const LOGIN_HINT: &str = "请在终端运行 claude-agent-acp --cli auth login";
const MINIMUM_VERSION: (u32, u32, u32) = (0, 119, 2);
const PROTOCOL_VERSION: u64 = 1;
const CLOSE_TIMEOUT: Duration = Duration::from_secs(3);
const READ_TOOLS: &[&str] = &["Read", "Glob", "Grep"];

#[derive(Debug, Default)]
pub struct ClaudeProvider {
    configured: Option<PathBuf>,
}

impl ClaudeProvider {
    pub fn new(configured: Option<PathBuf>) -> Self {
        Self { configured }
    }

    fn executable(&self) -> Option<PathBuf> {
        executable::find("claude-agent-acp", self.configured.as_deref())
    }
}

impl AgentProvider for ClaudeProvider {
    fn id(&self) -> &'static str {
        "claude"
    }

    fn name(&self) -> &'static str {
        "Claude"
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            approvals: true,
            usage: true,
        }
    }

    fn detect(&self) -> Detection {
        super::detect(
            self.executable(),
            &super::Requirements {
                install_hint: INSTALL_HINT,
                login_hint: LOGIN_HINT,
                minimum_version: MINIMUM_VERSION,
                status_arguments: &["--cli", "auth", "status"],
            },
        )
    }

    fn start_session(&self, config: SessionConfig) -> Result<Session> {
        let executable = self.executable().ok_or_else(|| Error::NotInstalled {
            program: "Claude Agent ACP".into(),
            hint: INSTALL_HINT.into(),
        })?;
        let launch = |error: std::io::Error| Error::Launch {
            program: executable.display().to_string(),
            message: error.to_string(),
        };
        let (input, inputs) = sync_channel(INPUT_CAPACITY);
        let (events, receiver) = async_channel::bounded(EVENT_CAPACITY);
        let connection = Connection::spawn(
            std::process::Command::new(&executable).current_dir(&config.working_directory),
            Dialect::JsonRpc2,
            input.clone(),
        )
        .map_err(launch)?;
        thread::Builder::new()
            .name("claude-session".into())
            .spawn(move || Worker::new(connection, config, events).run(&inputs))
            .map_err(launch)?;
        Ok(Session::new(input, receiver))
    }
}

enum Call {
    Initialize,
    NewSession,
    SetMode,
    Prompt,
}

/// 会话结束的原因；`None` 表示界面主动关闭。
type End = Option<String>;

struct PendingApproval {
    request: Value,
    allow: Option<String>,
    reject: Option<String>,
}

struct Worker {
    connection: Connection,
    config: SessionConfig,
    events: async_channel::Sender<Event>,
    calls: HashMap<i64, Call>,
    session: Option<String>,
    /// 权限模式设置完成后才能提问。
    ready: bool,
    running: bool,
    queue: VecDeque<String>,
    tools: HashSet<String>,
    approvals: HashMap<String, PendingApproval>,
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
            session: None,
            ready: false,
            running: false,
            queue: VecDeque::new(),
            tools: HashSet::new(),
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
                "protocolVersion": PROTOCOL_VERSION,
                // 不提供文件与终端能力，Agent 无法经由 Tenon 读写文件。
                "clientCapabilities": {},
                "clientInfo": {
                    "name": "tenon",
                    "title": "Tenon",
                    "version": env!("CARGO_PKG_VERSION"),
                },
            }),
        )?;
        loop {
            match inputs.recv().map_err(|_| None)? {
                Input::Command(command) => self.command(command)?,
                Input::Message(message) => self.message(message)?,
                Input::Closed => return Err(Some("Claude 进程已退出".into())),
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
            Command::Send(prompt) if self.ready => self.prompt(&prompt),
            Command::Send(prompt) => {
                self.queue.push_back(prompt);
                Ok(())
            }
            Command::Cancel => self.cancel(),
            Command::Respond { id, decision } => self.respond(&id, decision),
            Command::Close => Err(None),
        }
    }

    fn prompt(&mut self, prompt: &str) -> Result<(), End> {
        self.running = true;
        let params = json!({
            "sessionId": self.session,
            "prompt": [{ "type": "text", "text": prompt }],
        });
        self.call(Call::Prompt, "session/prompt", params)
    }

    fn cancel(&mut self) -> Result<(), End> {
        if !self.running {
            if self.queue.is_empty() {
                return Ok(());
            }
            self.queue.clear();
            return self.emit(Event::Cancelled);
        }
        self.connection
            .notify("session/cancel", Some(json!({ "sessionId": self.session })))
            .map_err(broken)?;
        for (_, approval) in self.approvals.drain() {
            self.connection
                .respond(
                    &approval.request,
                    json!({ "outcome": { "outcome": "cancelled" } }),
                )
                .map_err(broken)?;
        }
        Ok(())
    }

    fn respond(&mut self, id: &str, decision: Decision) -> Result<(), End> {
        let Some(approval) = self.approvals.remove(id) else {
            return Ok(());
        };
        let option = match decision {
            Decision::Approve => approval.allow,
            Decision::Deny => approval.reject,
        };
        // 没有对应选项时取消，绝不改用范围更大的授权。
        let outcome = match option {
            Some(option) => json!({ "outcome": "selected", "optionId": option }),
            None => json!({ "outcome": "cancelled" }),
        };
        self.connection
            .respond(&approval.request, json!({ "outcome": outcome }))
            .map_err(broken)
    }

    fn message(&mut self, message: Message) -> Result<(), End> {
        match message {
            Message::Response { id, result } => match self.calls.remove(&id) {
                Some(call) => self.response(&call, result),
                None => Ok(()),
            },
            Message::Request { id, method, params } => self.request(id, &method, &params),
            Message::Notification { method, params } => match method.as_str() {
                "session/update" if params["sessionId"].as_str() == self.session.as_deref() => {
                    self.update(&params["update"])
                }
                "auth/status_update" if params["state"] == "unauthenticated" => {
                    Err(Some(signed_out()))
                }
                _ => Ok(()),
            },
            Message::Malformed { .. } => Ok(()),
        }
    }

    fn response(&mut self, call: &Call, result: Result<Value, Value>) -> Result<(), End> {
        let result = result.map_err(|error| {
            // ACP 的 auth_required。
            if error["code"] == -32000 {
                return signed_out();
            }
            error["message"].as_str().unwrap_or("未知错误").to_owned()
        });
        match (call, result) {
            (Call::Initialize, Ok(response)) => {
                if response["protocolVersion"] != PROTOCOL_VERSION {
                    return Err(Some("Claude Agent ACP 的协议版本不兼容".into()));
                }
                let params = session_params(&self.config);
                self.call(Call::NewSession, "session/new", params)
            }
            (Call::NewSession, Ok(response)) => {
                let Some(id) = response["sessionId"].as_str() else {
                    return Err(Some("Claude 返回了无法识别的会话".into()));
                };
                self.session = Some(id.to_owned());
                // 默认的 auto 模式由模型自行批准操作，必须改为逐次询问用户。
                let params = json!({ "sessionId": id, "modeId": "default" });
                self.call(Call::SetMode, "session/set_mode", params)
            }
            (Call::SetMode, Ok(_)) => {
                self.ready = true;
                self.emit(Event::SessionReady)?;
                match self.queue.pop_front() {
                    Some(prompt) => self.prompt(&prompt),
                    None => Ok(()),
                }
            }
            (Call::Prompt, result) => {
                self.running = false;
                self.tools.clear();
                self.approvals.clear();
                self.emit(match result {
                    Ok(response) => match response["stopReason"].as_str() {
                        Some("cancelled") => Event::Cancelled,
                        Some("refusal") => Event::Error("Claude 拒绝回答这个问题".into()),
                        Some("max_tokens" | "max_turn_requests") => {
                            Event::Error("已达到长度上限，回答不完整".into())
                        }
                        _ => Event::TurnCompleted,
                    },
                    Err(message) => Event::Error(message),
                })
            }
            (_, Err(message)) => Err(Some(message)),
        }
    }

    fn request(&mut self, id: Value, method: &str, params: &Value) -> Result<(), End> {
        if method != "session/request_permission" {
            return self
                .connection
                .reject(&id, "Tenon 不支持此请求")
                .map_err(broken);
        }
        let option = |kind: &str| {
            params["options"]
                .as_array()?
                .iter()
                .find(|option| option["kind"] == kind)?["optionId"]
                .as_str()
                .map(str::to_owned)
        };
        let approval = PendingApproval {
            allow: option("allow_once"),
            reject: option("reject_once"),
            request: id,
        };
        self.next_approval += 1;
        let key = self.next_approval.to_string();
        self.approvals.insert(key.clone(), approval);
        let tool = &params["toolCall"];
        let detail = match &tool["rawInput"] {
            Value::Null => String::new(),
            input => serde_json::to_string_pretty(input).unwrap_or_default(),
        };
        self.emit(Event::ApprovalRequested(Approval {
            id: key,
            title: tool["title"].as_str().unwrap_or("使用工具").to_owned(),
            detail,
        }))
    }

    fn update(&mut self, update: &Value) -> Result<(), End> {
        match update["sessionUpdate"].as_str() {
            Some("agent_message_chunk") => match update["content"]["text"].as_str() {
                Some(text) => self.emit(Event::TextDelta(text.to_owned())),
                None => Ok(()),
            },
            Some("tool_call" | "tool_call_update") => self.tool(update),
            Some("usage_update") => match update["used"].as_u64() {
                Some(total_tokens) => self.emit(Event::UsageUpdated(Usage {
                    total_tokens,
                    context_window: update["size"].as_u64(),
                })),
                None => Ok(()),
            },
            _ => Ok(()),
        }
    }

    fn tool(&mut self, update: &Value) -> Result<(), End> {
        let Some(id) = update["toolCallId"].as_str() else {
            return Ok(());
        };
        if update["sessionUpdate"] == "tool_call" && self.tools.insert(id.to_owned()) {
            self.emit(Event::ToolStarted {
                id: id.to_owned(),
                title: update["title"].as_str().unwrap_or("使用工具").to_owned(),
            })?;
        }
        let succeeded = match update["status"].as_str() {
            Some("completed") => true,
            Some("failed") => false,
            _ => return Ok(()),
        };
        self.emit(Event::ToolCompleted {
            id: id.to_owned(),
            succeeded,
        })
    }
}

fn broken(_: std::io::Error) -> End {
    Some("与 Claude 的连接已断开".into())
}

fn signed_out() -> String {
    format!("Claude 尚未登录。{LOGIN_HINT}，然后新建会话")
}

fn session_params(config: &SessionConfig) -> Value {
    let tools: &[&str] = if config.workspace_access {
        READ_TOOLS
    } else {
        &[]
    };
    let skill = config.skill.iter().filter(|_| config.workspace_access);
    json!({
        "cwd": config.working_directory,
        "additionalDirectories": skill.collect::<Vec<_>>(),
        "mcpServers": [],
        "_meta": {
            "systemPrompt": { "append": config.instructions },
            "claudeCode": {
                "options": {
                    "tools": tools,
                    // 工作区的 .claude 设置可以声明并运行命令，不能加载。
                    "settingSources": [],
                    "strictMcpConfig": true,
                    // 会话记录由 Tenon 保存，不在 ~/.claude 中另存一份文档内容。
                    "persistSession": false,
                    "allowDangerouslySkipPermissions": false,
                },
            },
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tools_require_workspace_access() {
        let params = |workspace_access| {
            session_params(&SessionConfig {
                working_directory: ".".into(),
                workspace_access,
                instructions: String::new(),
                skill: None,
            })
        };
        let tools = |params: Value| params["_meta"]["claudeCode"]["options"]["tools"].clone();
        assert_eq!(tools(params(false)), json!([]));
        assert_eq!(tools(params(true)), json!(["Read", "Glob", "Grep"]));
    }
}
