use std::{
    collections::BTreeMap,
    fs::{self, Metadata},
    io,
    ops::{Bound, Range},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::UNIX_EPOCH,
};

use markdown::mdast::Node;
use serde::{Deserialize, Serialize};

use super::{
    Scope,
    identity::{FileIdentity, file_identity},
};
use crate::{
    Result,
    anchor::Revision,
    document::read_document,
    markdown::{parse, range},
    workspace::{EntryKind, Workspace, is_markdown},
};

const MAX_TAGS: usize = 64;
const LINK: &str = "不跟随符号链接或目录联接";

/// 授权范围内笔记的派生信息，可以随时删除重建。不包含正文。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Index {
    /// 以相对工作区根目录的路径为键。
    pub notes: BTreeMap<PathBuf, Note>,
    pub skipped: Vec<Skipped>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Note {
    pub revision: Revision,
    /// 大小与修改时间；都没有改变时不重新读取。
    stamp: (u64, u128),
    pub headings: Vec<Mention>,
    pub tags: Vec<Mention>,
    #[serde(skip)]
    pub identity: Option<FileIdentity>,
}

/// 原文中的一处标题或标签，附带可以跳转的位置。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mention {
    pub text: String,
    pub range: Range<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Skipped {
    pub path: PathBuf,
    pub reason: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Progress {
    pub scanned: usize,
    /// 枚举完成前未知。
    pub total: Option<usize>,
}

impl Index {
    /// 扫描授权范围。没有改变的笔记沿用 `previous` 中的结果；取消时返回 `None`。
    pub fn scan(
        workspace: &Workspace,
        scope: &Scope,
        previous: &Self,
        cancelled: &AtomicBool,
        mut progress: impl FnMut(Progress),
    ) -> Option<Self> {
        let mut index = Self::default();
        let paths = index.enumerate(workspace, scope, cancelled)?;
        for (scanned, path) in paths.iter().enumerate() {
            if cancelled.load(Ordering::Relaxed) {
                return None;
            }
            progress(Progress {
                scanned,
                total: Some(paths.len()),
            });
            index.read(workspace, path, previous.notes.get(path));
        }
        index.sort_skipped();
        progress(Progress {
            scanned: paths.len(),
            total: Some(paths.len()),
        });
        Some(index)
    }

    /// 准备核对一个变化的路径；`entry` 表示它可能被新建、删除或重命名。
    pub fn touch(&self, path: &Path, entry: bool) -> Touched {
        let below = (Bound::Excluded(path), Bound::Unbounded);
        let next = self.notes.range::<Path, _>(below).next();
        let mut touched = Touched {
            path: path.to_owned(),
            entry,
            previous: self.notes.get(path).cloned(),
            holds_known: next.is_some_and(|(note, _)| note.starts_with(path)),
        };
        for skipped in &self.skipped {
            if skipped.path == path {
                touched.entry = true;
            } else if skipped.path.starts_with(path) {
                touched.holds_known = true;
            }
        }
        touched
    }

    /// 写入 [`Touched::read`] 的结果，返回索引是否改变。
    pub fn apply(&mut self, path: &Path, found: Found) -> bool {
        let position = self.skipped.iter().position(|item| item.path == path);
        let skipped = position.map(|position| self.skipped.remove(position).reason);
        let note = self.notes.remove(path);
        let known = match (note, skipped) {
            (Some(note), _) => Found::Note(Box::new(note)),
            (None, Some(reason)) => Found::Skipped(reason),
            (None, None) => Found::Nothing,
        };
        let changed = known != found;
        match found {
            Found::Note(note) => {
                self.notes.insert(path.to_owned(), *note);
            }
            Found::Skipped(reason) => {
                self.skip(path.to_owned(), reason);
                self.sort_skipped();
            }
            Found::Nothing => {}
        }
        changed
    }

    fn skip(&mut self, path: PathBuf, reason: String) {
        self.skipped.push(Skipped { path, reason });
    }

    fn sort_skipped(&mut self) {
        self.skipped.sort_by(|a, b| a.path.cmp(&b.path));
    }

    fn enumerate(
        &mut self,
        workspace: &Workspace,
        scope: &Scope,
        cancelled: &AtomicBool,
    ) -> Option<Vec<PathBuf>> {
        let root = workspace.root();
        let mut found = Vec::new();
        let mut pending: Vec<_> = scope
            .sources
            .iter()
            .map(|source| source.path.clone())
            .collect();
        while let Some(path) = pending.pop() {
            if cancelled.load(Ordering::Relaxed) {
                return None;
            }
            if is_markdown(&path) && root.join(&path).is_file() {
                if scope.allows(&path) {
                    found.push(path);
                }
                continue;
            }
            if !scope.enters(&path) {
                continue;
            }
            match workspace.list(&root.join(&path)) {
                Ok(entries) => {
                    for entry in entries {
                        let child = path.join(&entry.name);
                        match entry.kind {
                            EntryKind::Directory if scope.enters(&child) => pending.push(child),
                            EntryKind::Markdown if scope.allows(&child) => found.push(child),
                            EntryKind::Link if scope.allows(&child) => self.skipped.push(Skipped {
                                path: child,
                                reason: LINK.into(),
                            }),
                            _ => {}
                        }
                    }
                }
                Err(error) => self.skipped.push(Skipped {
                    path,
                    reason: error.to_string(),
                }),
            }
        }
        found.sort();
        found.dedup();
        Some(found)
    }

    fn read(&mut self, workspace: &Workspace, path: &Path, previous: Option<&Note>) {
        match read_note(workspace, path, previous) {
            Ok(note) => {
                self.notes.insert(path.to_owned(), note);
            }
            Err(error) => self.skipped.push(Skipped {
                path: path.to_owned(),
                reason: error.to_string(),
            }),
        }
    }
}

/// 等待核对的一个路径。读取时不需要索引，可以放在后台。
#[derive(Debug, Clone)]
pub struct Touched {
    pub path: PathBuf,
    entry: bool,
    previous: Option<Note>,
    /// 索引中有位于这个路径之下的条目。
    holds_known: bool,
}

/// 一个路径现在应有的索引内容。
#[derive(Debug, Clone, PartialEq)]
pub enum Found {
    Note(Box<Note>),
    Skipped(String),
    Nothing,
}

impl Touched {
    /// 核对磁盘上的现状，结果与全量扫描一致；涉及整个文件夹、必须重新枚举时返回 `None`。
    pub fn read(&self, workspace: &Workspace, scope: &Scope) -> Option<Found> {
        let full = workspace.root().join(&self.path);
        let metadata = fs::symlink_metadata(&full).ok();
        let is_plain_note =
            is_markdown(&self.path) && metadata.as_ref().is_some_and(Metadata::is_file);
        let found = match &metadata {
            Some(metadata) if metadata.is_dir() => {
                return (!self.is_directory_changed(workspace, scope)).then_some(Found::Nothing);
            }
            // 原来是文件夹。
            _ if self.holds_known => return None,
            _ if scope.holds_source(&self.path) && !is_plain_note => return None,
            Some(metadata) if scope.allows(&self.path) => {
                self.read_file(workspace, scope, &full, metadata)
            }
            _ => return Some(Found::Nothing),
        };
        match found {
            Ok(found) => Some(found),
            // 核对期间被删除，删除事件随后到达。
            Err(error) if error.kind() == io::ErrorKind::NotFound => Some(Found::Nothing),
            Err(_) => None,
        }
    }

    /// 子项变化时系统也会报告文件夹，但其中的笔记会单独报告，不必重新枚举。
    fn is_directory_changed(&self, workspace: &Workspace, scope: &Scope) -> bool {
        if !scope.enters(&self.path) {
            return self.entry && scope.holds_source(&self.path);
        }
        self.entry
            || self.previous.is_some()
            || !self.holds_known
            || !matches!(scope.reaches(workspace, &self.path), Ok(true))
    }

    fn read_file(
        &self,
        workspace: &Workspace,
        scope: &Scope,
        full: &Path,
        metadata: &Metadata,
    ) -> io::Result<Found> {
        if metadata.is_symlink() {
            // 链接会解析到别处，只核对它所在的文件夹。
            let parent = self.path.parent().unwrap_or(Path::new(""));
            let name = full.file_name().unwrap_or_default().to_string_lossy();
            let listed = scope.reaches(workspace, parent)? && !workspace.is_hidden(&name, metadata);
            return Ok(if listed {
                Found::Skipped(LINK.into())
            } else {
                Found::Nothing
            });
        }
        if !is_markdown(&self.path) || !scope.reaches(workspace, &self.path)? {
            return Ok(Found::Nothing);
        }
        Ok(
            match read_note(workspace, &self.path, self.previous.as_ref()) {
                Ok(note) => Found::Note(Box::new(note)),
                Err(error) => Found::Skipped(error.to_string()),
            },
        )
    }
}

fn read_note(workspace: &Workspace, path: &Path, previous: Option<&Note>) -> Result<Note> {
    let full = workspace.root().join(path);
    workspace.ensure_inside(&full)?;
    let stamp = fs::metadata(&full).ok().and_then(|metadata| {
        let modified = metadata.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
        Some((metadata.len(), modified.as_nanos()))
    });
    if let Some(previous) = previous
        && stamp == Some(previous.stamp)
    {
        return Ok(Note {
            identity: file_identity(&full),
            ..previous.clone()
        });
    }
    let source = read_document(&full)?;
    let (headings, tags) = extract(&source);
    Ok(Note {
        revision: Revision::of(&source),
        stamp: stamp.unwrap_or_default(),
        headings,
        tags,
        identity: file_identity(&full),
    })
}

/// 提取标题与已有标签：Front Matter 中的 `tags`，以及正文中的 `#标签`。
fn extract(source: &str) -> (Vec<Mention>, Vec<Mention>) {
    fn visit(node: &Node, source: &str, headings: &mut Vec<Mention>, tags: &mut Vec<Mention>) {
        match node {
            Node::Heading(_) => {
                if let Some(range) = range(node) {
                    headings.push(Mention {
                        text: node.to_string(),
                        range,
                    });
                }
            }
            Node::Yaml(yaml) => {
                if let Some(range) = range(node) {
                    front_matter_tags(&yaml.value, source, range, tags);
                }
            }
            Node::Text(_) => {
                if let Some(range) = range(node) {
                    inline_tags(source, range, tags);
                }
            }
            _ => {}
        }
        for child in node.children().into_iter().flatten() {
            visit(child, source, headings, tags);
        }
    }
    let (mut headings, mut tags) = (Vec::new(), Vec::new());
    if let Some(tree) = parse(source) {
        visit(&tree, source, &mut headings, &mut tags);
    }
    headings.retain(|heading| !heading.text.trim().is_empty());
    let mut known = Vec::new();
    tags.retain(|tag| {
        let new = !known.contains(&tag.text) && known.len() < MAX_TAGS;
        if new {
            known.push(tag.text.clone());
        }
        new
    });
    (headings, tags)
}

fn inline_tags(source: &str, range: Range<usize>, tags: &mut Vec<Mention>) {
    let text = &source[range.clone()];
    for (offset, _) in text.match_indices('#') {
        let start = range.start + offset;
        let opens = source[..start]
            .chars()
            .next_back()
            .is_none_or(char::is_whitespace);
        let length = text[offset + 1..]
            .find(|next: char| !next.is_alphanumeric() && !['-', '_', '/'].contains(&next))
            .unwrap_or(text.len() - offset - 1);
        let name = &text[offset + 1..offset + 1 + length];
        // 纯数字通常是编号。
        if opens && name.chars().any(|next| !next.is_ascii_digit()) {
            tags.push(Mention {
                text: name.to_owned(),
                range: start..start + 1 + length,
            });
        }
    }
}

/// 只识别 `tags: 一, 二`、`tags: [一, 二]` 与逐行列表。
fn front_matter_tags(yaml: &str, source: &str, range: Range<usize>, tags: &mut Vec<Mention>) {
    let mut listing = false;
    for line in yaml.lines() {
        let values = if let Some(values) = line.strip_prefix("tags:") {
            listing = values.trim().is_empty();
            values
        } else if listing && let Some(value) = line.trim_start().strip_prefix("- ") {
            value
        } else {
            listing &= line.trim().is_empty();
            continue;
        };
        for value in values.trim().trim_matches(['[', ']']).split(',') {
            let value = value
                .trim()
                .trim_matches(['"', '\''])
                .trim_start_matches('#');
            let located = (!value.is_empty())
                .then(|| source[range.clone()].find(value))
                .flatten();
            if let Some(offset) = located {
                let start = range.start + offset;
                tags.push(Mention {
                    text: value.to_owned(),
                    range: start..start + value.len(),
                });
            }
        }
    }
}
