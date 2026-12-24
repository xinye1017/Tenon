use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use super::{Note, Outcome};

/// 保存的一组筛选条件。同一篇笔记可以属于多个集合，磁盘上仍只有一份。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Collection {
    pub name: String,
    pub filter: Filter,
    /// 手动加入的笔记，不必符合条件。
    pub added: BTreeSet<PathBuf>,
    /// 从集合中移除的笔记；不影响文件。
    pub removed: BTreeSet<PathBuf>,
}

/// 各项之间为“并且”，同一项内为“或者”；空项不限制。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Filter {
    pub directories: Vec<PathBuf>,
    pub tags: Vec<String>,
    /// 标题包含的文字，不区分大小写。
    pub heading: String,
    /// `None` 表示不限；`Some(false)` 表示尚未确认归类。
    pub confirmed: Option<bool>,
    pub targets: Vec<String>,
}

impl Collection {
    pub fn contains(&self, path: &Path, note: &Note, outcome: Option<&Outcome>) -> bool {
        !self.removed.contains(path)
            && (self.added.contains(path) || self.filter.matches(path, note, outcome))
    }

    pub fn remove(&mut self, path: &Path) {
        self.added.remove(path);
        self.removed.insert(path.to_owned());
    }

    pub fn add(&mut self, path: &Path) {
        self.removed.remove(path);
        self.added.insert(path.to_owned());
    }
}

impl Filter {
    pub fn matches(&self, path: &Path, note: &Note, outcome: Option<&Outcome>) -> bool {
        let heading = self.heading.trim().to_lowercase();
        let target = match outcome {
            Some(Outcome::Target(id)) => Some(id),
            _ => None,
        };
        (self.directories.is_empty() || self.directories.iter().any(|dir| path.starts_with(dir)))
            && (self.tags.is_empty() || note.tags.iter().any(|tag| self.tags.contains(&tag.text)))
            && (heading.is_empty()
                || note
                    .headings
                    .iter()
                    .any(|item| item.text.to_lowercase().contains(&heading)))
            && self
                .confirmed
                .is_none_or(|confirmed| confirmed == outcome.is_some())
            && (self.targets.is_empty() || target.is_some_and(|id| self.targets.contains(id)))
    }
}
