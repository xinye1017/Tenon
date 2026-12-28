use std::{
    env,
    path::{Path, PathBuf},
};

/// 随程序分发的全部 Skill。
pub const SKILLS: &[&str] = &["tenon-markdown", "tenon-organize", "tenon-project"];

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

/// 安装到单个 Agent 的用户目录。已有目录不覆盖，确保不会改写用户自定义 Skill。
pub fn register_markdown(parent: &Path) -> Result<PathBuf, String> {
    fn copy(src: &Path, dest: &Path) -> std::io::Result<()> {
        for item in std::fs::read_dir(src)? {
            let item = item?;
            let kind = item.file_type()?;
            let out = dest.join(item.file_name());
            if kind.is_dir() {
                std::fs::create_dir(&out)?;
                copy(&item.path(), &out)?;
            } else if kind.is_file() {
                std::fs::copy(item.path(), out)?;
            } else {
                return Err(std::io::Error::other("不复制链接或特殊文件"));
            }
        }
        Ok(())
    }
    let source = skill_directory().ok_or("找不到随程序分发的 tenon-markdown")?;
    let path = parent.join("tenon-markdown");
    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    crate::inbox::check(parent).map_err(|e| e.to_string())?;
    if path.try_exists().map_err(|e| e.to_string())? {
        return Err("Skill 已存在，未覆盖".into());
    }
    let tmp = tempfile::tempdir_in(parent).map_err(|e| e.to_string())?;
    copy(&source, tmp.path()).map_err(|e| e.to_string())?;
    std::fs::rename(tmp.path(), &path).map_err(|e| e.to_string())?;
    Ok(path)
}
