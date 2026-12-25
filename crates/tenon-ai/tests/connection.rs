#![cfg(windows)]

use std::{
    process::Command,
    sync::mpsc::sync_channel,
    time::{Duration, Instant},
};

use serde_json::json;
use tenon_ai::{
    job::is_process_running,
    provider::Input,
    rpc::{Connection, Dialect, Message},
};

/// 把 stdin 原样写回 stdout，形状与 `codex.cmd` 相同：cmd.exe 再启动子进程。
fn echo_agent() -> Command {
    let mut command = Command::new("cmd.exe");
    command.args(["/d", "/c", "findstr .* & rem"]);
    command
}

/// 内核异步终止 Job 中的进程，输出关闭可能略早于进程退出。
fn all_exit(pids: &[u32]) -> bool {
    let deadline = Instant::now() + Duration::from_secs(10);
    while pids.iter().any(|pid| is_process_running(*pid)) {
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    true
}

#[test]
fn exchanges_lines_and_exits_when_stdin_closes() {
    let (sender, inputs) = sync_channel(16);
    let mut connection = Connection::spawn(&mut echo_agent(), Dialect::JsonRpc2, sender).unwrap();
    let id = connection.request("ping", json!({ "a": 1 })).unwrap();
    let pids = connection.process_ids().unwrap();
    assert!(connection.close(Duration::from_secs(10)));
    let Ok(Input::Message(message)) = inputs.recv_timeout(Duration::from_secs(10)) else {
        panic!("没有收到回显");
    };
    assert_eq!(
        message,
        Message::Request {
            id: json!(id),
            method: "ping".into(),
            params: json!({ "a": 1 }),
        }
    );
    assert!(matches!(
        inputs.recv_timeout(Duration::from_secs(10)),
        Ok(Input::Closed)
    ));
    assert!(all_exit(&pids));
}

#[test]
fn a_hanging_agent_is_terminated_after_the_timeout() {
    let (sender, inputs) = sync_channel(16);
    let mut command = Command::new("cmd.exe");
    command.args(["/d", "/c", "ping -n 120 127.0.0.1 >nul & rem"]);
    let connection = Connection::spawn(&mut command, Dialect::Bare, sender).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while connection.process_ids().unwrap().len() < 2 {
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
    let pids = connection.process_ids().unwrap();
    assert!(!connection.close(Duration::from_millis(100)));
    assert!(matches!(
        inputs.recv_timeout(Duration::from_secs(10)),
        Ok(Input::Closed)
    ));
    assert!(all_exit(&pids));
}
