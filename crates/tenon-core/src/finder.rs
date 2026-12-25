//! 按文件名与路径快速查找工作区中的文件。

use std::path::{Path, PathBuf};

use crate::workspace::{EntryKind, Workspace, is_markdown};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct File {
    pub path: PathBuf,
    /// 相对工作区的路径，以 `/` 分隔。
    pub relative: String,
    lower: String,
    /// 文件名在 `lower` 中的起点。
    name: usize,
}

impl File {
    fn new(path: PathBuf, root: &Path) -> Self {
        let relative = path.strip_prefix(root).unwrap_or(&path);
        let relative = relative.to_string_lossy().replace('\\', "/");
        let lower = relative.to_lowercase();
        let name = lower.rfind('/').map_or(0, |index| index + 1);
        Self {
            path,
            relative,
            lower,
            name,
        }
    }

    /// 越小越靠前；不匹配时为 `None`。
    fn rank(&self, words: &[String]) -> Option<usize> {
        let name = &self.lower[self.name..];
        words.iter().try_fold(0, |total, word| {
            let rank = if name.starts_with(word.as_str()) {
                0
            } else if name.contains(word.as_str()) {
                1
            } else if self.lower.contains(word.as_str()) {
                2
            } else if is_subsequence(word, name) {
                3
            } else {
                return None;
            };
            Some(total + rank)
        })
    }
}

fn is_subsequence(word: &str, text: &str) -> bool {
    let mut text = text.chars();
    word.chars().all(|wanted| text.any(|found| found == wanted))
}

/// 列出工作区中的全部文件，不跟随链接；无法读取的文件夹跳过。
pub fn scan(workspace: &Workspace) -> Vec<File> {
    let mut files = Vec::new();
    let mut directories = vec![workspace.root().to_owned()];
    while let Some(directory) = directories.pop() {
        for entry in workspace.list(&directory).unwrap_or_default() {
            match entry.kind {
                EntryKind::Directory => directories.push(entry.path),
                EntryKind::Markdown | EntryKind::File => {
                    files.push(File::new(entry.path, workspace.root()));
                }
                EntryKind::Link => {}
            }
        }
    }
    files.sort_by(|a, b| a.lower.cmp(&b.lower));
    files
}

/// 返回匹配的文件在 `files` 中的位置。每个词都要出现，匹配程度相同时最近读过的在前，
/// 其次是笔记，再次是较短的路径。
pub fn search(files: &[File], query: &str, recent: &[PathBuf], limit: usize) -> Vec<usize> {
    let query = query.to_lowercase().replace('\\', "/");
    let words: Vec<_> = query.split_whitespace().map(str::to_owned).collect();
    let mut found: Vec<_> = files
        .iter()
        .enumerate()
        .filter_map(|(index, file)| {
            let rank = file.rank(&words)?;
            let recent = recent.iter().position(|path| *path == file.path);
            let key = (
                rank,
                recent.unwrap_or(usize::MAX),
                !is_markdown(&file.path),
                file.lower.len(),
            );
            Some((key, index))
        })
        .collect();
    if found.len() > limit {
        found.select_nth_unstable(limit);
        found.truncate(limit);
    }
    found.sort_unstable();
    found.into_iter().map(|(_, index)| index).collect()
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    fn found(paths: &[&str], query: &str, recent: &[&str]) -> Vec<String> {
        let root = Path::new("root");
        let files: Vec<_> = paths
            .iter()
            .map(|path| File::new(root.join(path), root))
            .collect();
        let recent: Vec<_> = recent.iter().map(|path| root.join(path)).collect();
        search(&files, query, &recent, 10)
            .into_iter()
            .map(|index| files[index].relative.clone())
            .collect()
    }

    #[test]
    fn names_rank_before_paths_and_recent_files_before_others() {
        let paths = [
            "图/最短路.md",
            "最短路/笔记.md",
            "a.txt",
            "Dijkstra 算法.md",
            "旧/最短路 2.md",
        ];
        assert_eq!(
            found(&paths, "最短路", &[]),
            ["图/最短路.md", "旧/最短路 2.md", "最短路/笔记.md"]
        );
        assert_eq!(
            found(&paths, "最短路", &["旧/最短路 2.md"])[0],
            "旧/最短路 2.md"
        );
        assert_eq!(found(&paths, "DIJK 算法", &[]), ["Dijkstra 算法.md"]);
        assert_eq!(found(&paths, "dks", &[]), ["Dijkstra 算法.md"]);
        assert_eq!(found(&paths, "图 路", &[]), ["图/最短路.md"]);
        assert_eq!(found(&paths, "没有", &[]), Vec::<String>::new());
        assert_eq!(found(&paths, "", &["a.txt"])[0], "a.txt");
    }

    #[test]
    fn scanning_skips_hidden_and_excluded_folders() {
        let directory = tempfile::tempdir().unwrap();
        for path in ["a.md", "子/b.md", ".git/c.md", "node_modules/d.md"] {
            let path = directory.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "").unwrap();
        }
        let workspace = Workspace::open(directory.path(), vec!["node_modules".into()]).unwrap();
        let files: Vec<_> = scan(&workspace)
            .into_iter()
            .map(|file| file.relative)
            .collect();
        assert_eq!(files, ["a.md", "子/b.md"]);
    }

    /// 发布构建中运行：`cargo test --release -p tenon-core finder -- --ignored --nocapture`。
    #[test]
    #[ignore = "性能测量"]
    fn searching_ten_thousand_files() {
        let root = Path::new("root");
        let files: Vec<_> = (0..10_000)
            .map(|index| {
                let path = format!("领域 {}/主题 {}/算法笔记 {index}.md", index % 40, index % 7);
                File::new(root.join(path), root)
            })
            .collect();
        for query in ["", "算", "笔记 99", "9m", "没有这个文件"] {
            let start = std::time::Instant::now();
            let found = search(&files, query, &[], 50).len();
            println!("{query:?}：{found} 项，{:?}", start.elapsed());
        }
    }
}
