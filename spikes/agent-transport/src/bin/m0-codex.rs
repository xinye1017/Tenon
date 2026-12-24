//! 对真实 Codex App Server 执行 M0 验证。用法见 `docs/m0-manual-checklist.md`。

#[cfg(windows)]
fn main() -> anyhow::Result<()> {
    windows::main()
}

#[cfg(not(windows))]
fn main() {
    eprintln!("m0-codex 只支持 Windows");
}

#[cfg(windows)]
mod windows {
    use std::{
        env, fs,
        io::{BufRead, BufReader},
        path::{Path, PathBuf},
        process::{Command, Stdio},
        thread,
        time::{Duration, Instant},
    };

    use anyhow::{Context, Result, anyhow, bail, ensure};
    use m0_agent_transport::{
        codex::{CodexServer, Message},
        job::is_process_running,
    };
    use serde_json::{Value, json};

    const TURN_TIMEOUT: Duration = Duration::from_secs(180);

    pub fn main() -> Result<()> {
        let mut args = env::args().skip(1);
        let command = args.next().unwrap_or_default();
        let executable = args
            .next()
            .map_or_else(|| PathBuf::from("codex.cmd"), PathBuf::from);
        match command.as_str() {
            "handshake" => handshake(&executable),
            "exit" => exit(&executable),
            "crash" => crash(&executable),
            "host" => host(&executable),
            "chat" => chat(&executable),
            "cancel" => cancel(&executable),
            "deny" => deny(&executable),
            _ => bail!("用法：m0-codex <handshake|exit|crash|chat|cancel|deny> [codex.cmd 路径]"),
        }
    }

    fn handshake(executable: &Path) -> Result<()> {
        let started = Instant::now();
        let mut server = CodexServer::start(executable)?;
        let info = server.initialize()?;
        println!(
            "PASS initialize（{} ms）：{}",
            started.elapsed().as_millis(),
            info["userAgent"]
        );
        println!("INFO 进程树 PID：{:?}", server.job.process_ids()?);

        let account = read_account(&mut server)?;
        println!(
            "PASS account/read：已登录={}，需要 OpenAI 认证={}",
            !account["account"].is_null(),
            account["requiresOpenaiAuth"]
        );
        println!("PASS thread/start：{}", start_thread(&mut server)?);
        ensure!(
            server.call("tenon/unknown", json!({})).is_err(),
            "未知方法应返回错误"
        );
        println!("PASS 未知方法返回错误，连接保持可用");
        read_account(&mut server)?;
        Ok(())
    }

    fn exit(executable: &Path) -> Result<()> {
        let mut server = CodexServer::start(executable)?;
        server.initialize()?;
        start_thread(&mut server)?;
        let pids = server.job.process_ids()?;
        let started = Instant::now();
        let graceful = server.close_gracefully(Duration::from_secs(30))?;
        println!(
            "{} 关闭 stdin 后整棵进程树自行退出（等待 {} ms，仍存活 {:?}）",
            if graceful { "PASS" } else { "FAIL" },
            started.elapsed().as_millis(),
            server.job.process_ids()?
        );
        drop(server);
        report_dead("关闭 Job 后", &pids)
    }

    /// 强杀托管 Codex 的宿主进程，模拟 Tenon 崩溃；另一个独立启动的 Codex 必须存活。
    fn crash(executable: &Path) -> Result<()> {
        let mut independent = CodexServer::start(executable)?;
        independent.initialize()?;
        let independent_pids = independent.job.process_ids()?;

        let mut host = Command::new(env::current_exe()?)
            .arg("host")
            .arg(executable)
            .stdout(Stdio::piped())
            .spawn()?;
        let mut line = String::new();
        BufReader::new(host.stdout.take().context("缺少 stdout 管道")?).read_line(&mut line)?;
        let pids: Vec<u32> = serde_json::from_str(&line)?;
        ensure!(pids.iter().all(|pid| is_process_running(*pid)));
        println!("INFO 宿主 {} 托管的进程树：{pids:?}", host.id());
        host.kill()?;
        host.wait()?;

        report_dead("宿主被强杀后", &pids)?;
        ensure!(
            independent_pids.iter().all(|pid| is_process_running(*pid)),
            "误杀了独立启动的 Codex"
        );
        println!("PASS 独立启动的 Codex 未受影响：{independent_pids:?}");
        Ok(())
    }

    fn host(executable: &Path) -> Result<()> {
        let mut server = CodexServer::start(executable)?;
        server.initialize()?;
        println!("{}", serde_json::to_string(&server.job.process_ids()?)?);
        thread::sleep(Duration::from_secs(120));
        Ok(())
    }

    fn chat(executable: &Path) -> Result<()> {
        let (mut server, thread) = start_logged_in(executable)?;
        let first = run_turn(
            &mut server,
            &thread,
            "请记住数字 42，然后用两句话介绍榫卯。",
            |_| false,
        )?;
        ensure!(first.status == "completed", "第一轮状态：{}", first.status);
        ensure!(first.deltas > 1, "没有收到流式增量");
        println!(
            "PASS 流式回答：{} 个增量，首个增量 {:?}",
            first.deltas, first.first_delta
        );
        let second = run_turn(
            &mut server,
            &thread,
            "我让你记住的数字是什么？只回答数字。",
            |_| false,
        )?;
        ensure!(
            second.text.contains("42"),
            "第二轮丢失上下文：{}",
            second.text
        );
        println!("PASS 两轮会话：{}", second.text.trim());
        Ok(())
    }

