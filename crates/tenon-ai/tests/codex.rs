//! 使用本机真实的 Codex，默认跳过：
//! `cargo test -p tenon-ai --test codex -- --ignored --test-threads=1 --nocapture`
//! 可用 `TENON_CODEX` 指定可执行文件。除 `signed_out` 外都需要先登录，并消耗少量额度。

use std::{env, path::PathBuf, time::Duration};

use tenon_ai::{
    AgentProvider, Event, Session,
    provider::{Availability, Decision, SessionConfig},
    providers::codex::CodexProvider,
};

fn provider() -> CodexProvider {
    CodexProvider::new(env::var_os("TENON_CODEX").map(PathBuf::from))
}

fn start(directory: &tempfile::TempDir, workspace_access: bool) -> Session {
    provider()
        .start_session(SessionConfig {
            working_directory: directory.path().to_owned(),
            workspace_access,
            instructions: String::new(),
            skill: None,
        })
        .unwrap()
}

struct Turn {
    text: String,
    deltas: usize,
    approvals: usize,
    end: Event,
}

/// 拒绝所有审批；收到 `cancel_after` 个增量后停止。
fn run(session: &Session, prompt: &str, cancel_after: Option<usize>) -> Turn {
    session.send(prompt.into()).unwrap();
    let mut turn = Turn {
        text: String::new(),
        deltas: 0,
        approvals: 0,
        end: Event::SessionReady,
    };
    loop {
        match session.events().recv_blocking().unwrap() {
            Event::TextDelta(_) => {
                turn.deltas += 1;
                if Some(turn.deltas) == cancel_after {
                    session.cancel().unwrap();
                }
            }
            Event::TextCompleted(text) => turn.text.push_str(&text),
            Event::ApprovalRequested(approval) => {
                turn.approvals += 1;
                session.respond(approval.id, Decision::Deny).unwrap();
            }
            end @ (Event::TurnCompleted
            | Event::Cancelled
            | Event::Error(_)
            | Event::Disconnected(_)) => {
                turn.end = end;
                return turn;
            }
            _ => {}
        }
    }
}

#[test]
#[ignore = "需要安装 Codex 且未登录"]
fn signed_out() {
    let detection = provider().detect();
    assert!(matches!(
        detection.availability,
        Availability::Unauthenticated { .. }
    ));
    let directory = tempfile::tempdir().unwrap();
    let session = start(&directory, false);
    let turn = run(&session, "你好", None);
    let Event::Disconnected(reason) = turn.end else {
        panic!("{:?}", turn.end);
    };
    assert!(reason.contains("codex login"), "{reason}");
}

#[test]
#[ignore = "需要登录 Codex"]
fn streams_and_remembers() {
    let directory = tempfile::tempdir().unwrap();
    let session = start(&directory, false);
    let first = run(&session, "请记住数字 42，然后用两句话介绍榫卯。", None);
    assert_eq!(first.end, Event::TurnCompleted);
    assert!(first.deltas > 1);
    let second = run(&session, "我让你记住的数字是什么？只回答数字。", None);
    assert!(second.text.contains("42"), "{}", second.text);
}

#[test]
#[ignore = "需要登录 Codex"]
fn stops_generating() {
    let directory = tempfile::tempdir().unwrap();
    let session = start(&directory, false);
    let turn = run(&session, "写一篇两千字的榫卯历史。", Some(3));
    assert_eq!(turn.end, Event::Cancelled);
}

#[test]
#[ignore = "需要登录 Codex"]
fn denied_commands_do_not_run() {
    let directory = tempfile::tempdir().unwrap();
    let marker = directory.path().join("denied.txt");
    let session = start(&directory, true);
    let prompt = format!(
        "请实际执行命令，在 {} 写入文本 hello。需要权限时请求批准，不要改用其他方法。",
        marker.display()
    );
    let turn = run(&session, &prompt, None);
    assert!(turn.approvals > 0, "没有收到权限请求：{}", turn.text);
    std::thread::sleep(Duration::from_secs(1));
    assert!(!marker.exists());
}
