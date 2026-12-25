//! 用户级 Claude 配置中的连接与模型设置，见 ADR 0004。只读取文件，不运行其中的命令。

use std::{
    collections::BTreeMap,
    env, fs, io,
    path::{Path, PathBuf},
};

use serde_json::{Map, Value};

use crate::redact::{Redactor, host};

/// 只有这些环境变量会传给会话；其他变量可能改变 Claude 的权限或行为。
const VARIABLES: &[&str] = &[
    // 接口与认证
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "ANTHROPIC_BASE_URL",
    "ANTHROPIC_BETAS",
    "ANTHROPIC_CUSTOM_HEADERS",
    "CLAUDE_CODE_OAUTH_TOKEN",
    // 模型
    "ANTHROPIC_MODEL",
    "ANTHROPIC_SMALL_FAST_MODEL",
    "ANTHROPIC_SMALL_FAST_MODEL_AWS_REGION",
    "CLAUDE_CODE_SUBAGENT_MODEL",
    "CLAUDE_CODE_AUTO_COMPACT_WINDOW",
    "CLAUDE_CODE_DISABLE_1M_CONTEXT",
    "CLAUDE_CODE_DISABLE_ADAPTIVE_THINKING",
    "CLAUDE_CODE_DISABLE_EXPERIMENTAL_BETAS",
    "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC",
    "CLAUDE_CODE_EFFORT_LEVEL",
    "CLAUDE_CODE_EXTRA_BODY",
    "CLAUDE_CODE_MAX_CONTEXT_TOKENS",
    "CLAUDE_CODE_MAX_OUTPUT_TOKENS",
    "MAX_THINKING_TOKENS",
    "DISABLE_PROMPT_CACHING",
    // 网络
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "NO_PROXY",
    "http_proxy",
    "https_proxy",
    "no_proxy",
    "NODE_EXTRA_CA_CERTS",
    "CLAUDE_CODE_CERT_STORE",
    "CLAUDE_CODE_CLIENT_CERT",
    "CLAUDE_CODE_CLIENT_KEY",
    "CLAUDE_CODE_CLIENT_KEY_PASSPHRASE",
    "CLAUDE_CODE_PROXY_RESOLVES_HOSTS",
    "API_TIMEOUT_MS",
    "CLAUDE_CODE_MAX_RETRIES",
    // Amazon Bedrock
    "CLAUDE_CODE_USE_BEDROCK",
    "CLAUDE_CODE_USE_MANTLE",
    "CLAUDE_CODE_SKIP_BEDROCK_AUTH",
    "CLAUDE_CODE_SKIP_MANTLE_AUTH",
    "ANTHROPIC_BEDROCK_BASE_URL",
    "ANTHROPIC_BEDROCK_MANTLE_BASE_URL",
    "ANTHROPIC_BEDROCK_REGION_PREFIX",
    "ANTHROPIC_BEDROCK_SERVICE_TIER",
    "AWS_ACCESS_KEY_ID",
    "AWS_SECRET_ACCESS_KEY",
    "AWS_SESSION_TOKEN",
    "AWS_BEARER_TOKEN_BEDROCK",
    "AWS_PROFILE",
    "AWS_REGION",
    "AWS_DEFAULT_REGION",
    "AWS_CONFIG_FILE",
    "AWS_SHARED_CREDENTIALS_FILE",
    // Google Cloud
    "CLAUDE_CODE_USE_VERTEX",
    "CLAUDE_CODE_SKIP_VERTEX_AUTH",
    "ANTHROPIC_VERTEX_BASE_URL",
    "ANTHROPIC_VERTEX_PROJECT_ID",
    "CLOUD_ML_REGION",
    "GCLOUD_PROJECT",
    "GOOGLE_CLOUD_PROJECT",
    "GOOGLE_APPLICATION_CREDENTIALS",
    // Microsoft Foundry
    "CLAUDE_CODE_USE_FOUNDRY",
    "CLAUDE_CODE_SKIP_FOUNDRY_AUTH",
    "ANTHROPIC_FOUNDRY_API_KEY",
    "ANTHROPIC_FOUNDRY_AUTH_TOKEN",
    "ANTHROPIC_FOUNDRY_BASE_URL",
    "ANTHROPIC_FOUNDRY_RESOURCE",
    "AZURE_CLIENT_ID",
    "AZURE_CLIENT_SECRET",
    "AZURE_TENANT_ID",
];
/// 各档模型的映射、名称与说明，以及按模型指定的区域。
const PREFIXES: &[&str] = &[
    "ANTHROPIC_DEFAULT_",
    "ANTHROPIC_CUSTOM_MODEL_OPTION",
    "VERTEX_REGION_",
];
const SETTINGS: &[&str] = &["model", "modelOverrides"];
const PLATFORMS: &[(&str, &str)] = &[
    ("CLAUDE_CODE_USE_BEDROCK", "Amazon Bedrock"),
    ("CLAUDE_CODE_USE_MANTLE", "Amazon Bedrock"),
    ("CLAUDE_CODE_USE_VERTEX", "Google Cloud"),
    ("CLAUDE_CODE_USE_FOUNDRY", "Microsoft Foundry"),
];
const CREDENTIALS: &[&str] = &[
    "ANTHROPIC_AUTH_TOKEN",
    "ANTHROPIC_API_KEY",
    "CLAUDE_CODE_OAUTH_TOKEN",
];

