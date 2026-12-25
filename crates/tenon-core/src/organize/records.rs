use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use super::{Collection, Field, Index, Judgment, MoveRecord, Note, identity::file_identity};
use crate::{anchor::Revision, workspace::Workspace};

/// 用户做出的决定。索引重建后仍然保留。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Records {
    pub decisions: BTreeMap<PathBuf, Decision>,
    pub collections: Vec<Collection>,
    /// 用户选择独立保留的疑似重命名，不再询问。
    pub separate: Vec<SuspectedRename>,
    /// 用户允许用于学习的示例，与归类决定分开。
    pub examples: Vec<Example>,
    /// 曾经作为示例的笔记。撤回示例后也不能再当作留出的笔记。
    taught: BTreeSet<PathBuf>,
    /// 跳过的问题；依据没有改变时不再询问。
    pub skipped: BTreeMap<PathBuf, String>,
}

const MAX_REASON: usize = 300;

/// 示例只保存确认当时的文件名、标题与标签。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Example {
    pub path: PathBuf,
    pub revision: Revision,
    pub outcome: Outcome,
    pub snippets: Vec<(Field, String)>,
    /// 用户填写的理由，可以为空。
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Decision {
    pub outcome: Outcome,
    /// 确认时的内容，用于识别应用关闭期间的重命名。
    pub revision: Revision,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    /// 拟归入的目标；文件仍在原处。
    Target(String),
    /// 保留原处，不再建议。
    Keep,
}

/// 旧路径消失，而另一处有内容完全相同的笔记。需要用户确认才接续旧记录。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SuspectedRename {
    pub from: PathBuf,
    /// 内容相同的候选；多于一个时只列出，不推荐。
    pub to: Vec<PathBuf>,
    pub revision: Revision,
}

/// 笔记内容与规则命中情况的摘要。
fn evidence(note: &Note, judgment: &Judgment) -> String {
    super::store::digest(&format!("{:?}{judgment:?}", note.revision), 8)
}

impl Records {
    pub fn outcome(&self, path: &Path) -> Option<&Outcome> {
        self.decisions.get(path).map(|decision| &decision.outcome)
    }

    pub fn confirm(&mut self, index: &Index, path: &Path, outcome: Outcome) -> bool {
        let Some(note) = index.notes.get(path) else {
            return false;
        };
        self.decisions.insert(
            path.to_owned(),
            Decision {
                outcome,
                revision: note.revision,
            },
        );
        true
    }

    /// 撤回决定时，以它为依据的示例一并移除。
    pub fn withdraw(&mut self, path: &Path) {
        self.decisions.remove(path);
        self.forget_example(path);
    }

    /// 用户明确允许后，才把已确认的归类作为示例。
    pub fn learn(&mut self, index: &Index, path: &Path, reason: &str) -> bool {
        let (Some(note), Some(outcome)) = (index.notes.get(path), self.outcome(path).cloned())
        else {
            return false;
        };
        self.forget_example(path);
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        let snippets = std::iter::once((Field::Filename, name.into_owned()))
            .chain(
                note.headings
                    .iter()
                    .map(|item| (Field::Heading, item.text.clone())),
            )
            .chain(note.tags.iter().map(|item| (Field::Tag, item.text.clone())))
            .collect();
        self.taught.insert(path.to_owned());
        self.examples.push(Example {
            path: path.to_owned(),
            revision: note.revision,
            outcome,
            snippets,
            reason: reason.trim().chars().take(MAX_REASON).collect(),
        });
        true
    }

    pub fn forget_example(&mut self, path: &Path) {
        self.examples.retain(|example| example.path != path);
    }

    /// 已确认、从未用于学习的笔记，用来核对规则与说明。与示例内容相同的副本不算。
    pub fn holdout<'a>(&'a self, index: &'a Index) -> impl Iterator<Item = &'a Path> {
        let known: HashSet<_> = self.examples.iter().map(|item| item.revision).collect();
        self.decisions
            .keys()
            .filter(move |path| {
                let note = index.notes.get(*path);
                note.is_some_and(|note| !known.contains(&note.revision))
                    && !self.taught.contains(*path)
                    && !self.is_example(path)
            })
            .map(PathBuf::as_path)
    }

