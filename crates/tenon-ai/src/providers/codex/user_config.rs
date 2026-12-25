//! 用户 `config.toml` 中的模型与接口。由 Codex 解析，经 `config/read` 取得；Tenon 只读取。

use std::{collections::BTreeMap, env, fs, path::PathBuf};

use serde_json::{Map, Value, json};

use crate::redact::{Redactor, host};

/// 不实现 `Debug`：内容可能含密钥。
#[derive(Default)]
pub struct UserConfig {
    config: Value,
    /// Codex 启动时还会读取 `CODEX_HOME/.env`。
    dotenv: BTreeMap<String, String>,
}

impl UserConfig {
    /// `response` 是 `config/read` 的结果。
    pub fn new(response: &Value) -> Self {
        let home = env::var_os("CODEX_HOME")
            .filter(|path| !path.is_empty())
            .map(PathBuf::from)
            .or_else(|| Some(env::home_dir()?.join(".codex")));
        let text = home.and_then(|home| fs::read_to_string(home.join(".env")).ok());
        Self {
            config: response["config"].clone(),
            dotenv: parse_dotenv(&text.unwrap_or_default()),
        }
    }

    fn variable(&self, name: &str) -> Option<String> {
        env::var(name)
            .ok()
            .or_else(|| self.dotenv.get(name).cloned())
            .filter(|value| !value.is_empty())
    }

    fn provider_id(&self) -> &str {
        self.config["model_provider"].as_str().unwrap_or("openai")
    }

    fn provider(&self) -> &Value {
        &self.config["model_providers"][self.provider_id()]
    }

    /// 提供方要求、但当前环境中没有的变量名。
    pub fn missing_key(&self) -> Option<&str> {
        self.provider()["env_key"]
            .as_str()
            .filter(|name| self.variable(name).is_none())
    }

    pub fn summary(&self) -> String {
        let model = self.config["model"].as_str().unwrap_or("默认");
        let endpoint = match self.provider()["base_url"].as_str() {
            Some(url) => format!("{}（{}）", self.provider_id(), host(url)),
            None => self.provider_id().to_owned(),
        };
        format!("模型 {model} · {endpoint}")
    }

    /// 用于排查问题，只含变量名，不含取值。
    pub fn diagnostics(&self) -> String {
        let credential = self.provider()["env_key"]
            .as_str()
            .unwrap_or("Codex 登录或 config.toml");
        format!("认证 {credential}")
    }

    /// 逐个关闭用户的 MCP 服务器；空的 `mcp_servers` 不会覆盖已有配置。
    pub fn disabled_servers(&self) -> Value {
        let servers: Map<_, _> = self.config["mcp_servers"]
            .as_object()
            .into_iter()
            .flatten()
            .map(|(name, _)| (name.clone(), json!({ "enabled": false })))
            .collect();
        servers.into()
    }

    pub fn redactor(&self) -> Redactor {
        let provider = self.provider();
        let variable = |name: &Value| self.variable(name.as_str()?);
        let values = |field: &str| provider[field].as_object().into_iter().flatten();
        let text = |value: &Value| value.as_str().map(str::to_owned);
        Redactor::from_values(
            [
                variable(&provider["env_key"]),
                text(&provider["experimental_bearer_token"]),
            ]
            .into_iter()
            .chain(values("http_headers").map(|(_, value)| text(value)))
            .chain(values("query_params").map(|(_, value)| text(value)))
            .chain(values("env_http_headers").map(|(_, name)| variable(name)))
            .flatten(),
        )
    }
}

fn parse_dotenv(text: &str) -> BTreeMap<String, String> {
    text.lines()
        .filter_map(|line| {
            let line = line.trim().trim_start_matches("export ");
            let (name, value) = line.split_once('=')?;
            let value = value.trim().trim_matches(['"', '\'']);
            (!name.starts_with('#')).then(|| (name.trim().to_owned(), value.to_owned()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> UserConfig {
        UserConfig::new(&json!({ "config": {
            "model": "vendor-coder",
            "model_provider": "vendor",
            "model_providers": { "vendor": {
                "base_url": "https://user:pass@api.example/v1",
                "env_key": "TENON_TEST_MISSING_KEY",
                "experimental_bearer_token": "bearer-secret",
                "http_headers": { "X-Key": "header-secret" },
            } },
            "mcp_servers": { "files": { "command": "x" }, "a.b": {} },
        } }))
    }

    #[test]
    fn describes_the_connection_without_secrets() {
        let config = config();
        assert_eq!(config.missing_key(), Some("TENON_TEST_MISSING_KEY"));
        assert_eq!(
            config.summary(),
            "模型 vendor-coder · vendor（api.example）"
        );
        assert_eq!(
            config.redactor().apply("bearer-secret / header-secret"),
            "••• / •••"
        );
        assert_eq!(UserConfig::default().summary(), "模型 默认 · openai");
    }

    #[test]
    fn reads_keys_from_the_dotenv_file() {
        let mut config = config();
        config.dotenv = parse_dotenv(
            "# 注释
#A=1
export TENON_TEST_MISSING_KEY=\"dotenv-secret\"
",
        );
        assert_eq!(config.dotenv.len(), 1);
        assert_eq!(config.missing_key(), None);
        assert_eq!(config.redactor().apply("dotenv-secret"), "•••");
    }

    #[test]
    fn turns_off_every_server_by_name() {
        assert_eq!(
            config().disabled_servers(),
            json!({ "files": { "enabled": false }, "a.b": { "enabled": false } })
        );
        assert_eq!(UserConfig::default().disabled_servers(), json!({}));
    }
}
