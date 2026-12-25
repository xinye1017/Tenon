//! 用户选定的收件箱。边界见 `docs/adr/0006-inbox-writes.md`。

use std::{fs, path::Path};

use crate::{Error, Result};

/// 收件箱及其每一级父目录都必须是普通文件夹，不能是符号链接或目录联接。只读取，不写入。
pub fn check(directory: &Path) -> Result<()> {
    if !directory.is_absolute() {
        return Err(Error::NotADirectory(directory.to_owned()));
    }
    for ancestor in directory.ancestors() {
        let metadata = fs::symlink_metadata(ancestor).map_err(|source| Error::Read {
            path: ancestor.to_owned(),
            source,
        })?;
        if metadata.file_type().is_symlink() {
            return Err(Error::LinkedInbox(ancestor.to_owned()));
        }
        if !metadata.is_dir() {
            return Err(Error::NotADirectory(ancestor.to_owned()));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_only_plain_directories() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        let inbox = root.join("收件箱");
        assert!(matches!(check(&inbox), Err(Error::Read { .. })));
        fs::create_dir(&inbox).unwrap();
        check(&inbox).unwrap();
        fs::write(root.join("file"), "").unwrap();
        assert!(matches!(
            check(&root.join("file")),
            Err(Error::NotADirectory(_))
        ));
        assert!(check(Path::new("收件箱")).is_err());
        assert_eq!(fs::read_dir(&inbox).unwrap().count(), 0);
    }

    #[cfg(windows)]
    #[test]
    fn rejects_a_junction_at_any_level() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().canonicalize().unwrap();
        fs::create_dir_all(root.join("real").join("inbox")).unwrap();
        let link = root.join("link");
        let status = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J", "link", "real"])
            .current_dir(directory.path())
            .output()
            .unwrap();
        assert!(status.status.success());
        assert!(matches!(check(&link), Err(Error::LinkedInbox(_))));
        assert!(matches!(
            check(&link.join("inbox")),
            Err(Error::LinkedInbox(_))
        ));
    }
}
