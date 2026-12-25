//! 只读的整理计划。在内存中模拟移动，检查链接；没有任何移动文件的代码。

use std::{
    collections::{BTreeMap, HashMap},
    fs,
    ops::Range,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

use super::{
    Index, Outcome, Records, Scope, Skipped,
    identity::{FileIdentity, file_identity},
};
use crate::{
    anchor::Revision,
    document::read_document,
    links::{Files, LinkTarget, WIKI_SCHEME, decode, names, resolve_link_in},
    markdown::{Document, Reference, html},
    workspace::{EntryKind, Workspace},
};

const MAX_ENTRIES: usize = 100_000;

/// 一次链接检查所读到的内容。只保留链接，不保留正文。
#[derive(Debug, Clone, Default)]
pub struct Survey {
    documents: BTreeMap<PathBuf, Links>,
    /// 名称（小写）到文件的绝对路径。
    files: HashMap<String, Vec<PathBuf>>,
    /// 用户没有允许读取的笔记数。
    pub unread: usize,
    /// 无法检查的条目。
    pub skipped: Vec<Skipped>,
}

#[derive(Debug, Clone)]
struct Links {
    revision: Revision,
    references: Vec<Reference>,
    /// 带有地址的原始 HTML。
    html: Vec<(Range<usize>, String)>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Plan {
    pub items: Vec<Item>,
    /// 检查过链接的笔记数。
    pub checked: usize,
    pub unread: usize,
    pub skipped: Vec<Skipped>,
}

/// 一篇已确认去向的笔记。路径相对工作区根目录。
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub from: PathBuf,
    pub to: PathBuf,
    pub revision: Revision,
    identity: Option<FileIdentity>,
    /// 为空时才可以安全移动。
    pub problems: Vec<Problem>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Problem {
    /// 问题所在的笔记与位置；`None` 表示与具体引用无关。
    pub place: Option<(PathBuf, Range<usize>)>,
    pub message: String,
}

/// 移动中断后，由两个位置的现状得出的唯一处理方式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recovery {
    NotMoved,
    Moved,
    /// 保留现场，由用户处理。
    Hold,
}

impl Survey {
    /// 枚举工作区的文件，只读取 `permitted` 允许的笔记。取消时返回 `None`。
    pub fn scan(
        workspace: &Workspace,
        permitted: impl Fn(&Path) -> bool,
        cancelled: &AtomicBool,
    ) -> Option<Self> {
        let root = workspace.root();
        let relative = |path: &Path| path.strip_prefix(root).unwrap_or(path).to_owned();
        let mut survey = Self::default();
        let mut skip = Vec::new();
        let mut pending = vec![root.to_owned()];
        let mut visited = 0;
        while let Some(directory) = pending.pop() {
            let entries = match workspace.list(&directory) {
                Ok(entries) => entries,
                Err(error) => {
                    skip.push((relative(&directory), error.to_string()));
                    continue;
                }
            };
            for entry in entries {
                if cancelled.load(Ordering::Relaxed) {
                    return None;
                }
                visited += 1;
                if visited > MAX_ENTRIES {
                    skip.push((
                        relative(&directory),
                        format!("超过 {MAX_ENTRIES} 项，其余没有检查"),
                    ));
                    pending.clear();
                    break;
                }
                let path = relative(&entry.path);
                match entry.kind {
                    EntryKind::Directory => {
                        pending.push(entry.path);
                        continue;
                    }
                    EntryKind::Link => {
                        skip.push((path, "不跟随链接".into()));
                        continue;
                    }
                    EntryKind::File => {}
                    EntryKind::Markdown if !permitted(&path) => survey.unread += 1,
                    EntryKind::Markdown => {
                        match read_document(&entry.path)
                            .map_err(|error| error.to_string())
                            .and_then(Links::new)
                        {
                            Ok(links) => {
                                survey.documents.insert(path, links);
                            }
                            Err(reason) => skip.push((path, reason)),
                        }
                    }
                }
                for name in names(&entry.path) {
                    survey
                        .files
                        .entry(name)
                        .or_default()
                        .push(entry.path.clone());
                }
            }
        }
        survey.skipped = skip
            .into_iter()
            .map(|(path, reason)| Skipped { path, reason })
            .collect();
        Some(survey)
    }

    fn is_complete(&self) -> bool {
        self.unread == 0 && self.skipped.is_empty()
    }
}

impl Links {
    fn new(source: String) -> Result<Self, String> {
        let lower = source.to_lowercase();
        let html = if lower.contains("src") || lower.contains("href") {
            html(&source)
                .into_iter()
                .map(|range| (range.clone(), decode(&source[range]).to_lowercase()))
                .filter(|(_, text)| text.contains("src") || text.contains("href"))
                .collect()
        } else {
            Vec::new()
        };
        let revision = Revision::of(&source);
        let document = Document::prepare(source, |_| Ok(PathBuf::new()));
        Ok(Self {
            revision,
            references: document.references().ok_or("无法解析")?,
            html,
        })
    }
}

/// 把一篇笔记放到新位置后的文件信息；`moved` 为 `None` 时就是现状。
struct View<'a> {
    survey: &'a Survey,
    moved: Option<&'a Move>,
}

