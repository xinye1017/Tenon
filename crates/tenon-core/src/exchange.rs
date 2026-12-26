//! 只处理用户明确提供的内容。导出记录沿 current_node 的父链读取，不合并其他分支。
use serde::Deserialize;
use serde_json::Value;
use std::collections::HashSet;

pub const REBUILT: &str = "> [!note] 模型重建 · 请与原文核对，交互并非原始导出。";

pub fn import(text: &str) -> Result<String, String> {
    let input = text.trim();
    if input.is_empty() || input.len() > 16 * 1024 * 1024 {
        return Err("请选择非空且不超过 16 MiB 的内容".into());
    }
    if let Some(block) = crate::interactive::wrap(input) {
        return Ok(block);
    }
    if input.starts_with(['[', '{']) {
        if let Ok(json) = serde_json::from_str::<Value>(input) {
            let chats = json
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or(std::slice::from_ref(&json));
            let mut out = Vec::new();
            for chat in chats {
                let Some(markdown) = conversation(chat) else {
                    return Ok(static_source(input));
                };
                out.push(markdown);
            }
            if !out.is_empty() {
                return Ok(out.join("\n\n---\n\n"));
            }
        }
        return Ok(static_source(input));
    }
    if input.starts_with('<') {
        return Ok(static_source(input));
    }
    Ok(text.to_owned())
}

fn static_source(text: &str) -> String {
    let n = text
        .split(|c| c != '`')
        .map(str::len)
        .max()
        .unwrap_or(0)
        .max(2)
        + 1;
    let fence = if n > 128 {
        "~".repeat(
            text.split(|c| c != '~')
                .map(str::len)
                .max()
                .unwrap_or(0)
                .max(2)
                + 1,
        )
    } else {
        "`".repeat(n)
    };
    format!("> 静态保留 · 无法直接还原交互\n\n{fence}text\n{text}\n{fence}\n")
}

fn conversation(chat: &Value) -> Option<String> {
    let nodes = chat.get("mapping")?.as_object()?;
    let mut id = chat.get("current_node")?.as_str()?;
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    loop {
        if !seen.insert(id) {
            return None;
        }
        let node = nodes.get(id)?;
        let msg = &node["message"];
        let role = match msg["author"]["role"].as_str() {
            Some("assistant") => Some("ChatGPT"),
            Some("user") => Some("用户"),
            _ => None,
        };
        if let Some(role) = role {
            let parts = msg["content"]["parts"].as_array()?;
            let content = parts
                .iter()
                .map(|p| p.as_str().unwrap_or("[非文本附件未导入]"))
                .collect::<Vec<_>>()
                .join("\n");
            out.push(format!("## {role}\n\n{content}"));
        }
        let Some(parent) = node["parent"].as_str() else {
            break;
        };
        id = parent;
    }
    if out.is_empty() {
        return None;
    }
    out.reverse();
    Some(format!(
        "# {}\n\n{}",
        chat["title"].as_str().unwrap_or("ChatGPT"),
        out.join("\n\n")
    ))
}

/// Agent 只能返回 Markdown，不能指定路径或动作。
pub fn response(reply: &str, reconstruct: bool) -> Result<String, String> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Answer {
        markdown: String,
    }
    let Answer { markdown } =
        serde_json::from_str(reply).map_err(|_| "模型没有返回单一 markdown 字段，未写入")?;
    if markdown.trim().is_empty()
        || markdown.len() > 1024 * 1024
        || markdown.contains('\0')
        || !crate::interactive::diagnose(&markdown).is_empty()
    {
        return Err("返回内容为空、过大或有无效组件，未写入".into());
    }
    Ok(if reconstruct {
        format!("{REBUILT}\n\n{markdown}")
    } else {
        markdown
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn imports_active_branch_and_preserves_unknown_data() {
        let chat = serde_json::json!({"current_node":"b","mapping":{
            "a":{"message":{"author":{"role":"user"},"content":{"parts":["question"]}}},
            "b":{"parent":"a","message":{"author":{"role":"assistant"},"content":{"parts":["answer"]}}},
            "c":{"message":{"author":{"role":"assistant"},"content":{"parts":["other"]}}}
        }});
        let text = import(&chat.to_string()).unwrap();
        assert!(text.contains("question") && text.contains("answer") && !text.contains("other"));
        assert!(import("<script>x</script>").unwrap().contains("```text"));
        assert!(response(r#"{"markdown":"ok","path":"a.md"}"#, false).is_err());
        assert!(
            response(r#"{"markdown":"ok"}"#, true)
                .unwrap()
                .starts_with(REBUILT)
        );
    }
}
