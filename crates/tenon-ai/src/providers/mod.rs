use std::{collections::BTreeMap, path::PathBuf, sync::Arc};

use crate::provider::AgentProvider;

pub mod codex;
pub mod mock;

/// 界面可选的提供方。Mock 只在 debug 构建且设置 `TENON_MOCK_AGENT=1` 时出现。
pub fn all(executables: &BTreeMap<String, PathBuf>) -> Vec<Arc<dyn AgentProvider>> {
    let mut providers: Vec<Arc<dyn AgentProvider>> = vec![Arc::new(codex::CodexProvider::new(
        executables.get("codex").cloned(),
    ))];
    if cfg!(debug_assertions) && std::env::var("TENON_MOCK_AGENT").is_ok_and(|value| value == "1") {
        providers.push(Arc::new(mock::MockProvider));
    }
    providers
}
