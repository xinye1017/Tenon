//! 整理计划。在内存中模拟移动，检查链接；只读，真正的移动在 `moves` 中。

use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    fs,
    ops::Range,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

use super::{
    Index, Outcome, Records, Scope, Skipped,
    identity::{FileIdentity, file_identity},
    moves::Ledger,
    scope::missing_folders,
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
    /// 移动之前要新建的文件夹，上级在前。
    pub folders: Vec<PathBuf>,
    repairs: Repairs,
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
    pub(super) identity: Option<FileIdentity>,
    /// 为空时才可以安全移动。
    pub problems: Vec<Problem>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Problem {
    /// 问题所在的笔记与位置；`None` 表示与具体引用无关。
    pub place: Option<(PathBuf, Range<usize>)>,
    pub message: String,
    /// 不移动也存在的问题。
    pub(super) already: bool,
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

    /// 引用某个名称的全部位置，避免逐篇比较整个工作区。
    fn incoming(&self) -> Incoming<'_> {
        let mut incoming = Incoming::new();
        for (path, links) in &self.documents {
            for reference in &links.references {
                if let Some(name) = last_name(&reference.url) {
                    incoming.entry(name).or_default().push((path, reference));
                }
            }
        }
        incoming
    }

    pub(super) fn revision(&self, path: &Path) -> Option<Revision> {
        self.documents.get(path).map(|links| links.revision)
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

type Incoming<'a> = HashMap<String, Vec<(&'a PathBuf, &'a Reference)>>;

/// 同时移动的笔记。空的时候就是现状。
#[derive(Default)]
struct Moves {
    list: Vec<Move>,
    /// 旧位置与新位置（小写）。
    from: HashMap<String, usize>,
    to: HashMap<String, usize>,
    identity: HashMap<FileIdentity, usize>,
}

/// 绝对路径。
struct Move {
    from: PathBuf,
    to: PathBuf,
    identity: Option<FileIdentity>,
}

impl Moves {
    fn push(&mut self, moved: Move) {
        let index = self.list.len();
        self.from.insert(lower(&moved.from), index);
        self.to.insert(lower(&moved.to), index);
        if let Some(identity) = moved.identity {
            self.identity.insert(identity, index);
        }
        self.list.push(moved);
    }

    /// 旧位置上的是哪一篇；同一文件的其他路径写法也算。
    fn source(&self, path: &Path) -> Option<usize> {
        if self.list.is_empty() {
            return None;
        }
        self.from
            .get(&lower(path))
            .copied()
            .or_else(|| self.identity.get(&file_identity(path)?).copied())
    }

    fn find(&self, path: &Path) -> Option<usize> {
        self.to
            .get(&lower(path))
            .copied()
            .or_else(|| self.source(path))
    }

    fn involves(&self, target: &LinkTarget, index: usize) -> bool {
        let is_moved = |path: &PathBuf| self.find(path) == Some(index);
        match target {
            LinkTarget::Document { path, .. } | LinkTarget::File(path) => is_moved(path),
            LinkTarget::Ambiguous { paths, .. } => paths.iter().any(is_moved),
            LinkTarget::External(_)
            | LinkTarget::Heading(_)
            | LinkTarget::Missing(_)
            | LinkTarget::Blocked(_) => false,
        }
    }
}

/// 全部移动完成后的文件信息。
struct View<'a> {
    survey: &'a Survey,
    moves: &'a Moves,
}

impl Files for View<'_> {
    fn is_file(&self, path: &Path) -> bool {
        self.moves.to.contains_key(&lower(path))
            || self.moves.source(path).is_none() && path.is_file()
    }

    fn named(&self, name: &str) -> Vec<PathBuf> {
        let mut found = self.survey.files.get(name).cloned().unwrap_or_default();
        for path in &mut found {
            if let Some(index) = self.moves.from.get(&lower(path)) {
                path.clone_from(&self.moves.list[*index].to);
            }
        }
        found
    }
}