/// 绝对路径。
struct Move {
    from: PathBuf,
    to: PathBuf,
    identity: Option<FileIdentity>,
}

impl Move {
    fn is_source(&self, path: &Path) -> bool {
        same(path, &self.from) || self.identity.is_some() && file_identity(path) == self.identity
    }
}

impl Files for View<'_> {
    fn is_file(&self, path: &Path) -> bool {
        match self.moved {
            Some(moved) if same(path, &moved.to) => true,
            Some(moved) if moved.is_source(path) => false,
            _ => path.is_file(),
        }
    }

    fn named(&self, name: &str) -> Vec<PathBuf> {
        let mut found = self.survey.files.get(name).cloned().unwrap_or_default();
        if let Some(moved) = self.moved {
            for path in &mut found {
                if *path == moved.from {
                    path.clone_from(&moved.to);
                }
            }
        }
        found
    }
}

/// Windows 路径不区分大小写。
fn same(a: &Path, b: &Path) -> bool {
    a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
}

impl Plan {
    /// 只为已确认归入目标、且不在目标文件夹中的笔记生成计划。
    pub fn new(
        workspace: &Workspace,
        index: &Index,
        records: &Records,
        scope: &Scope,
        survey: &Survey,
    ) -> Self {
        // 引用某个名称的全部位置，避免逐篇比较整个工作区。
        let mut incoming: HashMap<String, Vec<(&PathBuf, &Reference)>> = HashMap::new();
        for (path, links) in &survey.documents {
            for reference in &links.references {
                if let Some(name) = last_name(&reference.url) {
                    incoming.entry(name).or_default().push((path, reference));
                }
            }
        }
        let items = index
            .notes
            .iter()
            .filter_map(|(from, note)| {
                let Some(Outcome::Target(id)) = records.outcome(from) else {
                    return None;
                };
                let to = scope.target(id)?.path.join(from.file_name()?);
                if to == *from {
                    return None;
                }
                let absolute = workspace.root().join(from);
                let moved = Move {
                    identity: file_identity(&absolute),
                    from: absolute,
                    to: workspace.root().join(&to),
                };
                let mut item = Item {
                    from: from.clone(),
                    to,
                    revision: note.revision,
                    identity: moved.identity,
                    problems: Vec::new(),
                };
                item.check(workspace, survey, &moved, &incoming);
                Some(item)
            })
            .collect();
        Self {
            items,
            checked: survey.documents.len(),
            unread: survey.unread,
            skipped: survey.skipped.clone(),
        }
    }
}

impl Item {
    pub fn is_movable(&self) -> bool {
        self.problems.is_empty()
    }

    fn check(
        &mut self,
        workspace: &Workspace,
        survey: &Survey,
        moved: &Move,
        incoming: &HashMap<String, Vec<(&PathBuf, &Reference)>>,
    ) {
        let mut problems = Vec::new();
        let mut report = |place: Option<(PathBuf, Range<usize>)>, message: String| {
            let problem = Problem { place, message };
            if !problems.contains(&problem) {
                problems.push(problem);
            }
        };
        let directory = moved.to.parent().unwrap_or(workspace.root());
        if workspace.ensure_inside(directory).is_err() || !directory.is_dir() {
            report(None, "目标文件夹不存在或是链接".into());
        } else if fs::symlink_metadata(&moved.to).is_ok() {
            report(None, "目标文件夹中已有同名文件".into());
        }
        if !survey.is_complete() {
            report(None, "没有检查全部笔记，无法排除其他引用".into());
        }
        let before = View {
            survey,
            moved: None,
        };
        let after = View {
            survey,
            moved: Some(moved),
        };
        match survey.documents.get(&self.from) {
            None => report(None, "没有读取这篇笔记的链接".into()),
            Some(links) if links.revision != self.revision => {
                report(None, "笔记已改变，请重新扫描".into());
            }
            Some(links) => {
                for reference in &links.references {
                    let old = resolve_link_in(&before, workspace, &moved.from, &reference.url);
                    let new = resolve_link_in(&after, workspace, &moved.to, &reference.url);
                    if let Some(message) = compare(&old, &new, moved, &reference.url) {
                        report(Some((self.from.clone(), reference.range.clone())), message);
                    }
                }
                for (range, _) in &links.html {
                    report(
                        Some((self.from.clone(), range.clone())),
                        "无法判断 HTML 中的地址".into(),
                    );
                }
            }
        }
        for (document, reference) in names(&self.from)
            .filter_map(|name| incoming.get(&name))
            .flatten()
        {
            if **document == self.from {
                continue;
            }
            let path = workspace.root().join(document);
            let old = resolve_link_in(&before, workspace, &path, &reference.url);
            let new = resolve_link_in(&after, workspace, &path, &reference.url);
            // 与这篇笔记无关的同名引用不受影响。
            if !involves(&old, moved) && !involves(&new, moved) {
                continue;
            }
            if let Some(message) = compare(&old, &new, moved, &reference.url) {
                report(
                    Some(((*document).clone(), reference.range.clone())),
                    message,
                );
            }
        }
        let name = self
            .from
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .to_lowercase();
        for (document, links) in &survey.documents {
            for (range, text) in &links.html {
                if *document != self.from && text.contains(&name) {
                    report(
                        Some((document.clone(), range.clone())),
                        "无法判断 HTML 中的地址".into(),
                    );
                }
            }
        }
        self.problems = problems;
    }

