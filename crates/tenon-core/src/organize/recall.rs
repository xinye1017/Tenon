//! 类别较多时，先在本机选出少量候选，再交给判断服务。只比较文字，不发送任何内容。

use std::collections::{BTreeSet, HashMap, HashSet};

use serde::Serialize;

use super::{Outcome, Records, RuleSet, Scope, decide::Value};

/// 一次判断最多使用的候选类别。
pub const MAX_CANDIDATES: usize = 20;

/// 各类别的用词：名称、指向它的规则，以及允许学习的示例。
pub struct Recall<'a> {
    rules: &'a RuleSet,
    categories: Vec<(String, HashSet<String>)>,
    /// 各用词出现在几个类别中；越少见越能区分。
    spread: HashMap<String, usize>,
}

/// 正确类别是否在候选中，与分类是否正确分开统计。
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Coverage {
    /// 有正确类别的用例数。
    pub total: usize,
    pub found: usize,
    /// 各次给出的候选数之和。
    pub offered: usize,
    pub categories: usize,
    /// 有线索时最多的候选数。不少于 `categories` 时没有筛选。
    pub limit: usize,
}

impl Coverage {
    pub fn rate(&self) -> Option<f64> {
        (self.total > 0).then(|| self.found as f64 / self.total as f64)
    }

    pub fn add(&mut self, candidates: &[String], target: &str) {
        self.total += 1;
        self.offered += candidates.len();
        self.found += usize::from(candidates.iter().any(|candidate| candidate == target));
    }
}

impl<'a> Recall<'a> {
    pub fn new(scope: &Scope, rules: &'a RuleSet, records: &Records) -> Self {
        let examples = records.examples.iter().filter_map(|example| {
            let Outcome::Target(target) = &example.outcome else {
                return None;
            };
            let texts = example.snippets.iter().map(|(_, text)| text.as_str());
            Some((target.as_str(), texts.collect()))
        });
        Self::from_parts(
            scope
                .targets
                .iter()
                .map(|target| (target.id.as_str(), target.name.as_str())),
            rules,
            examples,
        )
    }

    pub(super) fn from_parts<'b>(
        targets: impl IntoIterator<Item = (&'b str, &'b str)>,
        rules: &'a RuleSet,
        examples: impl IntoIterator<Item = (&'b str, Vec<&'b str>)>,
    ) -> Self {
        let mut categories: Vec<_> = targets
            .into_iter()
            .map(|(id, name)| (id.to_owned(), terms(name)))
            .collect();
        let mut learn = |target: &str, text: &str| {
            if let Some((_, known)) = categories.iter_mut().find(|(id, _)| id == target) {
                known.extend(terms(text));
            }
        };
        for rule in &rules.rules {
            for word in &rule.all {
                learn(&rule.target, word);
            }
        }
        for (target, texts) in examples {
            for text in texts {
                learn(target, text);
            }
        }
        let mut spread = HashMap::new();
        for term in categories.iter().flat_map(|(_, known)| known) {
            *spread.entry(term.clone()).or_default() += 1;
        }
        Self {
            rules,
            categories,
            spread,
        }
    }

    pub fn len(&self) -> usize {
        self.categories.len()
    }

    pub fn is_empty(&self) -> bool {
        self.categories.is_empty()
    }

    /// 最多 `limit` 个候选，按相近程度排列。类别不多，或没有任何线索时，全部作为候选。
    pub fn candidates(&self, values: &[Value], limit: usize) -> Vec<String> {
        let all = || self.categories.iter().map(|(id, _)| id.clone()).collect();
        if self.categories.len() <= limit {
            return all();
        }
        let judgment = self.rules.matcher().judge_values(values);
        // 规则已经命中的类别不能被筛掉。
        let ruled: BTreeSet<_> = judgment
            .evidence()
            .iter()
            .map(|item| item.target.as_str())
            .collect();
        let words: BTreeSet<_> = values.iter().flat_map(|(_, text, _)| terms(text)).collect();
        let total = self.categories.len() as f64;
        let mut ranked: Vec<_> = self
            .categories
            .iter()
            .map(|(id, known)| {
                let score: f64 = words
                    .iter()
                    .filter(|word| known.contains(*word))
                    .map(|word| (1. + total / self.spread[word] as f64).ln())
                    .sum();
                (ruled.contains(id.as_str()), score, id)
            })
            .collect();
        // 没有共同用词时，截断只会随意丢掉类别。
        if ranked
            .iter()
            .all(|(ruled, score, _)| !ruled && *score == 0.)
        {
            return all();
        }
        // 稳定排序：同分时保持类别原有的顺序。
        ranked.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.total_cmp(&a.1)));
        ranked
            .into_iter()
            .take(limit)
            .map(|(_, _, id)| id.clone())
            .collect()
    }
}

/// 英文与数字按词切分，其他文字取相邻两字。
fn terms(text: &str) -> HashSet<String> {
    let mut terms = HashSet::new();
    let text = text.to_lowercase();
    for run in text.split(|character: char| !character.is_alphanumeric()) {
        let characters: Vec<_> = run.chars().collect();
        for part in characters.chunk_by(|a, b| a.is_ascii() == b.is_ascii()) {
            if part[0].is_ascii() || part.len() == 1 {
                terms.insert(part.iter().collect());
            } else {
                terms.extend(part.windows(2).map(|pair| pair.iter().collect()));
            }
        }
    }
    terms
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::organize::Field;

    fn heading(text: &str) -> Vec<Value> {
        vec![(Field::Heading, text.into(), None)]
    }

    #[test]
    fn close_categories_come_first_and_ruled_ones_stay() {
        let targets = [
            ("a", "随笔"),
            ("b", "Rust 语言"),
            ("c", "数据库"),
            ("d", "旅行"),
        ];
        let rules = RuleSet::parse(
            r#"{"version": 1, "rules": [{"id": "r", "field": "heading", "all": ["窗口"], "target": "d"}]}"#,
        )
        .unwrap();
        let examples = [("a", vec!["事务的隔离级别"])];
        let recall = Recall::from_parts(targets, &rules, examples);
        assert_eq!(recall.candidates(&heading("任意"), 4), ["a", "b", "c", "d"]);
        assert_eq!(recall.candidates(&heading("RUST 的数据库"), 2), ["c", "b"]);
        assert_eq!(recall.candidates(&heading("隔离级别"), 1), ["a"]);
        assert_eq!(recall.candidates(&heading("数据库窗口"), 1), ["d"]);
        assert_eq!(recall.candidates(&heading("？"), 2), ["a", "b", "c", "d"]);

        let mut coverage = Coverage::default();
        assert_eq!(coverage.rate(), None);
        coverage.add(&recall.candidates(&heading("隔离级别"), 1), "a");
        coverage.add(&recall.candidates(&heading("隔离级别"), 1), "c");
        assert_eq!(coverage.rate(), Some(0.5));
    }
}
