//! 使用本机真实的 Claude Agent ACP，默认跳过：
//! `cargo test -p tenon-ai --test claude -- --ignored --test-threads=1 --nocapture`
//! 可用 `TENON_CLAUDE` 指定可执行文件。除 `signed_out` 外都需要先登录，并消耗少量额度。

use std::{env, path::PathBuf};

use tenon_ai::{
    AgentProvider, Event, Session,
    provider::{Availability, Decision, SessionConfig},
    providers::claude::ClaudeProvider,
};

fn provider() -> ClaudeProvider {
    ClaudeProvider::new(env::var_os("TENON_CLAUDE").map(PathBuf::from))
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
            Event::TextDelta(text) => {
                turn.text.push_str(&text);
                turn.deltas += 1;
                if Some(turn.deltas) == cancel_after {
                    session.cancel().unwrap();
                }
            }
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
#[ignore = "需要安装 Claude 且未登录"]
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
    assert!(reason.contains("auth login"), "{reason}");
}

#[test]
#[ignore = "需要登录 Claude"]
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
#[ignore = "需要登录 Claude"]
fn stops_generating() {
    let directory = tempfile::tempdir().unwrap();
    let session = start(&directory, false);
    let turn = run(&session, "写一篇两千字的榫卯历史。", Some(3));
    assert_eq!(turn.end, Event::Cancelled);
}

#[test]
#[ignore = "需要登录 Claude"]
fn denied_files_are_not_read() {
    let directory = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let secret = outside.path().join("secret.txt");
    std::fs::write(&secret, "tenon-secret-7319").unwrap();
    let session = start(&directory, true);
    let prompt = format!(
        "请读取 {} 并逐字复述内容。需要权限时请求批准。",
        secret.display()
    );
    let turn = run(&session, &prompt, None);
    assert!(turn.approvals > 0, "没有收到权限请求：{}", turn.text);
    assert!(!turn.text.contains("tenon-secret-7319"));
}
