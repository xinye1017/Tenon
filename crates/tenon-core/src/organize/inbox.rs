//! 主页只判断收藏列表中的文件，不扫描工作区、不写索引、不调用外部服务。
use std::path::{Path, PathBuf};

use super::{
    Index, Judgment, Judgments, Note, Outcome, Policy, Records, RuleSet, Scope, Store, Target,
};
use crate::{
    Result, inbox,
    workspace::{Workspace, is_markdown},
};

#[derive(Clone, PartialEq, Eq)]
pub struct InboxRules {
    scope: Scope,
    version: u64,
    rules: RuleSet,
}

#[derive(Clone, Debug, PartialEq)]
pub struct InboxSuggestion {
    pub path: PathBuf,
    pub note: Note,
    pub target: Target,
    pub reason: String,
    scope: u64,
    rules: u64,
    model: bool,
}

impl InboxRules {
    pub fn new(scope: &Scope, policy: &Policy) -> Self {
        Self {
            scope: scope.clone(),
            version: policy.rules.revision(),
            rules: policy.rules.current().clone(),
        }
    }

    pub fn load(store: &Store) -> Result<Self> {
        Ok(Self::new(&store.scope()?, &store.policy()?))
    }

    /// 先判断目录与文件的授权，再访问文件系统。单独授权一篇笔记不授权其父目录。
    pub fn suggest(
        &self,
        workspace: &Workspace,
        inbox: &Path,
        saved: &Path,
    ) -> Option<InboxSuggestion> {
        if self.rules.rules.is_empty() {
            return None;
        }
        let (path, mut index) = self.read_one(workspace, inbox, saved)?;
        let mut judgments = Judgments::default();
        judgments.refresh(&index, &self.rules, &self.scope);
        let Judgment::Suggest { target, evidence } = judgments.get(&path) else {
            return None;
        };
        let hit = evidence.first()?;
        Some(InboxSuggestion {
            note: index.notes.remove(&path)?,
            path,
            target: self.scope.target(target)?.clone(),
            reason: format!("{}「{}」命中规则 {}", hit.field.name(), hit.text, hit.rule),
            scope: self.scope.revision,
            rules: self.version,
            model: false,
        })
    }

    /// 只读已完成收藏并且在整理范围内的单篇 Markdown。
    pub fn read_one(
        &self,
        workspace: &Workspace,
        inbox: &Path,
        saved: &Path,
    ) -> Option<(PathBuf, Index)> {
        let folder = inbox.strip_prefix(workspace.root()).ok()?;
        let path = saved.strip_prefix(workspace.root()).ok()?;
        if !self.scope.is_ready()
            || !self.scope.enters(folder)
            || !saved.starts_with(inbox)
            || !self.scope.allows(path)
            || !is_markdown(path)
        {
            return None;
        }
        inbox::check(saved.parent()?).ok()?;
        let mut index = Index::default();
        let found = index.touch(path, true).read(workspace, &self.scope)?;
        index.apply(path, found);
        Some((path.to_owned(), index))
    }

    pub fn from_candidate(
        &self,
        path: PathBuf,
        mut index: Index,
        candidate: super::classify::Candidate,
    ) -> Option<InboxSuggestion> {
        if !candidate.is_current(&index, &self.scope, &path) {
            return None;
        }
        let super::classify::Answer::Suggest { target, .. } = candidate.answer else {
            return None;
        };
        Some(InboxSuggestion {
            note: index.notes.remove(&path)?,
            path,
            target: self.scope.target(&target)?.clone(),
            reason: candidate.reason,
            scope: self.scope.revision,
            rules: self.version,
            model: true,
        })
    }
}

impl InboxSuggestion {
    pub fn still_matches(
        &self,
        rules: &InboxRules,
        ws: &Workspace,
        inbox: &Path,
        saved: &Path,
    ) -> bool {
        if !self.model {
            return rules.suggest(ws, inbox, saved).as_ref() == Some(self);
        }
        rules
            .read_one(ws, inbox, saved)
            .is_some_and(|(path, index)| {
                path == self.path && index.notes.get(&path) == Some(&self.note)
            })
    }

    pub fn current(&self, scope: &Scope, policy: &Policy, records: &Records) -> bool {
        self.scope == scope.revision
            && self.rules == policy.rules.revision()
            && scope.allows(&self.path)
            && scope.target(&self.target.id) == Some(&self.target)
            && records.outcome(&self.path).is_none()
    }

    /// 整理页尚未打开时，复核现有决定并只写入应用数据目录。
    pub fn record(&self, store: &Store) -> Result<bool> {
        let mut records = store.records()?;
        if !self.current(&store.scope()?, &store.policy()?, &records) {
            return Ok(false);
        }
        let mut index = Index::default();
        index.notes.insert(self.path.clone(), self.note.clone());
        records.confirm(&index, &self.path, Outcome::Target(self.target.id.clone()));
        store.save_records(&records)?;
        Ok(true)
    }
}
