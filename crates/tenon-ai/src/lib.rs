//! 外部 Agent 的统一接口。本 crate 不依赖界面。

pub mod conversation;
#[cfg(windows)]
pub mod job;
pub mod process;
pub mod provider;
pub mod providers;
pub mod rpc;

pub use provider::{AgentProvider, Event, Session};
