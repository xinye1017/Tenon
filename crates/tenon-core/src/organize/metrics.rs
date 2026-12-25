//! 用留出的笔记回测判断服务，并为提供概率的服务选定阈值。

use std::time::{Duration, Instant};

use serde::Serialize;

use super::{
    Coverage, DecisionProvider, Field, Index, Inquiry, Outcome, Recall, Records,
    decide::{Basis, Value, values},
    recall::MAX_CANDIDATES,
};
use crate::anchor::Revision;

/// 高置信建议至少要达到的正确率。
const GOAL: f64 = 0.95;
/// 选定与报告阈值时，各自至少需要的样本数。
const MIN_SAMPLES: usize = 20;

/// 一篇留出的笔记。`target` 为 `None` 表示不应归入任何类别。
#[derive(Debug, Clone)]
pub struct Sample {
    pub note: Revision,
    pub values: Vec<Value>,
    pub target: Option<String>,
}

/// 比率没有样本时为 `None`，不以 0 代替。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Metrics {
    pub provider: String,
    pub rules: String,
    pub fields: Vec<Field>,
    pub environment: String,
    pub total: usize,
    pub suggested: usize,
    pub correct: usize,
    pub wrong: usize,
    /// 没有建议，需要由用户判断的篇数。
    pub asked: usize,
    /// 归类正确，以及应当弃权且弃权的比例。
    pub accuracy: Option<f64>,
    pub precision: Option<f64>,
    pub coverage: Option<f64>,
    pub abstention: Option<f64>,
    pub misfiled: Option<f64>,
    pub recall: Coverage,
    /// 平均每篇的判断耗时，不含召回。
    pub latency_us: Option<f64>,
    /// 美元。服务没有报告用量时为 `None`。
    pub cost: Option<f64>,
    /// 只有服务提供概率且样本足够时才有。
    pub calibration: Option<Calibration>,
}

/// 阈值在一半样本上选定，正确率在另一半上报告。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Calibration {
    pub threshold: f64,
    pub samples: usize,
    /// 报告用的一半中达到阈值的篇数。
    pub confident: usize,
    pub precision: Option<f64>,
}

impl Calibration {
    /// `samples` 是各条建议的概率与是否正确，顺序须与结果无关。
    pub fn new(samples: &[(f64, bool)]) -> Option<Self> {
        let half = |parity| {
            samples
                .iter()
                .copied()
                .skip(parity)
                .step_by(2)
                .collect::<Vec<_>>()
        };
        let (mut chosen, reported) = (half(0), half(1));
        if chosen.len() < MIN_SAMPLES || reported.len() < MIN_SAMPLES {
            return None;
        }
        chosen.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut correct = 0;
        let mut threshold = None;
        for (index, (probability, right)) in chosen.iter().enumerate() {
            correct += usize::from(*right);
            // 概率相同的样本一起计入。
            let last = chosen
                .get(index + 1)
                .is_none_or(|(next, _)| next < probability);
            if last && index + 1 >= MIN_SAMPLES / 2 && correct as f64 >= GOAL * (index + 1) as f64 {
                threshold = Some(*probability);
            }
        }
        let threshold = threshold?;
        let confident: Vec<_> = reported
            .iter()
            .filter(|(probability, _)| *probability >= threshold)
            .collect();
        let correct = confident.iter().filter(|(_, right)| *right).count();
        Some(Self {
            threshold,
            samples: samples.len(),
            confident: confident.len(),
            precision: ratio(correct, confident.len()),
        })
    }
}

/// 从用户的记录中取出留出的笔记。
pub fn samples(index: &Index, records: &Records) -> Vec<Sample> {
    records
        .holdout(index)
        .filter_map(|path| {
            let note = index.notes.get(path)?;
            Some(Sample {
                note: note.revision,
                values: values(path, note),
                target: match records.outcome(path)? {
                    Outcome::Target(target) => Some(target.clone()),
                    Outcome::Keep => None,
                },
            })
        })
        .collect()
}