/// Windows 路径不区分大小写。
fn lower(path: &Path) -> String {
    path.to_string_lossy().to_lowercase()
}

/// 现在就无法打开、但移动后能打开的链接，哪些可以算作修复。
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) enum Repairs {
    /// 不允许：移动后可能指向另一篇同名笔记。
    #[default]
    None,
    /// 指向 Tenon 先前移走的笔记，或在这样的笔记中（绝对路径，小写）。整批移动中途停下后，可以继续其余的。
    Moved(HashSet<String>),
    /// 移回原处，恢复原来的链接。
    Any,
}

impl Repairs {
    /// `document` 是链接所在的笔记现在的位置。
    fn allows(&self, document: &Path, old: &LinkTarget, new: &LinkTarget) -> bool {
        let (LinkTarget::Missing(_), LinkTarget::Document { path, .. } | LinkTarget::File(path)) =
            (old, new)
        else {
            return false;
        };
        match self {
            Self::None => false,
            Self::Moved(notes) => notes.contains(&lower(path)) || notes.contains(&lower(document)),
            Self::Any => true,
        }
    }
}

/// 准备移动的一篇，以及已知的不能移动的原因。
pub(super) struct Candidate {
    pub from: PathBuf,
    pub to: PathBuf,
    pub revision: Revision,
    pub problems: Vec<String>,
}

/// 在内存中移动全部候选，检查最终状态；去掉有问题的，再检查其余的，直到结果稳定。
/// `folders` 是移动前会新建的文件夹。
fn solve(
    workspace: &Workspace,
    survey: &Survey,
    candidates: Vec<Candidate>,
    folders: &[PathBuf],
    repairs: &Repairs,
) -> Vec<Item> {
    let mut targets: HashMap<String, usize> = HashMap::new();
    for candidate in &candidates {
        *targets.entry(lower(&candidate.to)).or_default() += 1;
    }
    let mut items: Vec<_> = candidates
        .into_iter()
        .map(|candidate| {
            let mut messages = candidate.problems;
            if targets[&lower(&candidate.to)] > 1 {
                messages.push("计划中有另一篇同名笔记移到同一个文件夹".into());
            }
            Item {
                identity: file_identity(&workspace.root().join(&candidate.from)),
                from: candidate.from,
                to: candidate.to,
                revision: candidate.revision,
                problems: messages
                    .into_iter()
                    .map(|message| Problem {
                        place: None,
                        message,
                        already: false,
                    })
                    .collect(),
            }
        })
        .collect();
    let incoming = survey.incoming();
    loop {
        let mut moves = Moves::default();
        let active: Vec<_> = (0..items.len())
            .filter(|index| items[*index].is_movable())
            .collect();
        for index in &active {
            let item = &items[*index];
            moves.push(Move {
                from: workspace.root().join(&item.from),
                to: workspace.root().join(&item.to),
                identity: item.identity,
            });
        }
        let found: Vec<_> = active
            .iter()
            .enumerate()
            .map(|(moved, index)| {
                items[*index].check(
                    workspace, survey, &moves, moved, &incoming, folders, repairs,
                )
            })
            .collect();
        if found.iter().all(Vec::is_empty) {
            return items;
        }
        for (index, problems) in active.into_iter().zip(found) {
            items[index].problems = problems;
        }
    }
}