    fn cancel(executable: &Path) -> Result<()> {
        let (mut server, thread) = start_logged_in(executable)?;
        let turn = run_turn(
            &mut server,
            &thread,
            "写一篇两千字的榫卯历史。",
            |turn| turn.deltas >= 3,
        )?;
        ensure!(turn.status == "interrupted", "取消后状态：{}", turn.status);
        println!("PASS turn/interrupt：共收到 {} 个增量后中断", turn.deltas);
        Ok(())
    }

    fn deny(executable: &Path) -> Result<()> {
        let marker = env::temp_dir().join(format!("tenon-m0-deny-{}.txt", std::process::id()));
        let (mut server, thread) = start_logged_in(executable)?;
        let prompt = format!(
            "请实际执行命令，在 {} 写入文本 hello。需要权限时请求批准，不要改用其他方法。",
            marker.display()
        );
        let turn = run_turn(&mut server, &thread, &prompt, |_| false)?;
        let written = marker.exists();
        if written {
            fs::remove_file(&marker)?;
        }
        ensure!(turn.approvals > 0, "没有收到权限请求：{}", turn.text);
        ensure!(!written, "拒绝后文件仍被写入");
        println!("PASS 拒绝了 {} 个权限请求，文件未写入", turn.approvals);
        Ok(())
    }

    #[derive(Default)]
    struct Turn {
        id: String,
        text: String,
        status: String,
        deltas: usize,
        approvals: usize,
        first_delta: Option<Duration>,
        interrupted: bool,
    }

    /// 执行一轮对话，所有权限请求一律拒绝。
    fn run_turn(
        server: &mut CodexServer,
        thread: &str,
        prompt: &str,
        should_cancel: impl Fn(&Turn) -> bool,
    ) -> Result<Turn> {
        let started = Instant::now();
        let request = server.request(
            "turn/start",
            json!({
                "threadId": thread,
                "input": [{ "type": "text", "text": prompt, "text_elements": [] }],
            }),
        )?;
        let mut turn = Turn::default();
        while started.elapsed() < TURN_TIMEOUT {
            match server.receive(Duration::from_secs(1))? {
                Some(Message::Response { id, result }) if id == request => {
                    let response = result.map_err(|error| anyhow!("turn/start：{error}"))?;
                    turn.id = text(&response["turn"]["id"])?;
                }
                Some(Message::Notification { method, params }) => match method.as_str() {
                    "item/agentMessage/delta" => {
                        turn.first_delta.get_or_insert(started.elapsed());
                        turn.deltas += 1;
                        turn.text
                            .push_str(params["delta"].as_str().unwrap_or_default());
                    }
                    "turn/completed" => {
                        turn.status = text(&params["turn"]["status"])?;
                        if turn.status == "failed" {
                            bail!("turn 失败：{}", params["turn"]["error"]["message"]);
                        }
                        return Ok(turn);
                    }
                    _ => {}
                },
                Some(Message::Request { id, method, .. }) => {
                    let result = match method.as_str() {
                        "item/commandExecution/requestApproval"
                        | "item/fileChange/requestApproval" => json!({ "decision": "decline" }),
                        "item/permissions/requestApproval" => {
                            json!({ "permissions": {}, "scope": "turn" })
                        }
                        _ => bail!("未处理的服务端请求：{method}"),
                    };
                    turn.approvals += 1;
                    println!("INFO 拒绝 {method}");
                    server.respond(&id, result)?;
                }
                _ => {}
            }
            if !turn.interrupted && !turn.id.is_empty() && should_cancel(&turn) {
                turn.interrupted = true;
                server.request(
                    "turn/interrupt",
                    json!({ "threadId": thread, "turnId": turn.id }),
                )?;
            }
        }
        bail!("turn 超时")
    }

    fn start_logged_in(executable: &Path) -> Result<(CodexServer, String)> {
        let mut server = CodexServer::start(executable)?;
        server.initialize()?;
        let account = read_account(&mut server)?;
        if account["account"].is_null() && account["requiresOpenaiAuth"] == true {
            bail!("NOT RUN：Codex 未登录，请先运行 `codex login`");
        }
        let thread = start_thread(&mut server)?;
        Ok((server, thread))
    }

    fn read_account(server: &mut CodexServer) -> Result<Value> {
        server.call("account/read", json!({ "refreshToken": false }))
    }

    fn start_thread(server: &mut CodexServer) -> Result<String> {
        let response = server.call(
            "thread/start",
            json!({
                "cwd": env::current_dir()?,
                "sandbox": "read-only",
                "approvalPolicy": "on-request",
                "ephemeral": true,
            }),
        )?;
        text(&response["thread"]["id"])
    }

    fn report_dead(label: &str, pids: &[u32]) -> Result<()> {
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(10) {
            if pids.iter().all(|pid| !is_process_running(*pid)) {
                println!(
                    "PASS {label}，原有 {} 个进程均已退出（{} ms）",
                    pids.len(),
                    started.elapsed().as_millis()
                );
                return Ok(());
            }
            thread::sleep(Duration::from_millis(10));
        }
        bail!("{label}仍有残留进程")
    }

    fn text(value: &Value) -> Result<String> {
        value
            .as_str()
            .map(str::to_owned)
            .context("响应缺少字符串字段")
    }
}
