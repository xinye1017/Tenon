use std::path::PathBuf;

use super::{
    Example, Field, Index, Judgment, Outcome, Records, Rule, RuleSet, Scope,
    question::{shared_text, words},
    rules::{MAX_RULES, normalize},
};

/// 对现行规则的修改建议。采纳之前不影响任何判断，也不保存到磁盘。
#[derive(Debug, Clone, PartialEq)]
pub struct Proposal {
    /// 采纳后的全部规则。
    pub rules: RuleSet,
    /// 新的分类说明；`None` 表示不改。
    pub guidance: Option<String>,
    /// 模型希望用户澄清的问题。
    pub question: String,
    /// 不能得出规则的示例。
    pub unresolved: Vec<PathBuf>,
    /// 用户主动停用规则或回退版本，允许原有建议退为待判断。
    pub withdraws: bool,
    pub(super) basis: String,
}

/// 提案所依据的示例、规则与范围。
pub(super) fn basis(records: &Records, rules: &RuleSet, scope: &Scope) -> String {
    super::store::digest(
        &format!("{:?}{rules:?}{}", records.examples, scope.revision),
        16,
    )
}

impl Proposal {
    /// 用示例的标题与标签在本机生成草稿，不调用模型。
    pub fn draft(index: &Index, records: &Records, rules: &RuleSet, scope: &Scope) -> Self {
        let mut proposed = rules.clone();
        let mut unresolved = Vec::new();
        for example in &records.examples {
            let Outcome::Target(target) = &example.outcome else {
                continue;
            };
            if scope.target(target).is_none()
                || proposed.judge_example(example).target() == Some(target)
            {
                continue;
            }
            let rule = candidates(example, index)
                .into_iter()
                .map(|(field, word)| Rule {
                    id: proposed.next_id(),
                    field,
                    all: vec![word],
                    exclude: Vec::new(),
                    target: target.clone(),
                })
                .find(|rule| !contradicts(rule, index, records));
            match rule {
                Some(rule) if proposed.rules.len() < MAX_RULES => proposed.rules.push(rule),
                _ => unresolved.push(example.path.clone()),
            }
        }
        Self {
            rules: proposed,
            guidance: None,
            question: String::new(),
            unresolved,
            withdraws: false,
            basis: basis(records, rules, scope),
        }
    }

    /// 用户主动停用一条规则，或回退到以前的规则。
    pub fn withdraw(proposed: RuleSet, records: &Records, rules: &RuleSet, scope: &Scope) -> Self {
        Self {
            rules: proposed,
            guidance: None,
            question: String::new(),
            unresolved: Vec::new(),
            withdraws: true,
            basis: basis(records, rules, scope),
        }
    }

    pub fn is_unchanged(&self, rules: &RuleSet) -> bool {
        self.rules == *rules && self.guidance.is_none()
    }

    /// 示例、规则或范围改变后，提案过期。
    pub fn is_current(&self, records: &Records, rules: &RuleSet, scope: &Scope) -> bool {
        self.basis == basis(records, rules, scope)
    }

    pub fn added<'a>(&'a self, rules: &'a RuleSet) -> impl Iterator<Item = &'a Rule> {
        self.rules
            .rules
            .iter()
            .filter(|rule| !rules.rules.contains(rule))
    }

    pub fn removed<'a>(&'a self, rules: &'a RuleSet) -> impl Iterator<Item = &'a Rule> {
        rules
            .rules
            .iter()
            .filter(|rule| !self.rules.rules.contains(rule))
    }
}

impl RuleSet {
    pub(super) fn next_id(&self) -> String {
        (1..)
            .map(|number| format!("r{number}"))
            .find(|id| self.rules.iter().all(|rule| rule.id != *id))
            .unwrap_or_default()
    }

    fn judge_example(&self, example: &Example) -> Judgment {
        let values: Vec<_> = example
            .snippets
            .iter()
            .map(|(field, text)| (*field, text.clone(), None))
            .collect();
        self.matcher().judge_values(&values)
    }
}

/// 与其他笔记共有的文字，较长者在前；没有共有文字时使用整个标题或标签。
fn candidates(example: &Example, index: &Index) -> Vec<(Field, String)> {
    let mut found: Vec<(usize, Field, String)> = Vec::new();
    for (field, text) in &example.snippets {
        if *field == Field::Filename {
            continue;
        }
        let value = normalize(text);
        for word in words(&value) {
            let others: Vec<Vec<String>> = index
                .notes
                .iter()
                .filter(|(path, _)| **path != example.path)
                .map(|(_, note)| {
                    let items = match field {
                        Field::Tag => &note.tags,
                        _ => &note.headings,
                    };
                    items.iter().map(|item| normalize(&item.text)).collect()
                })
                .filter(|values: &Vec<String>| values.iter().any(|value| value.contains(&word)))
                .collect();
            if !others.is_empty()
                && let Some(shared) = shared_text(&word, std::slice::from_ref(&value), &others)
            {
                found.push((shared.chars().count(), *field, original(text, &shared)));
            }
        }
    }
    found.sort_by_key(|(length, ..)| std::cmp::Reverse(*length));
    let whole = example
        .snippets
        .iter()
        .filter(|(field, text)| *field != Field::Filename && text.trim().chars().count() <= 80)
        .map(|(field, text)| (*field, text.trim().to_owned()));
    let mut words: Vec<_> = found
        .into_iter()
        .map(|(_, field, text)| (field, text))
        .chain(whole)
        .collect();
    words.dedup();
    words
}

/// 尽量保留原文的大小写。
fn original(text: &str, word: &str) -> String {
    text.char_indices()
        .filter_map(|(start, _)| text.get(start..start + word.len()))
        .find(|slice| slice.to_lowercase() == word)
        .unwrap_or(word)
        .to_owned()
}

/// 单独使用这条规则，是否会违背任何示例或已确认的归类。
fn contradicts(rule: &Rule, index: &Index, records: &Records) -> bool {
    let rules = RuleSet::from_iter([rule.clone()]);
    let matcher = rules.matcher();
    let wrong = |judgment: Judgment, outcome: &Outcome| {
        judgment
            .target()
            .is_some_and(|target| *outcome != Outcome::Target(target.to_owned()))
    };
    records
        .examples
        .iter()
        .any(|example| wrong(rules.judge_example(example), &example.outcome))
        || index.notes.iter().any(|(path, note)| {
            records
                .outcome(path)
                .is_some_and(|outcome| wrong(matcher.judge(path, note), outcome))
        })
}