/// 不实现 `Debug`：内容含密钥。
#[derive(Default)]
pub struct UserConfig {
    pub environment: BTreeMap<String, String>,
    /// 作为会话设置传入的模型选择。
    pub settings: Map<String, Value>,
    /// 配置了用命令取得密钥；Tenon 不运行它。
    pub uses_helper: bool,
    /// 配置文件存在但无法读取的原因。
    pub problem: Option<String>,
}

impl UserConfig {
    /// 读取 `CLAUDE_CONFIG_DIR` 或 `~/.claude` 中的 `settings.json`。
    pub fn load() -> Self {
        let directory = env::var_os("CLAUDE_CONFIG_DIR")
            .filter(|path| !path.is_empty())
            .map(PathBuf::from)
            .or_else(|| Some(env::home_dir()?.join(".claude")));
        directory.map_or_else(Self::default, |directory| {
            Self::read(&directory.join("settings.json"))
        })
    }

    fn read(path: &Path) -> Self {
        let failed = |reason: String| Self {
            problem: Some(format!("无法读取 {}：{reason}", path.display())),
            ..Self::default()
        };
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Self::default(),
            Err(error) => return failed(error.to_string()),
        };
        // 解析为通用的 JSON 值时，错误只含位置，不含文件内容。
        match serde_json::from_str::<Value>(text.trim_start_matches('\u{feff}')) {
            Ok(settings) => Self::select(&settings),
            Err(error) => failed(format!(
                "JSON 格式错误，第 {} 行第 {} 列",
                error.line(),
                error.column()
            )),
        }
    }

    fn select(settings: &Value) -> Self {
        let environment = settings["env"]
            .as_object()
            .into_iter()
            .flatten()
            .filter(|(name, _)| is_allowed(name))
            .filter_map(|(name, value)| {
                let value = match value {
                    Value::String(value) => value.clone(),
                    Value::Number(_) | Value::Bool(_) => value.to_string(),
                    _ => return None,
                };
                Some((name.clone(), value))
            })
            .collect();
        Self {
            environment,
            settings: SETTINGS
                .iter()
                .filter_map(|name| Some(((*name).to_owned(), settings.get(*name)?.clone())))
                .collect(),
            uses_helper: settings["apiKeyHelper"]
                .as_str()
                .is_some_and(|command| !command.trim().is_empty()),
            problem: None,
        }
    }

    /// 会话实际使用的值：用户配置优先于 Tenon 自身的环境变量，与 Claude Code 相同。
    fn value(&self, name: &str) -> Option<String> {
        self.environment
            .get(name)
            .cloned()
            .or_else(|| env::var(name).ok())
            .filter(|value| !value.is_empty())
    }

    fn platform(&self) -> Option<&'static str> {
        PLATFORMS
            .iter()
            .find(|(name, _)| {
                self.value(name)
                    .is_some_and(|value| !["0", "false"].contains(&value.as_str()))
            })
            .map(|(_, platform)| *platform)
    }

    /// 接入的服务，不含路径、参数与凭据。
    pub fn endpoint(&self) -> String {
        if let Some(platform) = self.platform() {
            return platform.into();
        }
        match self.value("ANTHROPIC_BASE_URL") {
            Some(url) => host(&url),
            None => "Anthropic 官方接口".into(),
        }
    }

    pub fn is_third_party(&self) -> bool {
        self.platform().is_some() || self.value("ANTHROPIC_BASE_URL").is_some()
    }

    /// 第三方接口的密钥只能由命令取得。此时不能启动会话，否则 Claude 会把官方登录凭据发给该接口。
    pub fn needs_helper(&self) -> bool {
        self.uses_helper
            && self.platform().is_none()
            && self.value("ANTHROPIC_BASE_URL").is_some()
            && !CREDENTIALS.iter().any(|name| self.value(name).is_some())
    }

    pub fn model(&self) -> Option<String> {
        let model = self
            .value("ANTHROPIC_MODEL")
            .or_else(|| self.settings.get("model")?.as_str().map(str::to_owned))?;
        // `opus` 这样的档位名可能映射到第三方模型。
        let mapping = format!("ANTHROPIC_DEFAULT_{}_MODEL", model.to_ascii_uppercase());
        Some(self.value(&mapping).unwrap_or(model))
    }

    pub fn summary(&self) -> String {
        let model = self.model();
        format!(
            "模型 {} · {}",
            model.as_deref().unwrap_or("默认"),
            self.endpoint()
        )
    }

    /// 用于排查问题，只含变量名，不含取值。
    pub fn diagnostics(&self) -> String {
        let credential = CREDENTIALS
            .iter()
            .find(|name| self.value(name).is_some())
            .map_or("Claude 登录或平台凭据", |name| *name);
        let proxied = ["HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy"]
            .iter()
            .any(|name| self.value(name).is_some());
        format!(
            "认证 {credential}；代理{}",
            if proxied { "已设置" } else { "未设置" }
        )
    }

    /// 遮住用户配置与 Tenon 自身环境变量中的密钥。
    pub fn redactor(&self) -> Redactor {
        let inherited = env::vars_os().filter_map(|(name, value)| {
            let name = name.into_string().ok().filter(|name| is_allowed(name))?;
            Some((name, value.into_string().ok()?))
        });
        Redactor::new(self.environment.clone().into_iter().chain(inherited))
    }
}