/// `scope` 与 `rules` 是当前版本；`cost` 是服务报告的费用。
pub fn measure(
    provider: &dyn DecisionProvider,
    (scope, rules): (u64, &str),
    recall: &Recall,
    samples: &[Sample],
    cost: Option<f64>,
) -> Metrics {
    let mut coverage = Coverage {
        categories: recall.len(),
        limit: MAX_CANDIDATES,
        ..Coverage::default()
    };
    let (mut suggested, mut correct, mut abstained) = (0, 0, 0);
    let mut spent = Duration::ZERO;
    let mut graded = Vec::new();
    for sample in samples {
        let candidates = recall.candidates(&sample.values, MAX_CANDIDATES);
        if let Some(target) = &sample.target {
            coverage.add(&candidates, target);
        }
        let inquiry = Inquiry {
            basis: Basis {
                scope,
                rules: rules.to_owned(),
                note: sample.note,
            },
            values: sample.values.clone(),
            candidates: &candidates,
        };
        let start = Instant::now();
        let reply = inquiry.ask(provider).ok();
        spent += start.elapsed();
        let answer = reply.as_ref().and_then(|reply| reply.judgment.target());
        if let Some(answer) = answer {
            let right = sample.target.as_deref() == Some(answer);
            suggested += 1;
            correct += usize::from(right);
            let probability = reply.as_ref().and_then(|reply| reply.probability());
            graded.extend(probability.map(|probability| (sample.note, probability, right)));
        } else {
            abstained += usize::from(sample.target.is_none());
        }
    }
    // 按内容摘要排列，分组与文件名和回答都无关。
    graded.sort_by_key(|(note, ..)| String::from(*note));
    let graded: Vec<_> = graded
        .into_iter()
        .map(|(_, probability, right)| (probability, right))
        .collect();
    let total = samples.len();
    let wrong = suggested - correct;
    Metrics {
        provider: provider.id().to_owned(),
        rules: rules.to_owned(),
        fields: vec![Field::Filename, Field::Heading, Field::Tag],
        environment: format!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
        total,
        suggested,
        correct,
        wrong,
        asked: total - suggested,
        accuracy: ratio(correct + abstained, total),
        precision: ratio(correct, suggested),
        coverage: ratio(suggested, total),
        abstention: ratio(total - suggested, total),
        misfiled: ratio(wrong, total),
        recall: coverage,
        latency_us: (total > 0).then(|| spent.as_secs_f64() * 1e6 / total as f64),
        cost,
        calibration: Calibration::new(&graded),
    }
}

fn ratio(count: usize, total: usize) -> Option<f64> {
    (total > 0).then(|| count as f64 / total as f64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::organize::{LocalRules, RuleSet, decide};

    #[test]
    fn thresholds_need_enough_samples_and_a_separate_half() {
        assert_eq!(Calibration::new(&[(0.99, true); 39]), None);
        // 高于 0.9 的全对，其余全错。
        let samples: Vec<_> = (0..80)
            .map(|index| {
                let sure = index % 4 < 2;
                (if sure { 0.95 } else { 0.6 }, sure)
            })
            .collect();
        let calibration = Calibration::new(&samples).unwrap();
        assert_eq!(calibration.threshold, 0.95);
        assert_eq!(
            (calibration.confident, calibration.precision),
            (20, Some(1.))
        );
        // 报告的一半不参与选定，因此会如实显示较差的结果。
        let shifted: Vec<_> = (0..80).map(|index| (0.9, index % 2 == 0)).collect();
        assert_eq!(Calibration::new(&shifted).unwrap().precision, Some(0.));
        // 自称很有把握但经常出错的服务得不到阈值。
        let overconfident: Vec<_> = (0..80).map(|index| (0.99, index % 4 < 2)).collect();
        assert_eq!(Calibration::new(&overconfident), None);
    }

    #[test]
    fn metrics_without_data_stay_empty() {
        let rules = RuleSet::parse(
            r#"{"version": 1, "rules": [{"id": "r", "field": "heading", "all": ["窗口"], "target": "net"}]}"#,
        )
        .unwrap();
        let recall = Recall::from_parts([("net", "网络"), ("algo", "算法")], &rules, []);
        let version = decide::version(&rules);
        let run = |samples: &[Sample]| {
            let provider = LocalRules::new(&rules);
            measure(&provider, (1, &version), &recall, samples, Some(0.))
        };
        let empty = run(&[]);
        assert_eq!(
            (empty.accuracy, empty.precision, empty.latency_us),
            (None, None, None)
        );
        let sample = |heading: &str, target: Option<&str>| Sample {
            note: Revision::of(heading),
            values: vec![(Field::Heading, heading.into(), None)],
            target: target.map(str::to_owned),
        };
        let metrics = run(&[
            sample("接收窗口", Some("net")),
            sample("滑动窗口题解", Some("algo")),
            sample("子串", Some("algo")),
            sample("随手记", None),
        ]);
        assert_eq!(
            (metrics.suggested, metrics.correct, metrics.wrong),
            (2, 1, 1)
        );
        assert_eq!(metrics.accuracy, Some(0.5));
        assert_eq!(metrics.precision, Some(0.5));
        assert_eq!((metrics.asked, metrics.misfiled), (2, Some(0.25)));
        assert_eq!((metrics.recall.found, metrics.recall.total), (3, 3));
        // 本地规则没有概率，也就没有置信度。
        assert_eq!(metrics.calibration, None);
    }
}
