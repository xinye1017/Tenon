use std::{
    collections::VecDeque,
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::provider::{Approval, Decision, Event, Usage};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Item {
    User {
        text: String,
        /// 随问题发送了哪些文档内容。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        context: Option<String>,
    },
    Assistant {
        text: String,
        /// 所在的一轮正常结束，内容没有被截断。
        #[serde(default)]
        complete: bool,
    },
    Tool {
        id: String,
        title: String,
        state: ToolState,
    },
    Approval {
        title: String,
        decision: Decision,
    },
    Notice {
        text: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolState {
    Running,
    Succeeded,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Connecting,
    Idle,
    Running,
    Disconnected,
}

/// 会话的界面无关状态，由 Provider 事件驱动。
#[derive(Debug)]
pub struct Conversation {
    pub items: Vec<Item>,
    pub status: Status,
    /// 等待用户决定的请求，按到达顺序处理。
    approvals: VecDeque<Approval>,
    pub usage: Option<Usage>,
    pub quotas: Vec<crate::quota::Quota>,
    pub model: Option<String>,
    /// 最后一项是仍在接收增量的回复。
    streaming: bool,
}

impl Default for Conversation {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            status: Status::Connecting,
            approvals: VecDeque::new(),
            usage: None,
            quotas: Vec::new(),
            model: None,
            streaming: false,
        }
    }
}

impl Conversation {
    /// 只读的历史会话。
    pub fn closed(items: Vec<Item>) -> Self {
        Self {
            items,
            status: Status::Disconnected,
            ..Default::default()
        }
    }

    pub fn pending_approval(&self) -> Option<&Approval> {
        self.approvals.front()
    }

    pub fn is_streaming(&self) -> bool {
        self.streaming
    }

    pub fn push_user(&mut self, text: String, context: Option<String>) {
        self.items.push(Item::User { text, context });
        self.status = Status::Running;
    }

    pub fn resolve_approval(&mut self, decision: Decision) -> Option<Approval> {
        let approval = self.approvals.pop_front()?;
        self.items.push(Item::Approval {
            title: approval.title.clone(),
            decision,
        });
        Some(approval)
    }

    pub fn apply(&mut self, event: Event) {
        match event {
            Event::SessionReady => {
                if self.status == Status::Connecting {
                    self.status = Status::Idle;
                }
            }
            Event::ModelSelected(model) => self.model = Some(model),
            Event::Stalled(message) => {
                self.streaming = false;
                self.notice(message);
            }
            Event::TextDelta(delta) => match self.items.last_mut() {
                Some(Item::Assistant { text, .. }) if self.streaming => text.push_str(&delta),
                _ => {
                    self.items.push(Item::Assistant {
                        text: delta,
                        complete: false,
                    });
                    self.streaming = true;
                }
            },
            Event::TextCompleted(complete) => {
                match self.items.last_mut() {
                    Some(Item::Assistant { text, .. }) if self.streaming => *text = complete,
                    _ if complete.is_empty() => {}
                    _ => self.items.push(Item::Assistant {
                        text: complete,
                        complete: false,
                    }),
                }
                self.streaming = false;
            }
            Event::ToolStarted { id, title } => {
                self.streaming = false;
                self.items.push(Item::Tool {
                    id,
                    title,
                    state: ToolState::Running,
                });
            }
            Event::ToolCompleted { id, succeeded } => {
                let finished = if succeeded {
                    ToolState::Succeeded
                } else {
                    ToolState::Failed
                };
                for item in self.items.iter_mut().rev() {
                    if let Item::Tool {
                        id: tool, state, ..
                    } = item
                        && *tool == id
                    {
                        *state = finished;
                        break;
                    }
                }
            }
            Event::ApprovalRequested(approval) => self.approvals.push_back(approval),
            Event::QuotaUpdated(quotas) => self.quotas = quotas,
            Event::UsageUpdated(usage) => self.usage = Some(usage),
            Event::TurnCompleted => {
                for item in self.items.iter_mut().rev() {
                    match item {
                        Item::User { .. } => break,
                        Item::Assistant { complete, .. } => *complete = true,
                        _ => {}
                    }
                }
                self.finish(Status::Idle);
            }
            Event::Cancelled => {
                self.finish(Status::Idle);
                self.notice("已停止生成".into());
            }
            Event::Error(message) => {
                self.finish(Status::Idle);
                self.notice(message);
            }
            Event::Disconnected(message) => {
                self.finish(Status::Disconnected);
                self.notice(format!("会话已断开：{message}"));
            }
        }
    }

    fn notice(&mut self, text: String) {
        self.items.push(Item::Notice { text });
    }

    fn finish(&mut self, status: Status) {
        self.streaming = false;
        self.approvals.clear();
        self.status = status;
        for item in &mut self.items {
            if let Item::Tool { state, .. } = item
                && *state == ToolState::Running
            {
                *state = ToolState::Failed;
            }
        }
    }
}

/// 应用数据目录中的 JSONL 记录。只用于查看，不会据此重发请求。
#[derive(Debug)]
pub struct Transcript {
    path: PathBuf,
    written: usize,
}

impl Transcript {
    pub fn create(directory: &Path, provider: &str, millis: u128) -> Self {
        Self {
            path: directory.join(format!("{millis}-{provider}.jsonl")),
            written: 0,
        }
    }

    /// 追加尚未写入的条目。应在一轮结束后调用，此时条目不再变化。
    pub fn append(&mut self, items: &[Item]) -> io::Result<()> {
        let Some(new) = items.get(self.written..).filter(|new| !new.is_empty()) else {
            return Ok(());
        };
        let mut lines = Vec::new();
        for item in new {
            serde_json::to_writer(&mut lines, item)?;
            lines.push(b'\n');
        }
        if let Some(directory) = self.path.parent() {
            fs::create_dir_all(directory)?;
        }
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)?
            .write_all(&lines)?;
        self.written = items.len();
        Ok(())
    }

    /// 跳过损坏的行，例如写入中断留下的半行。
    pub fn read(path: &Path) -> io::Result<Vec<Item>> {
        Ok(fs::read_to_string(path)?
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect())
    }

    /// 已保存的会话，最近的在前。
    pub fn list(directory: &Path) -> Vec<PathBuf> {
        let mut paths: Vec<_> = fs::read_dir(directory)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| {
                path.extension()
                    .is_some_and(|extension| extension == "jsonl")
            })
            .collect();
        paths.sort_by(|a, b| b.cmp(a));
        paths
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merges_deltas_and_prefers_the_completed_text() {
        let mut conversation = Conversation::default();
        conversation.apply(Event::SessionReady);
        conversation.push_user("问".into(), None);
        conversation.apply(Event::TextDelta("答".into()));
        conversation.apply(Event::TextDelta("案".into()));
        assert!(conversation.is_streaming());
        conversation.apply(Event::TextCompleted("答案。".into()));
        conversation.apply(Event::TextCompleted("第二条".into()));
        conversation.apply(Event::TurnCompleted);
        assert_eq!(conversation.status, Status::Idle);
        assert_eq!(
            conversation.items[1..],
            [
                Item::Assistant {
                    text: "答案。".into(),
                    complete: true,
                },
                Item::Assistant {
                    text: "第二条".into(),
                    complete: true,
                }
            ]
        );
    }

    #[test]
    fn only_replies_of_a_finished_turn_are_complete() {
        let complete = |event| {
            let mut conversation = Conversation::default();
            conversation.push_user("问".into(), None);
            conversation.apply(Event::TextDelta("答".into()));
            conversation.apply(Event::TextCompleted("答案".into()));
            conversation.apply(event);
            matches!(
                conversation.items[1],
                Item::Assistant { complete: true, .. }
            )
        };
        assert!(complete(Event::TurnCompleted));
        assert!(!complete(Event::Cancelled));
        assert!(!complete(Event::Error("中断".into())));
        assert!(!complete(Event::Disconnected("退出".into())));
    }

    #[test]
    fn disconnecting_closes_running_tools_and_approvals() {
        let mut conversation = Conversation::default();
        conversation.apply(Event::ToolStarted {
            id: "1".into(),
            title: "读取".into(),
        });
        conversation.apply(Event::ApprovalRequested(Approval {
            id: "2".into(),
            title: "写入".into(),
            detail: String::new(),
        }));
        conversation.apply(Event::Disconnected("退出".into()));
        assert_eq!(conversation.status, Status::Disconnected);
        assert!(conversation.pending_approval().is_none());
        assert!(matches!(
            conversation.items[0],
            Item::Tool {
                state: ToolState::Failed,
                ..
            }
        ));
    }

    #[test]
    fn transcripts_append_only_new_items_and_skip_damaged_lines() {
        let directory = tempfile::tempdir().unwrap();
        let mut transcript = Transcript::create(directory.path(), "mock", 1);
        let mut items = vec![Item::User {
            text: "一\n二".into(),
            context: Some("笔记.md（仅文件路径）".into()),
        }];
        transcript.append(&items).unwrap();
        items.push(Item::Notice { text: "x".into() });
        transcript.append(&items).unwrap();
        transcript.append(&items).unwrap();
        let path = Transcript::list(directory.path()).remove(0);
        assert_eq!(Transcript::read(&path).unwrap(), items);
        fs::write(&path, fs::read_to_string(&path).unwrap() + "{\"type\":").unwrap();
        assert_eq!(Transcript::read(&path).unwrap(), items);
    }
}