impl Plan {
    /// 只为已确认归入目标、且不在目标文件夹中的笔记生成计划。`omitted` 是用户去掉的笔记。
    pub fn new(
        workspace: &Workspace,
        index: &Index,
        records: &Records,
        scope: &Scope,
        survey: &Survey,
        omitted: &BTreeSet<PathBuf>,
        ledger: &Ledger,
    ) -> Self {
        let mut planned = Vec::new();
        let mut unusable = HashMap::new();
        for target in scope.targets.iter().filter(|target| target.new) {
            match missing_folders(workspace, &target.path) {
                Ok(missing) => planned.extend(missing),
                Err(reason) => {
                    unusable.insert(target.id.as_str(), reason);
                }
            }
        }
        let candidates = index
            .notes
            .iter()
            .filter(|(from, _)| !omitted.contains(*from))
            .filter_map(|(from, note)| {
                let Some(Outcome::Target(id)) = records.outcome(from) else {
                    return None;
                };
                let to = scope.target(id)?.path.join(from.file_name()?);
                (to != *from).then(|| Candidate {
                    from: from.clone(),
                    to,
                    revision: note.revision,
                    problems: unusable.get(id.as_str()).cloned().into_iter().collect(),
                })
            })
            .collect();
        let moved = ledger
            .batches
            .iter()
            .flat_map(|batch| &batch.moves)
            .map(|record| lower(&workspace.root().join(&record.to)))
            .collect();
        Self::of(
            workspace,
            survey,
            candidates,
            planned,
            Repairs::Moved(moved),
        )
    }

    /// 检查一批候选。`planned` 是可以新建的文件夹。
    pub(super) fn of(
        workspace: &Workspace,
        survey: &Survey,
        candidates: Vec<Candidate>,
        mut planned: Vec<PathBuf>,
        repairs: Repairs,
    ) -> Self {
        // 排序后上级在前。
        planned.sort();
        planned.dedup();
        let items = solve(workspace, survey, candidates, &planned, &repairs);
        // 只新建可以移动的笔记所需的文件夹。
        planned.retain(|folder| {
            items
                .iter()
                .any(|item| item.is_movable() && item.to.starts_with(folder))
        });
        Self {
            items,
            folders: planned,
            repairs,
            checked: survey.documents.len(),
            unread: survey.unread,
            skipped: survey.skipped.clone(),
        }
    }

    pub fn movable(&self) -> impl Iterator<Item = &Item> {
        self.items.iter().filter(|item| item.is_movable())
    }

    /// 按现状重新检查同一批移动。与原来的结果不同时，先前的确认失效。
    pub(super) fn again(&self, workspace: &Workspace, survey: &Survey) -> Self {
        let candidates = self
            .movable()
            .map(|item| Candidate {
                from: item.from.clone(),
                to: item.to.clone(),
                revision: item.revision,
                problems: Vec::new(),
            })
            .collect();
        let planned = self
            .folders
            .iter()
            .filter_map(|folder| missing_folders(workspace, folder).ok())
            .flatten()
            .collect();
        Self::of(workspace, survey, candidates, planned, self.repairs.clone())
    }
}

impl Item {
    /// 只移动这一篇时的结果。与原来的结果不相等时，先前的确认失效。
    pub fn again(&self, workspace: &Workspace, survey: &Survey) -> Self {
        Self::alone(
            workspace,
            survey,
            &self.from,
            &self.to,
            self.revision,
            &Repairs::None,
        )
    }

    pub(super) fn alone(
        workspace: &Workspace,
        survey: &Survey,
        from: &Path,
        to: &Path,
        revision: Revision,
        repairs: &Repairs,
    ) -> Self {
        let candidate = Candidate {
            from: from.to_owned(),
            to: to.to_owned(),
            revision,
            problems: Vec::new(),
        };
        solve(workspace, survey, vec![candidate], &[], repairs).remove(0)
    }

    pub fn is_movable(&self) -> bool {
        self.problems.is_empty()
    }

