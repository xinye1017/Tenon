use std::{
    path::PathBuf,
    sync::mpsc::{SyncSender, TrySendError},
};

use serde::{Deserialize, Serialize};

use crate::rpc::Message;

pub const INPUT_CAPACITY: usize = 1024;
pub const EVENT_CAPACITY: usize = 256;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("找不到 {program}。{hint}")]
    NotInstalled { program: String, hint: String },
    #[error("无法启动 {program}：{message}")]
    Launch { program: String, message: String },
    #[error("会话正忙，请稍后重试")]
    Busy,
    #[error("会话已断开，请新建会话")]
    Disconnected,
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Availability {
    Ready,
    NotInstalled {
        hint: String,
    },
    Unauthenticated {
        hint: String,
    },
    Incompatible {
        reason: String,
    },
    /// 用户的配置无法在 Tenon 中使用。
    Misconfigured {
        reason: String,
    },
    /// 已安装，但无法在不启动会话的情况下确认登录状态。
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Detection {
    pub availability: Availability,
    pub version: Option<String>,
    pub executable: Option<PathBuf>,
    /// 实际使用的模型与接口，不含凭据。
    pub connection: Option<String>,
}

/// 提供方不支持的能力在界面中禁用，而不是伪造。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct Capabilities {
    pub approvals: bool,
    pub usage: bool,
}

#[derive(Debug, Clone)]
pub struct SessionConfig {
    /// Agent 的工作目录。未授权访问工作区时指向空目录。
    pub working_directory: PathBuf,
    /// 用户允许 Agent 读取工作区；否则不提供命令与文件工具。
    pub workspace_access: bool,
    pub instructions: String,
    /// Agent 可以额外读取的 Skill 目录，仅在允许读取文件时使用。
    pub skill: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Decision {
    Approve,
    Deny,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Approval {
    pub id: String,
    pub title: String,
    pub detail: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Usage {
    pub total_tokens: u64,
    pub context_window: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    SessionReady,
    /// 会话实际使用的模型。
    ModelSelected(String),
    /// 长时间没有收到回复；会话仍在等待。
    Stalled(String),
    TextDelta(String),
    /// 一条完整消息，内容以它为准，取代此前的增量。
    TextCompleted(String),
    ToolStarted {
        id: String,
        title: String,
    },
    ToolCompleted {
        id: String,
        succeeded: bool,
    },
    ApprovalRequested(Approval),
    UsageUpdated(Usage),
    QuotaUpdated(Vec<crate::quota::Quota>),
    TurnCompleted,
    Cancelled,
    /// 本轮失败，会话仍可继续。
    Error(String),
    /// 会话结束，之后不会再有事件。
    Disconnected(String),
}

#[derive(Debug)]
pub enum Command {
    Send(String),
    Cancel,
    Respond { id: String, decision: Decision },
    Close,
}

/// 会话线程的唯一输入，界面命令与 Agent 消息按到达顺序处理。
pub enum Input {
    Command(Command),
    Message(Message),
    Closed,
}

pub trait AgentProvider: Send + Sync {
    fn id(&self) -> &'static str;
    fn name(&self) -> &'static str;
    fn capabilities(&self) -> Capabilities;
    /// 安装或升级所用程序的命令，由用户自行运行。
    fn install_command(&self) -> Option<&'static str> {
        None
    }
    /// 可能启动外部程序查询版本，应在后台线程调用。
    fn detect(&self) -> Detection;
    /// 启动会话线程后立即返回；连接结果通过事件报告。
    fn start_session(&self, config: SessionConfig) -> Result<Session>;
}

/// 释放时关闭会话并终止 Agent 进程树。
pub struct Session {
    input: SyncSender<Input>,
    events: async_channel::Receiver<Event>,
}

impl Session {
    pub fn new(input: SyncSender<Input>, events: async_channel::Receiver<Event>) -> Self {
        Self { input, events }
    }

    pub fn events(&self) -> async_channel::Receiver<Event> {
        self.events.clone()
    }

    pub fn send(&self, prompt: String) -> Result<()> {
        self.command(Command::Send(prompt))
    }

    pub fn cancel(&self) -> Result<()> {
        self.command(Command::Cancel)
    }

    pub fn respond(&self, id: String, decision: Decision) -> Result<()> {
        self.command(Command::Respond { id, decision })
    }

    fn command(&self, command: Command) -> Result<()> {
        self.input
            .try_send(Input::Command(command))
            .map_err(|error| match error {
                TrySendError::Full(_) => Error::Busy,
                TrySendError::Disconnected(_) => Error::Disconnected,
            })
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // 队列已满说明会话线程正在工作，它发送下一个事件时会发现通道关闭并退出。
        let _ = self.command(Command::Close);
        self.events.close();
    }
}
