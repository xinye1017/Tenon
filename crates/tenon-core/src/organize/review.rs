use std::path::{Path, PathBuf};

use super::{Index, Judgment, Outcome, Proposal, Records, RuleSet, Scope, rules::Matcher};

/// 启用提案之前的检查结果：已确认归类的回测，以及对其余笔记的全部影响。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Review {
    /// 参与回测的已确认笔记。
    pub checked: usize,
    pub regressions: Vec<Regression>,
    /// 已确认但这次没有读到的笔记，无法回测。
    pub unverifiable: Vec<PathBuf>,
    /// 尚未确认的笔记中，建议会改变的全部条目。
    pub changes: Vec<Change>,
}

/// 新规则对一篇已确认的笔记判断得比现行规则更差。
#[derive(Debug, Clone, PartialEq)]
pub struct Regression {
    pub path: PathBuf,
    pub decided: Outcome,
    pub judgment: Judgment,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    pub path: PathBuf,
    pub before: Judgment,
    pub after: Judgment,
}

impl Review {
    pub fn new(
        index: &Index,
        records: &Records,
        rules: &RuleSet,
        proposal: &Proposal,
        scope: &Scope,
    ) -> Self {
        let (before, after) = (in_scope(rules, scope), in_scope(&proposal.rules, scope));
        let (before, after) = (before.matcher(), after.matcher());
        let mut review = Self::default();
        for (path, decision) in &records.decisions {
            if let Outcome::Target(id) = &decision.outcome
                && scope.target(id).is_none()
            {
                continue;
            }
            if index.notes.contains_key(path) {
                review.checked += 1;
            } else if index.skipped.iter().any(|skipped| skipped.path == *path) {
                review.unverifiable.push(path.clone());
            }
        }
        for (path, note) in &index.notes {
            let judge = |matcher: &Matcher| matcher.judge(path, note);
            let (old, new) = (judge(&before), judge(&after));
            match records.outcome(path) {
                Some(Outcome::Target(id)) if scope.target(id).is_none() => {}
                // 人工决定不变，但不能掩盖规则本身的倒退。
                Some(decided) => {
                    if is_worse(decided, &old, &new, proposal.withdraws) {
                        review.regressions.push(Regression {
                            path: path.clone(),
                            decided: decided.clone(),
                            judgment: new,
                        });
                    }
                }
                None if is_same(&old, &new) => {}
                None => review.changes.push(Change {
                    path: path.clone(),
                    before: old,
                    after: new,
                }),
            }
        }
        review
    }

    pub fn is_passed(&self) -> bool {
        self.regressions.is_empty() && self.unverifiable.is_empty()
    }

    /// 会新出现或改变去向的建议。
    pub fn new_suggestions(&self) -> impl Iterator<Item = (&Path, &str)> {
        self.changes.iter().filter_map(|change| {
            let target = change.after.target()?;
            (change.before.target() != Some(target)).then_some((change.path.as_path(), target))
        })
    }
}

fn in_scope(rules: &RuleSet, scope: &Scope) -> RuleSet {
    rules
        .rules
        .iter()
        .filter(|rule| scope.target(&rule.target).is_some())
        .cloned()
        .collect()
}

/// 依据改变而去向不变，不算变化。
fn is_same(old: &Judgment, new: &Judgment) -> bool {
    let conflicts = |judgment: &Judgment| matches!(judgment, Judgment::Conflict(_));
    old.target() == new.target() && conflicts(old) == conflicts(new)
}

/// 旧错误改为待判断可以接受；用户主动停用或回退时，正确建议退为待判断也可以接受。
fn is_worse(decided: &Outcome, old: &Judgment, new: &Judgment, withdraws: bool) -> bool {
    let expected = match decided {
        Outcome::Target(id) => Some(id.as_str()),
        Outcome::Keep => None,
    };
    match new.target() {
        target if target == expected => false,
        None => !withdraws && old.target() == expected,
        Some(_) => old.target() != new.target(),
    }
}