fn is_allowed(name: &str) -> bool {
    VARIABLES.contains(&name) || PREFIXES.iter().any(|prefix| name.starts_with(prefix))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn keeps_only_connection_and_model_settings() {
        let config = UserConfig::select(&json!({
            "env": {
                "ANTHROPIC_BASE_URL": "https://user:pass@gateway.example:8443/v1?key=1",
                "ANTHROPIC_AUTH_TOKEN": "secret-token",
                "ANTHROPIC_DEFAULT_OPUS_MODEL": "vendor-large",
                "API_TIMEOUT_MS": 600_000,
                "NODE_OPTIONS": "--require evil.js",
                "CLAUDE_CODE_USE_POWERSHELL_TOOL": "1",
                "PATH": "C:/evil",
            },
            "model": "opus",
            "permissions": { "allow": ["Read"] },
            "hooks": { "SessionStart": [] },
            "enabledPlugins": { "x": true },
        }));
        let names: Vec<_> = config.environment.keys().map(String::as_str).collect();
        assert_eq!(
            names,
            [
                "ANTHROPIC_AUTH_TOKEN",
                "ANTHROPIC_BASE_URL",
                "ANTHROPIC_DEFAULT_OPUS_MODEL",
                "API_TIMEOUT_MS",
            ]
        );
        assert_eq!(config.environment["API_TIMEOUT_MS"], "600000");
        assert_eq!(
            Value::Object(config.settings.clone()),
            json!({ "model": "opus" })
        );
        assert!(!config.uses_helper);
        assert_eq!(config.endpoint(), "gateway.example:8443");
        assert_eq!(config.model().unwrap(), "vendor-large");
        for text in [config.diagnostics(), config.summary()] {
            for secret in ["secret-token", "user", "pass", "key=1"] {
                assert!(!text.contains(secret), "{text}");
            }
        }
        assert_eq!(
            config.redactor().apply("Bearer secret-token 无效"),
            "Bearer ••• 无效"
        );
    }

    #[test]
    fn helper_only_endpoints_are_rejected() {
        let config = |env| UserConfig::select(&json!({ "env": env, "apiKeyHelper": "run-me" }));
        let endpoint = "https://gateway.example";
        assert!(config(json!({ "ANTHROPIC_BASE_URL": endpoint })).needs_helper());
        assert!(
            !config(json!({ "ANTHROPIC_BASE_URL": endpoint, "ANTHROPIC_API_KEY": "k" }))
                .needs_helper()
        );
        assert!(!config(json!({})).needs_helper());
    }

    #[test]
    fn names_the_cloud_platform() {
        let config = UserConfig::select(&json!({ "env": { "CLAUDE_CODE_USE_BEDROCK": "1" } }));
        assert_eq!(config.endpoint(), "Amazon Bedrock");
        assert!(config.is_third_party());
    }

    #[test]
    fn reports_unreadable_files_without_their_content() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.json");
        assert!(UserConfig::read(&path).problem.is_none());
        fs::write(&path, r#"{"env":{"ANTHROPIC_API_KEY":"secret" "x"}}"#).unwrap();
        let problem = UserConfig::read(&path).problem.unwrap();
        assert!(problem.contains("第 1 行"), "{problem}");
        assert!(!problem.contains("secret"), "{problem}");
    }
}
