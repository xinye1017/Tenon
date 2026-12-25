//! 从外部程序返回的文字中去掉密钥，再显示或保存。

use std::cmp::Reverse;

const MASK: &str = "•••";
/// 更短的值容易误伤普通文字。
const MIN_SECRET: usize = 6;

/// 不实现 `Debug`：内容含密钥。
#[derive(Default)]
pub struct Redactor(Vec<String>);

impl Redactor {
    /// 从环境变量的名称判断取值是否敏感。
    pub fn new(variables: impl IntoIterator<Item = (String, String)>) -> Self {
        let mut secrets = Vec::new();
        for (name, value) in variables {
            let name = name.to_ascii_uppercase();
            if name.ends_with("_HEADERS") {
                // 每行一个 `名称: 值`。
                for line in value.lines() {
                    let value = line.split_once(':').map_or(line, |(_, value)| value);
                    secrets.push(value.trim().to_owned());
                }
            } else if name.ends_with("_PROXY") || name.ends_with("_URL") {
                secrets.extend(userinfo(&value).map(str::to_owned));
                secrets.extend(value.split_once('?').map(|(_, query)| query.to_owned()));
            } else if is_secret(&name) {
                secrets.push(value);
            }
        }
        Self::from_values(secrets)
    }

    pub fn from_values(values: impl IntoIterator<Item = String>) -> Self {
        let mut secrets = Vec::new();
        for value in values {
            // 认证头常写作 `Bearer 密钥`，回显时可能只有密钥。
            secrets.extend(value.rsplit_once(' ').map(|(_, bare)| bare.to_owned()));
            secrets.push(value);
        }
        secrets.retain(|value| value.len() >= MIN_SECRET);
        // 先替换较长的，避免只遮住其中一段。
        secrets.sort_by_key(|value| Reverse(value.len()));
        secrets.dedup();
        Self(secrets)
    }

    pub fn apply(&self, text: &str) -> String {
        self.0
            .iter()
            .fold(text.to_owned(), |text, secret| text.replace(secret, MASK))
    }
}

fn is_secret(name: &str) -> bool {
    !name.ends_with("_TOKENS")
        && ["KEY", "TOKEN", "SECRET", "PASSPHRASE"]
            .iter()
            .any(|part| name.contains(part))
}

fn authority(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    rest.split(['/', '?', '#']).next().unwrap_or_default()
}

fn userinfo(url: &str) -> Option<&str> {
    authority(url).rsplit_once('@').map(|(user, _)| user)
}

/// 地址中的主机与端口，不含凭据、路径与参数。
pub fn host(url: &str) -> String {
    let authority = authority(url);
    let host = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    host.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masks_secrets_from_every_kind_of_variable() {
        let redactor = Redactor::new(
            [
                ("ANTHROPIC_API_KEY", "sk-abcdef"),
                (
                    "ANTHROPIC_CUSTOM_HEADERS",
                    "X-Team: team-secret\nAuthorization: Bearer header-secret",
                ),
                ("HTTPS_PROXY", "http://me:proxy-pass@127.0.0.1:7890"),
                ("ANTHROPIC_MODEL", "vendor-model"),
                ("CLAUDE_CODE_MAX_OUTPUT_TOKENS", "128000"),
            ]
            .map(|(name, value)| (name.to_owned(), value.to_owned())),
        );
        assert_eq!(
            redactor.apply(
                "sk-abcdef team-secret header-secret me:proxy-pass@127.0.0.1 vendor-model 128000"
            ),
            "••• ••• ••• •••@127.0.0.1 vendor-model 128000"
        );
    }

    #[test]
    fn host_drops_credentials_and_paths() {
        assert_eq!(
            host("https://a:b@api.example:8443/v1?k=1"),
            "api.example:8443"
        );
        assert_eq!(host("http://127.0.0.1:9"), "127.0.0.1:9");
        assert_eq!(host("api.example/v1"), "api.example");
    }
}
