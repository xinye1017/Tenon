use std::{
    cmp::Ordering,
    fs::{self, Metadata},
    io,
    path::{Component, Path, PathBuf},
};

use crate::{Error, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    Directory,
    Markdown,
    File,
    /// 符号链接或 junction：只显示，不跟随，避免循环与越界。
    Link,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub path: PathBuf,
    pub name: String,
    pub kind: EntryKind,
}

/// 用户选择的普通文件夹。所有操作都是只读的。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Workspace {
    root: PathBuf,
    excluded: Vec<String>,
}

impl Workspace {
    pub fn open(root: &Path, excluded: Vec<String>) -> Result<Self> {
        let root = std::path::absolute(root).map_err(|source| Error::Read {
            path: root.to_owned(),
            source,
        })?;
        if !root.is_dir() {
            return Err(Error::NotADirectory(root));
        }
        Ok(Self { root, excluded })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn name(&self) -> String {
        self.root.file_name().map_or_else(
            || self.root.display().to_string(),
            |name| name.to_string_lossy().into_owned(),
        )
    }

    /// 只比较路径文本，不访问磁盘。
    pub fn contains(&self, path: &Path) -> bool {
        path.starts_with(&self.root)
            && !path
                .components()
                .any(|component| component == Component::ParentDir)
    }

    /// 路径及其在工作区内的每一级父目录都不是链接时才返回成功。
    pub fn ensure_inside(&self, path: &Path) -> Result<()> {
        let inside = self.contains(path)
            && path
                .ancestors()
                .take_while(|ancestor| *ancestor != self.root)
                .all(|ancestor| {
                    fs::symlink_metadata(ancestor)
                        .map_or(true, |metadata| !metadata.file_type().is_symlink())
                });
        if inside {
            Ok(())
        } else {
            Err(Error::OutsideWorkspace(path.to_owned()))
        }
    }

    /// 列出一层目录：文件夹在前，按名称排序，跳过隐藏、系统和已排除的条目。
    pub fn list(&self, directory: &Path) -> Result<Vec<Entry>> {
        self.ensure_inside(directory)?;
        let read_error = |source| Error::Read {
            path: directory.to_owned(),
            source,
        };
        let mut entries = Vec::new();
        for entry in fs::read_dir(directory).map_err(read_error)? {
            let entry = entry.map_err(read_error)?;
            // 枚举期间可能被删除，跳过即可。
            let Ok(metadata) = entry.metadata() else {
                continue;
            };
            let name = entry.file_name().to_string_lossy().into_owned();
            if self.is_hidden(&name, &metadata) {
                continue;
            }
            let path = entry.path();
            entries.push(Entry {
                kind: entry_kind(&path, &metadata),
                path,
                name,
            });
        }
        entries.sort_by(compare_entries);
        Ok(entries)
    }

    /// 从 `directory` 逐级列出时能否到达 `relative`：每一级都存在、未隐藏，且大小写与磁盘一致。
    pub(crate) fn lists(&self, directory: &Path, relative: &Path) -> io::Result<bool> {
        let expected = directory.canonicalize()?.join(relative);
        if directory.join(relative).canonicalize()? != expected {
            return Ok(false);
        }
        let mut path = directory.to_owned();
        for component in relative.components() {
            path.push(component);
            let metadata = fs::symlink_metadata(&path)?;
            if self.is_hidden(&component.as_os_str().to_string_lossy(), &metadata) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// 能否新建这个名称的文件夹：Windows 接受它，并且文件树会显示它。
    pub(crate) fn accepts_folder(&self, name: &str) -> bool {
        crate::capture::file_name(name) == name
            && !name.starts_with('.')
            && !self
                .excluded
                .iter()
                .any(|excluded| excluded.eq_ignore_ascii_case(name))
    }

    pub(crate) fn is_hidden(&self, name: &str, metadata: &Metadata) -> bool {
        name.starts_with('.')
            || has_hidden_attribute(metadata)
            || self
                .excluded
                .iter()
                .any(|excluded| excluded.eq_ignore_ascii_case(name))
    }
}

pub fn is_markdown(path: &Path) -> bool {
    path.extension().is_some_and(|extension| {
        extension.eq_ignore_ascii_case("md") || extension.eq_ignore_ascii_case("markdown")
    })
}

/// 可以按纯文本显示的文件。
pub fn is_text(path: &Path) -> bool {
    const EXTENSIONS: &[&str] = &[
        "txt", "text", "log", "json", "jsonl", "toml", "yaml", "yml", "xml", "csv", "tsv", "ini",
        "conf", "html", "htm", "css", "js", "jsx", "ts", "tsx", "rs", "py", "java", "kt", "go",
        "c", "h", "cpp", "hpp", "cs", "rb", "php", "swift", "lua", "sql", "sh", "ps1", "bat",
        "tex", "bib",
    ];
    path.extension().is_some_and(|extension| {
        EXTENSIONS
            .iter()
            .any(|known| extension.eq_ignore_ascii_case(known))
    })
}

fn entry_kind(path: &Path, metadata: &Metadata) -> EntryKind {
    if metadata.file_type().is_symlink() {
        EntryKind::Link
    } else if metadata.is_dir() {
        EntryKind::Directory
    } else if is_markdown(path) {
        EntryKind::Markdown
    } else {
        EntryKind::File
    }
}

fn compare_entries(left: &Entry, right: &Entry) -> Ordering {
    let is_file = |entry: &Entry| entry.kind != EntryKind::Directory;
    is_file(left)
        .cmp(&is_file(right))
        .then_with(|| compare_names(&left.name, &right.name))
}

/// 不区分大小写，连续数字按数值比较（`2.md` 在 `10.md` 之前）。
fn compare_names(left: &str, right: &str) -> Ordering {
    let (mut a, mut b) = (left, right);
    loop {
        let (Some(x), Some(y)) = (a.chars().next(), b.chars().next()) else {
            return a.len().cmp(&b.len()).then_with(|| left.cmp(right));
        };
        let ordering = if x.is_ascii_digit() && y.is_ascii_digit() {
            let (m, n) = (take_digits(&mut a), take_digits(&mut b));
            m.len().cmp(&n.len()).then_with(|| m.cmp(n))
        } else {
            a = &a[x.len_utf8()..];
            b = &b[y.len_utf8()..];
            x.to_lowercase().cmp(y.to_lowercase())
        };
        if ordering.is_ne() {
            return ordering;
        }
    }
}

fn take_digits<'a>(text: &mut &'a str) -> &'a str {
    let end = text
        .find(|character: char| !character.is_ascii_digit())
        .unwrap_or(text.len());
    let (digits, rest) = text.split_at(end);
    *text = rest;
    digits.trim_start_matches('0')
}

#[cfg(windows)]
fn has_hidden_attribute(metadata: &Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
    const FILE_ATTRIBUTE_SYSTEM: u32 = 0x4;
    metadata.file_attributes() & (FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM) != 0
}

#[cfg(not(windows))]
fn has_hidden_attribute(_: &Metadata) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(entries: &[Entry]) -> Vec<&str> {
        entries.iter().map(|entry| entry.name.as_str()).collect()
    }

