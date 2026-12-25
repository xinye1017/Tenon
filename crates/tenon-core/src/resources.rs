use std::{
    env,
    path::{Path, PathBuf},
};

/// 随程序分发的全部 Skill。
pub const SKILLS: &[&str] = &["tenon-markdown", "tenon-organize"];

/// Agent 会话使用的 Markdown Skill。
pub fn skill_directory() -> Option<PathBuf> {
    skill(SKILLS[0])
}

/// 指定 Skill 的目录，与可执行文件位于同一目录。
pub fn skill(name: &str) -> Option<PathBuf> {
    let name = SKILLS.iter().find(|known| **known == name)?;
    let relative = Path::new("skills").join(name);
    let installed = env::current_exe()
        .ok()
        .and_then(|executable| Some(executable.parent()?.join(&relative)));
    // 开发构建从源码目录读取；发布版本不依赖源码。
    let source = cfg!(debug_assertions).then(|| {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(&relative)
    });
    installed
        .into_iter()
        .chain(source)
        .find(|directory| directory.join("SKILL.md").is_file())
        .map(|directory| directory.components().collect())
}
