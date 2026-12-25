//! 测试用 Provider。只在测试与显式启用的界面演示中使用，不代表真实 Agent 的验收结果。

use std::{
    sync::mpsc::{Receiver, RecvTimeoutError, sync_channel},
    thread,
    time::Duration,
};

use crate::provider::{
    AgentProvider, Approval, Availability, Capabilities, Command, Decision, Detection,
    EVENT_CAPACITY, Error, Event, INPUT_CAPACITY, Input, Result, Session, SessionConfig,
};

const DELAY: Duration = Duration::from_millis(15);

/// 根据提示词中的关键字选择行为：`/error`、`/approve`、`/crash`，其余原样流式返回。
pub struct MockProvider;

impl AgentProvider for MockProvider {
    fn id(&self) -> &'static str {
        "mock"
    }

    fn name(&self) -> &'static str {
        "Mock（仅测试）"
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            approvals: true,
            usage: false,
        }
    }

    fn detect(&self) -> Detection {
        Detection {
            availability: Availability::Ready,
            version: None,
            executable: None,
            connection: None,
        }
    }

    fn start_session(&self, _: SessionConfig) -> Result<Session> {
        let (input, inputs) = sync_channel(INPUT_CAPACITY);
        let (events, receiver) = async_channel::bounded(EVENT_CAPACITY);
        thread::Builder::new()
            .name("mock-agent".into())
            .spawn(move || run(&inputs, &events))
            .map_err(|error| Error::Launch {
                program: "mock".into(),
                message: error.to_string(),
            })?;
        Ok(Session::new(input, receiver))
    }
}

/// 事件通道关闭时返回 `None`，线程随之结束。
fn run(inputs: &Receiver<Input>, events: &async_channel::Sender<Event>) -> Option<()> {
    let emit = |event| events.send_blocking(event).ok();
    emit(Event::SessionReady)?;
    let mut turn = 0;
    while let Ok(Input::Command(command)) = inputs.recv() {
        let prompt = match command {
            Command::Send(prompt) => prompt,
            Command::Close => return None,
            Command::Cancel | Command::Respond { .. } => continue,
        };
        turn += 1;
        if prompt.contains("/crash") {
            emit(Event::TextDelta("即将断开".into()))?;
            return emit(Event::Disconnected("模拟的进程退出".into()));
        }
        if prompt.contains("/error") {
            emit(Event::Error("模拟的错误".into()))?;
            continue;
        }
        let mut reply = format!("第 {turn} 轮：\n\n{prompt}\n\n```rust\nfn main() {{}}\n```\n");
        if prompt.contains("/approve") {
            emit(Event::ApprovalRequested(Approval {
                id: turn.to_string(),
                title: "运行命令".into(),
                detail: "echo 模拟".into(),
            }))?;
            match inputs.recv() {
                Ok(Input::Command(Command::Respond { decision, .. })) => {
                    reply = match decision {
                        Decision::Approve => "已批准".into(),
                        Decision::Deny => "已拒绝，没有执行".into(),
                    };
                }
                Ok(Input::Command(Command::Cancel)) => {
                    emit(Event::Cancelled)?;
                    continue;
                }
                _ => return None,
            }
        }
        if stream(&reply, inputs, events)? {
            emit(Event::TextCompleted(reply))?;
            emit(Event::TurnCompleted)?;
        } else {
            emit(Event::Cancelled)?;
        }
    }
    None
}

/// 被取消时返回 `Some(false)`。
fn stream(
    reply: &str,
    inputs: &Receiver<Input>,
    events: &async_channel::Sender<Event>,
) -> Option<bool> {
    for character in reply.chars() {
        events
            .send_blocking(Event::TextDelta(character.to_string()))
            .ok()?;
        match inputs.recv_timeout(DELAY) {
            Ok(Input::Command(Command::Cancel)) => return Some(false),
            Ok(Input::Command(Command::Close)) | Err(RecvTimeoutError::Disconnected) => {
                return None;
            }
            _ => {}
        }
    }
    Some(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn session() -> Session {
        let session = MockProvider
            .start_session(SessionConfig {
                working_directory: ".".into(),
                workspace_access: false,
                instructions: String::new(),
                skill: None,
            })
            .unwrap();
        assert_eq!(next(&session), Event::SessionReady);
        session
    }

    fn next(session: &Session) -> Event {
        session.events().recv_blocking().unwrap()
    }

    /// 返回增量拼接的文本与结束事件。
    fn finish(session: &Session) -> (String, Event) {
        let mut text = String::new();
        loop {
            match next(session) {
                Event::TextDelta(delta) => text.push_str(&delta),
                Event::TextCompleted(complete) => assert_eq!(text, complete),
                event => return (text, event),
            }
        }
    }

    #[test]
    fn streams_several_turns() {
        let session = session();
        for turn in 1..=2 {
            session.send("你好".into()).unwrap();
            let (text, end) = finish(&session);
            assert!(text.starts_with(&format!("第 {turn} 轮")));
            assert_eq!(end, Event::TurnCompleted);
        }
    }

    #[test]
    fn cancels_and_continues() {
        let session = session();
        session.send("长".repeat(1000)).unwrap();
        assert!(matches!(next(&session), Event::TextDelta(_)));
        session.cancel().unwrap();
        assert_eq!(finish(&session).1, Event::Cancelled);
        session.send("继续".into()).unwrap();
        assert_eq!(finish(&session).1, Event::TurnCompleted);
    }

    #[test]
    fn denied_approvals_are_not_executed() {
        let session = session();
        session.send("/approve".into()).unwrap();
        let Event::ApprovalRequested(approval) = next(&session) else {
            panic!("缺少审批请求");
        };
        session.respond(approval.id, Decision::Deny).unwrap();
        assert!(finish(&session).0.contains("没有执行"));
    }

    #[test]
    fn errors_keep_the_session_and_crashes_end_it() {
        let session = session();
        session.send("/error".into()).unwrap();
        assert!(matches!(next(&session), Event::Error(_)));
        session.send("/crash".into()).unwrap();
        assert!(matches!(finish(&session).1, Event::Disconnected(_)));
        assert!(session.events().recv_blocking().is_err());
        assert!(matches!(session.send("x".into()), Err(Error::Disconnected)));
    }

    #[test]
    fn dropping_the_session_stops_the_worker() {
        let session = session();
        let events = session.events();
        session.send("长".repeat(1000)).unwrap();
        drop(session);
        while events.recv_blocking().is_ok() {}
        assert!(events.is_closed());
    }
}