    #[test]
    fn lists_directories_first_in_natural_order_and_skips_hidden() {
        let directory = tempfile::tempdir().unwrap();
        for name in ["10.md", "2.md", "图 片.png", "B.MD", "a.md"] {
            fs::write(directory.path().join(name), "").unwrap();
        }
        for name in ["zoo", ".obsidian", "node_modules"] {
            fs::create_dir(directory.path().join(name)).unwrap();
        }
        let workspace = Workspace::open(directory.path(), vec!["Node_Modules".into()]).unwrap();
        let entries = workspace.list(workspace.root()).unwrap();
        assert_eq!(
            names(&entries),
            ["zoo", "2.md", "10.md", "a.md", "B.MD", "图 片.png"]
        );
        assert_eq!(entries[4].kind, EntryKind::Markdown);
        assert_eq!(entries[5].kind, EntryKind::File);
    }

    #[test]
    fn rejects_paths_outside_the_workspace() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("vault");
        fs::create_dir(&root).unwrap();
        let workspace = Workspace::open(&root, Vec::new()).unwrap();
        assert!(workspace.ensure_inside(&root.join("note.md")).is_ok());
        for path in [
            directory.path().join("secret.md"),
            root.join("..").join("secret.md"),
            directory.path().join("vault-other/note.md"),
        ] {
            assert!(workspace.ensure_inside(&path).is_err(), "{path:?}");
        }
        assert!(Workspace::open(&root.join("missing"), Vec::new()).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn does_not_follow_junctions() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("vault");
        fs::create_dir(&root).unwrap();
        let junction = root.join("loop");
        let status = std::process::Command::new("cmd")
            .args(["/d", "/c", "mklink", "/J"])
            .args([&junction, &root])
            .stdout(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(status.success());
        let workspace = Workspace::open(&root, Vec::new()).unwrap();
        assert_eq!(workspace.list(&root).unwrap()[0].kind, EntryKind::Link);
        assert!(workspace.list(&junction).is_err());
        assert!(workspace.ensure_inside(&junction.join("note.md")).is_err());
    }
}
