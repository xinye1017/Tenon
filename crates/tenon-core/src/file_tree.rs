use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

use crate::workspace::{Entry, EntryKind};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub entry: Entry,
    pub depth: usize,
    pub expanded: bool,
}

/// 文件树的可见状态。只缓存展开过的目录；磁盘访问由调用方在后台完成。
#[derive(Debug)]
pub struct FileTree {
    root: PathBuf,
    listings: HashMap<PathBuf, Vec<Entry>>,
    expanded: HashSet<PathBuf>,
    rows: Vec<Row>,
}

impl FileTree {
    pub fn new(root: PathBuf) -> Self {
        Self {
            expanded: HashSet::from([root.clone()]),
            root,
            listings: HashMap::new(),
            rows: Vec::new(),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    pub fn index_of(&self, path: &Path) -> Option<usize> {
        self.rows.iter().position(|row| row.entry.path == path)
    }

    /// 展开目录。返回 `true` 表示需要调用方读取该目录并传给 [`Self::set_listing`]。
    pub fn expand(&mut self, directory: &Path) -> bool {
        self.expanded.insert(directory.to_owned());
        self.rebuild();
        !self.listings.contains_key(directory)
    }

    /// 折叠目录，并释放其下所有目录的缓存。
    pub fn collapse(&mut self, directory: &Path) {
        self.expanded.remove(directory);
        self.listings
            .retain(|path, _| path == &self.root || !path.starts_with(directory));
        self.rebuild();
    }

    pub fn set_listing(&mut self, directory: &Path, entries: Vec<Entry>) {
        if !self.expanded.contains(directory) {
            return;
        }
        let removed: Vec<PathBuf> = self
            .listings
            .insert(directory.to_owned(), entries)
            .into_iter()
            .flatten()
            .filter(|old| old.kind == EntryKind::Directory && !self.has_directory(&old.path))
            .map(|old| old.path)
            .collect();
        for path in removed {
            self.forget(&path);
        }
        self.rebuild();
    }

    /// 目录已不存在时丢弃它及其子目录的状态。
    pub fn remove_directory(&mut self, directory: &Path) {
        if directory != self.root {
            self.forget(directory);
            self.rebuild();
        }
    }

    /// 目录被重命名后保留其中的展开状态。返回需要重新读取的目录。
    pub fn rename_directory(&mut self, from: &Path, to: &Path) -> Vec<PathBuf> {
        let moved: Vec<PathBuf> = self
            .expanded
            .iter()
            .filter_map(|path| Some(to.join(path.strip_prefix(from).ok()?)))
            .collect();
        if !moved.is_empty() {
            self.forget(from);
            self.expanded.extend(moved.iter().cloned());
        }
        moved
    }

    /// 已读取过的目录，用于监听溢出后的重新扫描。
    pub fn loaded_directories(&self) -> Vec<PathBuf> {
        self.listings.keys().cloned().collect()
    }

    pub fn is_loaded(&self, directory: &Path) -> bool {
        self.listings.contains_key(directory)
    }

    fn has_directory(&self, path: &Path) -> bool {
        path.parent()
            .and_then(|parent| self.listings.get(parent))
            .is_some_and(|entries| {
                entries
                    .iter()
                    .any(|entry| entry.path == path && entry.kind == EntryKind::Directory)
            })
    }

    fn forget(&mut self, directory: &Path) {
        self.expanded.retain(|path| !path.starts_with(directory));
        self.listings.retain(|path, _| !path.starts_with(directory));
    }

    fn rebuild(&mut self) {
        let mut rows = Vec::with_capacity(self.rows.len());
        self.push_rows(&self.root, 0, &mut rows);
        self.rows = rows;
    }

    fn push_rows(&self, directory: &Path, depth: usize, rows: &mut Vec<Row>) {
        for entry in self.listings.get(directory).into_iter().flatten() {
            let expanded =
                entry.kind == EntryKind::Directory && self.expanded.contains(&entry.path);
            rows.push(Row {
                entry: entry.clone(),
                depth,
                expanded,
            });
            if expanded {
                self.push_rows(&entry.path, depth + 1, rows);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(path: &str, kind: EntryKind) -> Entry {
        let path = PathBuf::from(path);
        Entry {
            name: path.file_name().unwrap().to_string_lossy().into_owned(),
            path,
            kind,
        }
    }

    fn visible(tree: &FileTree) -> Vec<String> {
        tree.rows()
            .iter()
            .map(|row| format!("{}{}", "-".repeat(row.depth), row.entry.name))
            .collect()
    }

    fn sample() -> FileTree {
        let mut tree = FileTree::new("v".into());
        tree.set_listing(
            Path::new("v"),
            vec![
                entry("v/a", EntryKind::Directory),
                entry("v/n.md", EntryKind::Markdown),
            ],
        );
        assert!(tree.expand(Path::new("v/a")));
        tree.set_listing(Path::new("v/a"), vec![entry("v/a/b", EntryKind::Directory)]);
        assert!(tree.expand(Path::new("v/a/b")));
        tree.set_listing(
            Path::new("v/a/b"),
            vec![entry("v/a/b/x.md", EntryKind::Markdown)],
        );
        tree
    }

    #[test]
    fn shows_only_expanded_directories() {
        let mut tree = sample();
        assert_eq!(visible(&tree), ["a", "-b", "--x.md", "n.md"]);
        tree.collapse(Path::new("v/a"));
        assert_eq!(visible(&tree), ["a", "n.md"]);
        assert_eq!(tree.loaded_directories(), [PathBuf::from("v")]);
    }

    #[test]
    fn external_removal_drops_nested_state() {
        let mut tree = sample();
        tree.set_listing(Path::new("v"), vec![entry("v/n.md", EntryKind::Markdown)]);
        assert_eq!(visible(&tree), ["n.md"]);
        assert!(!tree.is_loaded(Path::new("v/a/b")));
    }

    #[test]
    fn external_rename_keeps_expansion() {
        let mut tree = sample();
        let mut reload = tree.rename_directory(Path::new("v/a"), Path::new("v/c"));
        reload.sort();
        assert_eq!(reload, [PathBuf::from("v/c"), PathBuf::from("v/c/b")]);
        tree.set_listing(Path::new("v"), vec![entry("v/c", EntryKind::Directory)]);
        tree.set_listing(Path::new("v/c"), vec![entry("v/c/b", EntryKind::Directory)]);
        assert_eq!(visible(&tree), ["c", "-b"]);
    }
}
