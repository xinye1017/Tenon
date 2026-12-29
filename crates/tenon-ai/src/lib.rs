//! 外部 Agent 的统一接口。本 crate 不依赖界面。

pub mod context;
pub mod conversation;
pub mod executable;
#[cfg(windows)]
pub mod job;
pub mod process;
pub mod provider;
pub mod providers;
pub mod quota;
mod redact;
pub mod rpc;
pub mod task;

pub use provider::{AgentProvider, Event, Session};
