//! Codex App Server 的最小 stdio 客户端。消息格式以
//! `codex app-server generate-json-schema`（0.180.0）的输出为准：逐行 JSON，不含 `jsonrpc` 字段。

use std::{
    io::{BufRead, BufReader, Write},
    path::Path,
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc::{Receiver, RecvTimeoutError, sync_channel},
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};

use crate::job::ProcessJob;

const QUEUE_CAPACITY: usize = 1024;
const CALL_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, PartialEq)]
pub enum Message {
    Response {
        id: i64,
        result: Result<Value, Value>,
    },
    Request {
        id: Value,
        method: String,
        params: Value,
    },
    Notification {
        method: String,
        params: Value,
    },
    Malformed(String),
}

impl Message {
    pub fn parse(line: &str) -> Self {
        let Ok(Value::Object(mut fields)) = serde_json::from_str::<Value>(line) else {
            return Self::Malformed(line.to_owned());
        };
        let mut take = |name: &str| fields.remove(name);
        let id = take("id");
        let params = take("params").unwrap_or_default();
        match (id, take("method")) {
            (Some(id), Some(Value::String(method))) => Self::Request { id, method, params },
            (None, Some(Value::String(method))) => Self::Notification { method, params },
            (Some(Value::Number(id)), None) if id.is_i64() => Self::Response {
                id: id.as_i64().unwrap_or_default(),
                result: match take("error") {
                    Some(error) => Err(error),
                    None => Ok(take("result").unwrap_or_default()),
                },
            },
            _ => Self::Malformed(line.to_owned()),
        }
    }
}

pub struct CodexServer {
    pub job: ProcessJob,
    child: Child,
    stdin: Option<ChildStdin>,
    messages: Receiver<Message>,
    next_id: i64,
}

impl CodexServer {
    pub fn start(executable: &Path) -> Result<Self> {
        let job = ProcessJob::new()?;
        let mut child = job
            .spawn(
                Command::new(executable)
                    .arg("app-server")
                    .stdin(Stdio::piped())
                    .stdout(Stdio::piped())
                    // 日志可能含账号与环境信息，spike 不保存也不转发。
                    .stderr(Stdio::null()),
            )
            .with_context(|| format!("无法启动 {}", executable.display()))?;

        let stdout = child.stdout.take().context("缺少 stdout 管道")?;
        let (sender, messages) = sync_channel(QUEUE_CAPACITY);
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                if sender.send(Message::parse(&line)).is_err() {
                    break;
                }
            }
        });

        Ok(Self {
            stdin: child.stdin.take(),
            job,
            child,
            messages,
            next_id: 0,
        })
    }

    pub fn initialize(&mut self) -> Result<Value> {
        let response = self.call(
            "initialize",
            json!({
                "clientInfo": {
                    "name": "tenon",
                    "title": "Tenon",
                    "version": env!("CARGO_PKG_VERSION"),
                },
                "capabilities": null,
            }),
        )?;
        self.send(&json!({ "method": "initialized" }))?;
        Ok(response)
    }

    /// 发送请求并等待响应；期间到达的通知会被丢弃，仅适用于没有进行中 turn 的阶段。
    pub fn call(&mut self, method: &str, params: Value) -> Result<Value> {
        let expected = self.request(method, params)?;
        let deadline = Instant::now() + CALL_TIMEOUT;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            match self.receive(remaining)? {
                Some(Message::Response { id, result }) if id == expected => {
                    return result.map_err(|error| anyhow::anyhow!("{method} 失败：{error}"));
                }
                Some(_) => {}
                None => bail!("{method} 超时"),
            }
        }
    }

    pub fn request(&mut self, method: &str, params: Value) -> Result<i64> {
        self.next_id += 1;
        self.send(&json!({ "id": self.next_id, "method": method, "params": params }))?;
        Ok(self.next_id)
    }

    pub fn respond(&mut self, id: &Value, result: Value) -> Result<()> {
        self.send(&json!({ "id": id, "result": result }))
    }

    /// 超时返回 `None`；进程关闭 stdout 返回错误。
    pub fn receive(&self, timeout: Duration) -> Result<Option<Message>> {
        match self.messages.recv_timeout(timeout) {
            Ok(message) => Ok(Some(message)),
            Err(RecvTimeoutError::Timeout) => Ok(None),
            Err(RecvTimeoutError::Disconnected) => bail!("app-server 已断开"),
        }
    }

    /// 关闭 stdin 请求正常退出，返回整棵进程树是否在 `timeout` 内自行退出。
    pub fn close_gracefully(&mut self, timeout: Duration) -> Result<bool> {
        self.stdin = None;
        let deadline = Instant::now() + timeout;
        loop {
            let exited = self.child.try_wait()?.is_some();
            if exited && self.job.process_ids()?.is_empty() {
                return Ok(true);
            }
            if Instant::now() >= deadline {
                return Ok(false);
            }
            thread::sleep(Duration::from_millis(20));
        }
    }

    fn send(&mut self, message: &Value) -> Result<()> {
        let stdin = self.stdin.as_mut().context("连接已关闭")?;
        let mut line = serde_json::to_vec(message)?;
        line.push(b'\n');
        stdin.write_all(&line)?;
        stdin.flush()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_messages_without_a_jsonrpc_field() {
        assert_eq!(
            Message::parse(r#"{"id":1,"result":{"ok":true}}"#),
            Message::Response {
                id: 1,
                result: Ok(json!({ "ok": true })),
            }
        );
        assert_eq!(
            Message::parse(r#"{"error":{"code":-32600},"id":2}"#),
            Message::Response {
                id: 2,
                result: Err(json!({ "code": -32600 })),
            }
        );
        assert_eq!(
            Message::parse(r#"{"id":"a","method":"item/fileChange/requestApproval","params":{}}"#),
            Message::Request {
                id: json!("a"),
                method: "item/fileChange/requestApproval".into(),
                params: json!({}),
            }
        );
        assert_eq!(
            Message::parse(r#"{"method":"item/agentMessage/delta","params":{"delta":"榫"}}"#),
            Message::Notification {
                method: "item/agentMessage/delta".into(),
                params: json!({ "delta": "榫" }),
            }
        );
    }

    #[test]
    fn keeps_malformed_lines_instead_of_failing() {
        for line in ["", "not json", "[]", "{}", r#"{"id":{},"result":1}"#] {
            assert_eq!(Message::parse(line), Message::Malformed(line.into()));
        }
    }
}
