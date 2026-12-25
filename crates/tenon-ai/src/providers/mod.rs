use std::{collections::BTreeMap, path::PathBuf, sync::Arc};

use crate::{
    executable::{self, parse_version},
    provider::{AgentProvider, Availability, Detection},
};

pub mod claude;
pub mod codex;
pub mod mock;

/// 界面可选的提供方。Mock 只在 debug 构建且设置 `TENON_MOCK_AGENT=1` 时出现。
pub fn all(executables: &BTreeMap<String, PathBuf>) -> Vec<Arc<dyn AgentProvider>> {
    let mut providers: Vec<Arc<dyn AgentProvider>> = vec![
        Arc::new(codex::CodexProvider::new(executables.get("codex").cloned())),
        Arc::new(claude::ClaudeProvider::new(
            executables.get("claude").cloned(),
        )),
    ];
    if cfg!(debug_assertions) && std::env::var("TENON_MOCK_AGENT").is_ok_and(|value| value == "1") {
        providers.push(Arc::new(mock::MockProvider));
    }
    providers
}

struct Requirements {
    install_hint: &'static str,
    login_hint: &'static str,
    minimum_version: (u32, u32, u32),
    /// 已登录时以 0 退出的命令。
    status_arguments: &'static [&'static str],
}

fn detect(executable: Option<PathBuf>, requirements: &Requirements) -> Detection {
    let Some(executable) = executable else {
        return Detection {
            availability: Availability::NotInstalled {
                hint: requirements.install_hint.into(),
            },
            version: None,
            executable: None,
        };
    };
    let version = executable::probe(&executable, ["--version"])
        .and_then(|probe| parse_version(&probe.output));
    let availability = match version {
        None => Availability::Incompatible {
            reason: "无法读取版本，请重新安装".into(),
        },
        Some(version) if version < requirements.minimum_version => Availability::Incompatible {
            reason: format!(
                "需要 {} 或更新版本",
                version_text(requirements.minimum_version)
            ),
        },
        Some(_) => match executable::probe(&executable, requirements.status_arguments) {
            Some(status) if status.succeeded => Availability::Ready,
            Some(_) => Availability::Unauthenticated {
                hint: requirements.login_hint.into(),
            },
            None => Availability::Unknown,
        },
    };
    Detection {
        availability,
        version: version.map(version_text),
        executable: Some(executable),
    }
}

fn version_text((major, minor, patch): (u32, u32, u32)) -> String {
    format!("{major}.{minor}.{patch}")
}
