use std::{
    io::{self, BufRead, BufReader, Read, Write},
    process::{ChildStdin, Command, Stdio},
    sync::mpsc::SyncSender,
    thread,
    time::Duration,
};

use serde_json::{Value, json};

use crate::{process::ManagedProcess, provider::Input};

/// 超过此长度的单行视为协议错误，避免异常输出耗尽内存。
const MAX_LINE_BYTES: u64 = 16 * 1024 * 1024;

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
    /// 内容可能敏感，只保留长度。
    Malformed {
        length: usize,
    },
}

impl Message {
    pub fn parse(line: &str) -> Self {
        let malformed = Self::Malformed { length: line.len() };
        let Ok(Value::Object(mut fields)) = serde_json::from_str::<Value>(line) else {
            return malformed;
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
            _ => malformed,
        }
    }
}

/// Codex 省略 `jsonrpc` 字段，ACP 要求带上。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dialect {
    Bare,
    JsonRpc2,
}

/// 通过 stdio 交换逐行 JSON 的外部进程。
pub struct Connection {
    process: ManagedProcess,
    stdin: Option<ChildStdin>,
    dialect: Dialect,
    next_id: i64,
}

impl Connection {
    pub fn spawn(
        command: &mut Command,
        dialect: Dialect,
        input: SyncSender<Input>,
    ) -> io::Result<Self> {
        let mut process = ManagedProcess::spawn(
            command
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                // 日志可能含账号与环境信息，不保存也不转发。
                .stderr(Stdio::null()),
        )?;
        let child = process.child_mut();
        let stdin = child.stdin.take();
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| io::Error::other("缺少 stdout 管道"))?;
        thread::Builder::new()
            .name("agent-reader".into())
            .spawn(move || {
                read_lines(BufReader::new(stdout), |line| {
                    input.send(Input::Message(Message::parse(line))).is_ok()
                });
                let _ = input.send(Input::Closed);
            })?;
        Ok(Self {
            process,
            stdin,
            dialect,
            next_id: 0,
        })
    }

    pub fn request(&mut self, method: &str, params: Value) -> io::Result<i64> {
        self.next_id += 1;
        self.write(json!({ "id": self.next_id, "method": method, "params": params }))?;
        Ok(self.next_id)
    }

    pub fn notify(&mut self, method: &str, params: Option<Value>) -> io::Result<()> {
        let mut message = json!({ "method": method });
        if let Some(params) = params {
            message["params"] = params;
        }
        self.write(message)
    }

    pub fn respond(&mut self, id: &Value, result: Value) -> io::Result<()> {
        self.write(json!({ "id": id, "result": result }))
    }

    pub fn reject(&mut self, id: &Value, message: &str) -> io::Result<()> {
        self.write(json!({ "id": id, "error": { "code": -32601, "message": message } }))
    }

    /// 关闭 stdin 请求正常退出，超时后强制终止整棵进程树。
    pub fn close(mut self, timeout: Duration) -> bool {
        self.stdin = None;
        self.process.wait(timeout)
    }

    #[cfg(windows)]
    pub fn process_ids(&self) -> io::Result<Vec<u32>> {
        self.process.process_ids()
    }

    fn write(&mut self, mut message: Value) -> io::Result<()> {
        if self.dialect == Dialect::JsonRpc2 {
            message["jsonrpc"] = "2.0".into();
        }
        let stdin = self
            .stdin
            .as_mut()
            .ok_or_else(|| io::Error::from(io::ErrorKind::BrokenPipe))?;
        let mut line = serde_json::to_vec(&message)?;
        line.push(b'\n');
        stdin.write_all(&line)?;
        stdin.flush()
    }
}

/// 逐行读取直到输入结束、单行过长或 `handle` 返回 `false`。非 UTF-8 字节按替换字符处理。
fn read_lines(mut reader: impl BufRead, mut handle: impl FnMut(&str) -> bool) {
    let mut line = Vec::new();
    loop {
        line.clear();
        match reader
            .by_ref()
            .take(MAX_LINE_BYTES)
            .read_until(b'\n', &mut line)
        {
            Ok(0) | Err(_) => return,
            Ok(_) if line.last() != Some(&b'\n') && line.len() as u64 == MAX_LINE_BYTES => return,
            Ok(_) => {}
        }
        let text = String::from_utf8_lossy(&line);
        let text = text.trim();
        if !text.is_empty() && !handle(text) {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_messages_with_and_without_a_jsonrpc_field() {
        for prefix in ["", r#""jsonrpc":"2.0","#] {
            assert_eq!(
                Message::parse(&format!(r#"{{{prefix}"id":1,"result":{{"ok":true}}}}"#)),
                Message::Response {
                    id: 1,
                    result: Ok(json!({ "ok": true })),
                }
            );
        }
        assert_eq!(
            Message::parse(r#"{"error":{"code":-32600},"id":2}"#),
            Message::Response {
                id: 2,
                result: Err(json!({ "code": -32600 })),
            }
        );
        assert_eq!(
            Message::parse(r#"{"id":"a","method":"approve","params":{}}"#),
            Message::Request {
                id: json!("a"),
                method: "approve".into(),
                params: json!({}),
            }
        );
        assert_eq!(
            Message::parse(r#"{"method":"delta","params":{"delta":"榫"}}"#),
            Message::Notification {
                method: "delta".into(),
                params: json!({ "delta": "榫" }),
            }
        );
    }

    #[test]
    fn malformed_lines_do_not_stop_the_stream() {
        for line in ["not json", "[]", "{}", r#"{"id":{},"result":1}"#] {
            assert_eq!(
                Message::parse(line),
                Message::Malformed { length: line.len() }
            );
        }
        let mut lines = Vec::new();
        read_lines(&b"a\r\n\n\xFF\nlast"[..], |line| {
            lines.push(line.to_owned());
            true
        });
        assert_eq!(lines, ["a", "\u{FFFD}", "last"]);
    }
}