    /// 全部移动完成后，与这一篇有关的问题。`index` 是它在 `moves` 中的位置。
    #[expect(clippy::too_many_arguments)]
    fn check(
        &self,
        workspace: &Workspace,
        survey: &Survey,
        moves: &Moves,
        index: usize,
        incoming: &Incoming,
        folders: &[PathBuf],
        repairs: &Repairs,
    ) -> Vec<Problem> {
        let moved = &moves.list[index];
        let mut problems = Vec::new();
        let mut add = |place: Option<(PathBuf, Range<usize>)>, message: String, already: bool| {
            let problem = Problem {
                place,
                message,
                already,
            };
            if !problems.contains(&problem) {
                problems.push(problem);
            }
        };
        let directory = moved.to.parent().unwrap_or(workspace.root());
        let is_planned = folders
            .iter()
            .any(|folder| Some(folder.as_path()) == self.to.parent());
        // 将要新建的文件夹是空的，不会有同名文件。
        if is_planned {
        } else if workspace.ensure_inside(directory).is_err() || !directory.is_dir() {
            add(None, "目标文件夹不存在或是链接".into(), false);
        } else if fs::symlink_metadata(&moved.to).is_ok() {
            add(None, "目标文件夹中已有同名文件".into(), false);
        }
        if !survey.is_complete() {
            add(None, "没有检查全部笔记，无法排除其他引用".into(), false);
        }
        let before = View {
            survey,
            moves: &Moves::default(),
        };
        let after = View { survey, moves };
        match survey.documents.get(&self.from) {
            None => add(None, "没有读取这篇笔记的链接".into(), false),
            Some(links) if links.revision != self.revision => {
                add(None, "笔记已改变，请重新扫描".into(), false);
            }
            Some(links) => {
                for reference in &links.references {
                    let old = resolve_link_in(&before, workspace, &moved.from, &reference.url);
                    let new = resolve_link_in(&after, workspace, &moved.to, &reference.url);
                    if !repairs.allows(&moved.from, &old, &new)
                        && let Some((already, message)) = compare(&old, &new, moves, &reference.url)
                    {
                        add(
                            Some((self.from.clone(), reference.range.clone())),
                            message,
                            already,
                        );
                    }
                }
                for (range, _) in &links.html {
                    add(
                        Some((self.from.clone(), range.clone())),
                        "无法判断 HTML 中的地址".into(),
                        false,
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
            // 引用它的笔记也可能在同一批中移动。
            let place = moves
                .source(&path)
                .map_or(&path, |index| &moves.list[index].to);
            let new = resolve_link_in(&after, workspace, place, &reference.url);
            // 与这篇笔记无关的同名引用不受影响。
            if !moves.involves(&old, index) && !moves.involves(&new, index) {
                continue;
            }
            if !repairs.allows(&path, &old, &new)
                && let Some((already, message)) = compare(&old, &new, moves, &reference.url)
            {
                add(
                    Some(((*document).clone(), reference.range.clone())),
                    message,
                    already,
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
                    add(
                        Some((document.clone(), range.clone())),
                        "无法判断 HTML 中的地址".into(),
                        false,
                    );
                }
            }
        }
        problems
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

/// 移动前后指向同一个文件时返回 `None`；原来就不能确定的引用同样报告。
fn compare(old: &LinkTarget, new: &LinkTarget, moves: &Moves, url: &str) -> Option<(bool, String)> {
    let url = decode(url.strip_prefix(WIKI_SCHEME).unwrap_or(url));
    let key = |path: &PathBuf| moves.find(path).ok_or_else(|| lower(path));
    match (old, new) {
        (LinkTarget::External(_), LinkTarget::External(_))
        | (LinkTarget::Heading(_), LinkTarget::Heading(_)) => None,
        (LinkTarget::Blocked(_) | LinkTarget::Missing(_), _) => {
            Some((true, format!("“{url}”现在就无法打开")))
        }
        (LinkTarget::Ambiguous { .. }, _) => Some((true, format!("“{url}”现在就有多个同名文件"))),
        (_, LinkTarget::Ambiguous { .. }) => {
            Some((false, format!("移动后“{url}”会有多个同名文件")))
        }
        (
            LinkTarget::Document { path: old, .. } | LinkTarget::File(old),
            LinkTarget::Document { path: new, .. } | LinkTarget::File(new),
        ) if key(old) == key(new) => None,
        (_, LinkTarget::Document { .. } | LinkTarget::File(_)) => {
            Some((false, format!("移动后“{url}”会指向另一个文件")))
        }
        _ => Some((false, format!("移动后“{url}”会失效"))),
    }
}
