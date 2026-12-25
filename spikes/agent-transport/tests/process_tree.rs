#![cfg(windows)]

use std::{
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use m0_agent_transport::job::{ProcessJob, is_process_running};

/// 与 `codex.cmd` 相同的形状：cmd.exe 包装脚本再启动真正的工作进程。
fn wrapped_command() -> Command {
    let mut command = Command::new("cmd.exe");
    command
        .args(["/d", "/c", "ping -n 120 127.0.0.1 & rem"])
        .stdin(Stdio::null())
        .stdout(Stdio::null());
    command
}

fn wait_until(condition: impl Fn() -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if condition() {
            return true;
        }
        thread::sleep(Duration::from_millis(20));
    }
    false
}

fn spawn_tree(job: &ProcessJob) -> (Child, Vec<u32>) {
    let child = job.spawn(&mut wrapped_command()).unwrap();
    assert!(wait_until(|| job.process_ids().unwrap().len() >= 2));
    (child, job.process_ids().unwrap())
}

#[test]
fn closing_the_job_kills_grandchildren() {
    let job = ProcessJob::new().unwrap();
    let (mut child, pids) = spawn_tree(&job);
    drop(job);
    child.wait().unwrap();
    assert!(wait_until(|| {
        pids.iter().all(|pid| !is_process_running(*pid))
    }));
}

#[test]
fn terminating_one_job_leaves_other_trees_running() {
    let ours = ProcessJob::new().unwrap();
    let other = ProcessJob::new().unwrap();
    let (mut our_child, our_pids) = spawn_tree(&ours);
    let (mut other_child, other_pids) = spawn_tree(&other);

    ours.terminate().unwrap();
    our_child.wait().unwrap();

    assert!(wait_until(|| {
        our_pids.iter().all(|pid| !is_process_running(*pid))
    }));
    assert!(other_pids.iter().all(|pid| is_process_running(*pid)));

    drop(other);
    other_child.wait().unwrap();
}
