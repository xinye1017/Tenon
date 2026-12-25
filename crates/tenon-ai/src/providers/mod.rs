use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{
        Arc,
        mpsc::{Receiver, RecvError, RecvTimeoutError},
    },
    time::{Duration, Instant},
};

use crate::{
    executable::{self, parse_version},
    provider::{AgentProvider, Availability, Detection, Input},
};

pub mod claude;
pub mod codex;
pub mod mock;

/// 界面可选的提供方。Mock 只在 debug 构建且设置 `TENON_MOCK_AGENT=1` 时出现。
pub fn all(executables: &BTreeMap<String, PathBuf>) -> Vec<Arc<dyn AgentProvider>> {
    let mut providers: Vec<Arc<dyn AgentProvider>> = vec![
        Arc::new(codex::CodexProvider::new(executables.get("codex").cloned())),
        Arc::new(claude::ClaudeProvider::new(
            executables.get("claude").cloned(),
        )),
    ];
    if cfg!(debug_assertions) && std::env::var("TENON_MOCK_AGENT").is_ok_and(|value| value == "1") {
        providers.push(Arc::new(mock::MockProvider));
    }
    providers
}

/// 超过此时间没有任何进展时提醒用户。
const STALL_AFTER: Duration = Duration::from_secs(45);

/// 找到程序并核对版本后，由 `query` 查询登录状态与连接信息。
fn detect(
    executable: Option<PathBuf>,
    install_hint: &str,
    minimum_version: (u32, u32, u32),
    query: impl FnOnce(&Path) -> (Availability, Option<String>),
) -> Detection {
    let Some(executable) = executable else {
        return Detection {
            availability: Availability::NotInstalled {
                hint: install_hint.into(),
            },
            version: None,
            executable: None,
            connection: None,
        };
    };
    let version = executable::probe(&executable, ["--version"], [])
        .and_then(|probe| parse_version(&probe.output));
    let (availability, connection) = match version {
        None => (
            Availability::Incompatible {
                reason: "无法读取版本，请重新安装".into(),
            },
            None,
        ),
        Some(version) if version < minimum_version => (
            Availability::Incompatible {
                reason: format!("需要 {} 或更新版本", version_text(minimum_version)),
            },
            None,
        ),
        Some(_) => query(&executable),
    };
    Detection {
        availability,
        version: version.map(version_text),
        executable: Some(executable),
        connection,
    }
}

fn version_text((major, minor, patch): (u32, u32, u32)) -> String {
    format!("{major}.{minor}.{patch}")
}

/// 外部程序会自行重试，期间不发送任何消息；每轮最多提醒一次，不中断会话。
struct Patience {
    limit: Duration,
    since: Instant,
    reported: bool,
}

impl Patience {
    fn new(limit: Duration) -> Self {
        Self {
            limit,
            since: Instant::now(),
            reported: false,
        }
    }

    /// 开始新的一轮等待。
    fn restart(&mut self) {
        *self = Self::new(self.limit);
    }

    fn progress(&mut self) {
        self.since = Instant::now();
    }

    /// 取下一个输入；`waiting` 时超过期限返回 `None`。
    fn next(
        &mut self,
        inputs: &Receiver<Input>,
        waiting: bool,
    ) -> Result<Option<Input>, RecvError> {
        if !waiting || self.reported {
            return inputs.recv().map(Some);
        }
        match inputs.recv_timeout(self.limit.saturating_sub(self.since.elapsed())) {
            Ok(input) => Ok(Some(input)),
            Err(RecvTimeoutError::Timeout) => {
                self.reported = true;
                Ok(None)
            }
            Err(RecvTimeoutError::Disconnected) => Err(RecvError),
        }
    }

    fn message(&self, agent: &str, stage: &str, diagnostics: &str) -> String {
        format!(
            "{} 秒没有收到 {agent} 的消息，可能正在重试连接；可以继续等待或停止。\n诊断：{stage}；{diagnostics}",
            self.limit.as_secs()
        )
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::sync_channel;

    use super::*;

    #[test]
    fn patience_reports_once_per_turn_and_only_while_waiting() {
        let (sender, inputs) = sync_channel(4);
        let mut patience = Patience::new(Duration::from_millis(1));
        assert!(patience.next(&inputs, true).unwrap().is_none());
        sender.send(Input::Closed).unwrap();
        assert!(patience.next(&inputs, true).unwrap().is_some());
        patience.restart();
        sender.send(Input::Closed).unwrap();
        assert!(patience.next(&inputs, false).unwrap().is_some());
        assert!(patience.next(&inputs, true).unwrap().is_none());
        drop(sender);
        assert!(patience.next(&inputs, true).is_err());
    }
}
