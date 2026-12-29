use std::{fs, path::Path};

use crate::provider::{AgentProvider, Decision, Event, SessionConfig};

/// 在独立会话中完成一次请求并返回最后一条消息。不提供工作区与工具；释放返回的 future 即取消。
pub async fn run(
    provider: &dyn AgentProvider,
    data_directory: &Path,
    instructions: &str,
    prompt: String,
) -> Result<String, String> {
    let working_directory = data_directory.join("agent-workspace");
    fs::create_dir_all(&working_directory)
        .map_err(|error| format!("无法创建 {}：{error}", working_directory.display()))?;
    let session = provider
        .start_session(SessionConfig {
            working_directory,
            workspace_access: false,
            instructions: instructions.to_owned(),
            skill: None,
        })
        .map_err(|error| error.to_string())?;
    session.send(prompt).map_err(|error| error.to_string())?;
    let events = session.events();
    let mut reply = String::new();
    let mut complete = false;
    while let Ok(event) = events.recv().await {
        match event {
            Event::TextDelta(text) => {
                if std::mem::take(&mut complete) {
                    reply.clear();
                }
                reply.push_str(&text);
            }
            Event::TextCompleted(text) => {
                reply = text;
                complete = true;
            }
            Event::ApprovalRequested(approval) => {
                session
                    .respond(approval.id, Decision::Deny)
                    .map_err(|error| error.to_string())?;
            }
            Event::TurnCompleted => return Ok(reply),
            Event::Cancelled => return Err("已取消".into()),
            Event::Error(message) | Event::Disconnected(message) => return Err(message),
            Event::SessionReady
            | Event::ModelSelected(_)
            | Event::Stalled(_)
            | Event::ToolStarted { .. }
            | Event::ToolCompleted { .. }
            | Event::QuotaUpdated(_)
            | Event::UsageUpdated(_) => {}
        }
    }
    Err("会话已断开".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::mock::MockProvider;

    fn ask(prompt: &str) -> Result<String, String> {
        let data = tempfile::tempdir().unwrap();
        let (sender, receiver) = async_channel::bounded(1);
        let (path, prompt) = (data.path().to_owned(), prompt.to_owned());
        std::thread::spawn(move || {
            let mut context = std::task::Context::from_waker(std::task::Waker::noop());
            let mut reply = Box::pin(run(&MockProvider, &path, "", prompt));
            loop {
                if let std::task::Poll::Ready(reply) = reply.as_mut().poll(&mut context) {
                    return sender.send_blocking(reply);
                }
                std::thread::yield_now();
            }
        });
        receiver.recv_blocking().unwrap()
    }

    #[test]
    fn returns_the_reply_and_denies_tools() {
        assert!(ask("你好").unwrap().starts_with("第 1 轮"));
        assert_eq!(ask("/approve").unwrap(), "已拒绝，没有执行");
        assert_eq!(ask("/error").unwrap_err(), "模拟的错误");
        assert_eq!(ask("/crash").unwrap_err(), "模拟的进程退出");
    }
}
