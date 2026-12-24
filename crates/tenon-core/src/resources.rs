use std::{
    env,
    path::{Path, PathBuf},
};

const SKILL: &str = "skills/tenon-markdown";

/// 随程序分发的 Skill 目录，与可执行文件位于同一目录。
pub fn skill_directory() -> Option<PathBuf> {
    let installed = env::current_exe()
        .ok()
        .and_then(|executable| Some(executable.parent()?.join(SKILL)));
    // 开发构建从源码目录读取；发布版本不依赖源码。
    let source = cfg!(debug_assertions).then(|| {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(SKILL)
    });
    installed
        .into_iter()
        .chain(source)
        .find(|directory| directory.join("SKILL.md").is_file())
        .map(|directory| directory.components().collect())
}