    /// 演练移动中断后的恢复判断：只查看两个位置，不改变任何文件。
    pub fn observe(&self, workspace: &Workspace) -> Recovery {
        #[derive(PartialEq)]
        enum Place {
            Empty,
            Original,
            Other,
        }
        let look = |path: &Path| {
            let path = workspace.root().join(path);
            if workspace.ensure_inside(&path).is_err() {
                return Place::Other;
            }
            match fs::symlink_metadata(&path) {
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Place::Empty,
                Ok(_)
                    if self.identity.is_some()
                        && file_identity(&path) == self.identity
                        && read_document(&path)
                            .is_ok_and(|source| Revision::of(&source) == self.revision) =>
                {
                    Place::Original
                }
                _ => Place::Other,
            }
        };
        match (look(&self.from), look(&self.to)) {
            (Place::Original, Place::Empty) => Recovery::NotMoved,
            (Place::Empty, Place::Original) => Recovery::Moved,
            _ => Recovery::Hold,
        }
    }
}

/// 链接地址中最后一段名称（小写）；没有文件名时返回 `None`。
fn last_name(url: &str) -> Option<String> {
    let path = url.strip_prefix(WIKI_SCHEME).unwrap_or(url);
    let path = decode(path.split(['#', '?']).next()?);
    let name = path.split('#').next()?.rsplit(['/', '\\']).next()?;
    let name = name.trim().to_lowercase();
    (!name.is_empty()).then_some(name)
}

fn involves(target: &LinkTarget, moved: &Move) -> bool {
    let is_moved = |path: &PathBuf| same(path, &moved.to) || moved.is_source(path);
    match target {
        LinkTarget::Document { path, .. } | LinkTarget::File(path) => is_moved(path),
        LinkTarget::Ambiguous { paths, .. } => paths.iter().any(is_moved),
        LinkTarget::External(_)
        | LinkTarget::Heading(_)
        | LinkTarget::Missing(_)
        | LinkTarget::Blocked(_) => false,
    }
}

/// 移动前后指向同一个文件时返回 `None`；原来就不能确定的引用同样报告。
fn compare(old: &LinkTarget, new: &LinkTarget, moved: &Move, url: &str) -> Option<String> {
    let url = decode(url.strip_prefix(WIKI_SCHEME).unwrap_or(url));
    let key = |path: &PathBuf| {
        if same(path, &moved.to) || moved.is_source(path) {
            None
        } else {
            Some(path.to_string_lossy().to_lowercase())
        }
    };
    match (old, new) {
        (LinkTarget::External(_), LinkTarget::External(_))
        | (LinkTarget::Heading(_), LinkTarget::Heading(_)) => None,
        (LinkTarget::Blocked(_) | LinkTarget::Missing(_), _) => {
            Some(format!("“{url}”现在就无法打开"))
        }
        (LinkTarget::Ambiguous { .. }, _) => Some(format!("“{url}”现在就有多个同名文件")),
        (_, LinkTarget::Ambiguous { .. }) => Some(format!("移动后“{url}”会有多个同名文件")),
        (
            LinkTarget::Document { path: old, .. } | LinkTarget::File(old),
            LinkTarget::Document { path: new, .. } | LinkTarget::File(new),
        ) if key(old) == key(new) => None,
        (_, LinkTarget::Document { .. } | LinkTarget::File(_)) => {
            Some(format!("移动后“{url}”会指向另一个文件"))
        }
        _ => Some(format!("移动后“{url}”会失效")),
    }
}
