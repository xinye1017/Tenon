//! 用离线用例评估规则。只处理传入的内容，不读取工作区。

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use super::{
    Field, Judgment, LocalRules, Metrics, Recall, RuleSet,
    decide::{self, Value},
    metrics::{self, Sample},
    rules::normalize,
};
use crate::anchor::Revision;

const VERSION: u64 = 1;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cases {
    version: u64,
    targets: Vec<String>,
    /// 类别名称，用于选出候选；可以省略。
    #[serde(default)]
    names: BTreeMap<String, String>,
    /// 规则可以参考的示例。
    examples: Vec<Case>,
    /// 没有参与编写规则的用例。
    holdout: Vec<Case>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    id: String,
    #[serde(default)]
    filename: Option<String>,
    #[serde(default)]
    headings: Vec<String>,
    #[serde(default)]
    tags: Vec<String>,
    /// `null` 表示应当保持待判断。
    #[serde(deserialize_with = "Option::deserialize")]
    target: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Evaluation {
    pub examples: Score,
    pub holdout: Score,
    /// 只统计留出的用例。
    pub metrics: Metrics,
}

/// 只含编号与计数，不含用例内容。
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Score {
    pub total: usize,
    pub suggested: usize,
    pub correct: usize,
    pub wrong: usize,
    pub pending: usize,
    /// 应当给出建议却待判断。
    pub missed: usize,
    pub conflicts: usize,
    /// `correct / suggested`；没有建议时为 `None`。
    pub precision: Option<f64>,
    pub cases: Vec<Outcome>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Outcome {
    pub id: String,
    pub result: &'static str,
    pub target: Option<String>,
}

impl Evaluation {
    pub fn is_passed(&self) -> bool {
        self.examples.wrong == 0 && self.holdout.wrong == 0
    }
}

impl Cases {
    pub fn parse(source: &str) -> Result<Self, String> {
        let cases: Self = serde_json::from_str(source).map_err(|error| error.to_string())?;
        if cases.version != VERSION {
            return Err(format!("不支持版本 {}", cases.version));
        }
        if cases.examples.is_empty() {
            return Err("缺少示例（examples）".into());
        }
        if cases.holdout.is_empty() {
            return Err("缺少独立留出的用例（holdout）".into());
        }
        let mut ids = BTreeSet::new();
        for case in cases.examples.iter().chain(&cases.holdout) {
            if !ids.insert(&case.id) {
                return Err(format!("用例 {} 重复", case.id));
            }
            if let Some(target) = &case.target
                && !cases.targets.contains(target)
            {
                return Err(format!("用例 {}：目标不在 targets 中", case.id));
            }
        }
        let known: BTreeSet<_> = cases.examples.iter().map(Case::content).collect();
        if let Some(leaked) = cases
            .holdout
            .iter()
            .find(|case| known.contains(&case.content()))
        {
            return Err(format!("留出的用例 {} 与示例相同", leaked.id));
        }
        Ok(cases)
    }

    pub fn evaluate(&self, rules: &RuleSet) -> Result<Evaluation, String> {
        rules.check_targets(self.targets.iter().map(String::as_str))?;
        Ok(Evaluation {
            examples: score(&self.examples, rules),
            holdout: score(&self.holdout, rules),
            metrics: self.measure(rules),
        })
    }

    fn measure(&self, rules: &RuleSet) -> Metrics {
        let targets = self.targets.iter().map(|id| {
            let name = self.names.get(id).map_or("", String::as_str);
            (id.as_str(), name)
        });
        let examples = self.examples.iter().filter_map(|case| {
            let texts = case.filename.iter().chain(&case.headings).chain(&case.tags);
            Some((case.target.as_deref()?, texts.map(String::as_str).collect()))
        });
        let recall = Recall::from_parts(targets, rules, examples);
        let samples: Vec<_> = self
            .holdout
            .iter()
            .map(|case| Sample {
                note: Revision::of(&case.id),
                values: case.values(),
                target: case.target.clone(),
            })
            .collect();
        let version = decide::version(rules);
        let provider = LocalRules::new(rules);
        // 本地规则没有费用。
        metrics::measure(&provider, (0, &version), &recall, &samples, Some(0.))
    }
}

impl Case {
    fn values(&self) -> Vec<Value> {
        let of = |field, texts: &[String]| {
            texts
                .iter()
                .map(|text| (field, text.clone(), None))
                .collect::<Vec<_>>()
        };
        let mut values: Vec<_> = self
            .filename
            .iter()
            .map(|name| (Field::Filename, name.clone(), None))
            .collect();
        values.extend(of(Field::Heading, &self.headings));
        values.extend(of(Field::Tag, &self.tags));
        values
    }

    /// 标题与标签；改名的副本仍算同一篇。
    fn content(&self) -> Vec<(Field, String)> {
        let mut values: Vec<_> = self
            .values()
            .into_iter()
            .filter(|(field, ..)| {
                *field != Field::Filename || self.headings.is_empty() && self.tags.is_empty()
            })
            .map(|(field, text, _)| (field, normalize(&text)))
            .collect();
        values.sort();
        values
    }
}

fn score(cases: &[Case], rules: &RuleSet) -> Score {
    let matcher = rules.matcher();
    let mut score = Score {
        total: cases.len(),
        ..Score::default()
    };
    for case in cases {
        let judgment = matcher.judge_values(&case.values());
        let target = judgment.target().map(str::to_owned);
        let result = if target.is_some() {
            score.suggested += 1;
            if target == case.target {
                score.correct += 1;
                "correct"
            } else {
                score.wrong += 1;
                "wrong"
            }
        } else {
            score.pending += 1;
            score.conflicts += usize::from(matches!(judgment, Judgment::Conflict(_)));
            if case.target.is_some() {
                score.missed += 1;
                "missed"
            } else {
                "pending"
            }
        };
        score.cases.push(Outcome {
            id: case.id.clone(),
            result,
            target,
        });
    }
    score.precision = (score.suggested > 0).then(|| score.correct as f64 / score.suggested as f64);
    score
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(name: &str) -> String {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/organize");
        std::fs::read_to_string(path.join(name)).unwrap()
    }

    #[test]
    fn holdout_results_match_the_plan() {
        let cases = Cases::parse(&sample("cases.json")).unwrap();
        for (name, expected) in [
            ("rules-r1.json", (2, 2, 0, 3)),
            ("rules-r2.json", (3, 3, 0, 2)),
            ("rules-overreach.json", (4, 3, 1, 1)),
        ] {
            let rules = RuleSet::parse(&sample(name)).unwrap();
            let evaluation = cases.evaluate(&rules).unwrap();
            let score = &evaluation.holdout;
            let counts = (score.suggested, score.correct, score.wrong, score.pending);
            assert_eq!(counts, expected, "{name}");
            assert_eq!(evaluation.is_passed(), expected.2 == 0);
        }
        let empty = cases.evaluate(&RuleSet::default()).unwrap();
        assert_eq!(empty.holdout.precision, None);
    }

    #[test]
    fn recall_is_counted_apart_from_the_answers() {
        let many = Cases::parse(&sample("cases-many.json")).unwrap();
        let recall = many.evaluate(&RuleSet::default()).unwrap().metrics.recall;
        assert_eq!((recall.categories, recall.total), (32, 15));
        assert!(recall.found <= recall.total && recall.offered < 15 * 32);
        let few = Cases::parse(&sample("cases.json")).unwrap();
        let recall = few.evaluate(&RuleSet::default()).unwrap().metrics.recall;
        assert_eq!((recall.found, recall.total, recall.offered), (3, 3, 6));
    }

    #[test]
    fn missing_or_leaked_holdout_is_refused() {
        let cases = |holdout: &str| {
            format!(
                r#"{{"version": 1, "targets": ["a"],
                "examples": [{{"id": "T1", "filename": "甲", "headings": ["标题"], "target": "a"}}],
                "holdout": [{holdout}]}}"#
            )
        };
        let parse = |holdout: &str| Cases::parse(&cases(holdout)).map(drop);
        assert!(parse(r#"{"id": "H1", "headings": ["别的"], "target": null}"#).is_ok());
        assert!(parse("").is_err());
        assert!(
            parse(r#"{"id": "H1", "filename": "副本", "headings": ["标题 "], "target": "a"}"#)
                .is_err()
        );
        assert!(parse(r#"{"id": "T1", "headings": ["别的"], "target": "a"}"#).is_err());
        assert!(parse(r#"{"id": "H1", "headings": ["别的"], "target": "b"}"#).is_err());
        assert!(parse(r#"{"id": "H1", "headings": ["别的"]}"#).is_err());
    }
}