    pub fn is_example(&self, path: &Path) -> bool {
        self.examples.iter().any(|example| example.path == path)
    }

    pub fn skip(&mut self, path: &Path, note: &Note, judgment: &Judgment) {
        self.skipped
            .insert(path.to_owned(), evidence(note, judgment));
    }

    pub fn is_skipped(&self, path: &Path, note: &Note, judgment: &Judgment) -> bool {
        self.skipped.get(path) == Some(&evidence(note, judgment))
    }

    /// 决定仍在，但笔记已经消失、无法读取或不再授权。
    pub fn lost<'a>(&'a self, index: &'a Index) -> impl Iterator<Item = &'a Path> {
        self.decisions
            .keys()
            .filter(|path| !index.notes.contains_key(*path))
            .map(PathBuf::as_path)
    }

    /// 应用运行时收到成对的重命名事件，并核验为同一个文件后，接续旧记录。
    pub fn follow_rename(
        &mut self,
        workspace: &Workspace,
        index: &Index,
        from: &Path,
        to: &Path,
    ) -> bool {
        let same = index.notes.get(from).is_some_and(|note| {
            note.identity.is_some()
                && note.identity == file_identity(&workspace.root().join(to))
                && !workspace.root().join(from).exists()
        });
        if same {
            self.rename(from, to);
        }
        same
    }

    pub(super) fn rename(&mut self, from: &Path, to: &Path) {
        if let Some(decision) = self.decisions.remove(from) {
            self.decisions.insert(to.to_owned(), decision);
        }
        if let Some(skipped) = self.skipped.remove(from) {
            self.skipped.insert(to.to_owned(), skipped);
        }
        if self.taught.remove(from) {
            self.taught.insert(to.to_owned());
        }
        for example in &mut self.examples {
            if example.path == from {
                example.path = to.to_owned();
            }
        }
        for collection in &mut self.collections {
            for members in [&mut collection.added, &mut collection.removed] {
                if members.remove(from) {
                    members.insert(to.to_owned());
                }
            }
        }
    }

    /// 登记一次已经完成的移动或撤销。重复登记没有影响。
    pub fn follow_move(&mut self, record: &MoveRecord) {
        if !record.is_undo() {
            // 归类已经实现，由移动记录保留，撤销时恢复。
            self.decisions.remove(&record.from);
        }
        self.rename(&record.from, &record.to);
        if record.is_undo()
            && let Some(decision) = &record.decision
        {
            self.decisions
                .entry(record.to.clone())
                .or_insert_with(|| decision.clone());
        }
    }

    /// 只比较已有的内容摘要，不访问磁盘；调用者还需确认旧路径已不存在。
    pub fn suspected_renames(&self, index: &Index) -> Vec<SuspectedRename> {
        let lost: Vec<_> = self.lost(index).collect();
        if lost.is_empty() {
            return Vec::new();
        }
        let mut undecided: HashMap<Revision, Vec<&Path>> = HashMap::new();
        for (path, note) in &index.notes {
            if !self.decisions.contains_key(path) {
                undecided.entry(note.revision).or_default().push(path);
            }
        }
        lost.into_iter()
            .filter_map(|from| {
                let revision = self.decisions[from].revision;
                let to = undecided.get(&revision)?;
                let to = to.iter().map(|path| (*path).to_owned()).collect();
                let suspected = SuspectedRename {
                    from: from.to_owned(),
                    to,
                    revision,
                };
                (!self.separate.contains(&suspected)).then_some(suspected)
            })
            .collect()
    }

    /// 用户确认 `to` 就是原来的笔记。
    pub fn link(&mut self, suspected: &SuspectedRename, to: &Path) {
        if suspected.to.iter().any(|candidate| candidate == to) {
            self.rename(&suspected.from, to);
        }
    }

    pub fn keep_separate(&mut self, suspected: SuspectedRename) {
        self.separate.push(suspected);
    }
}
