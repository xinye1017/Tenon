//! 归类判断的边界。服务只能从候选类别中选择，回答通过校验后才成为建议。

use std::{collections::BTreeMap, ops::Range, path::Path};

use super::{Field, Judgment, Note, RuleSet, Scope, rules::Matcher, store::digest};
use crate::anchor::Revision;

/// 一处允许使用的原文。文件名没有正文位置。
pub type Value = (Field, String, Option<Range<usize>>);

/// 判断所依据的版本。任何一项改变，旧回答就失效。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Basis {
    pub scope: u64,
    pub rules: String,
    pub note: Revision,
}

/// 对一篇笔记的提问。不含路径与正文。
#[derive(Debug, Clone, PartialEq)]
pub struct Inquiry<'a> {
    pub basis: Basis,
    pub values: Vec<Value>,
    /// 允许选择的类别编号。
    pub candidates: &'a [String],
}

#[derive(Debug, Clone, PartialEq)]
pub struct Reply {
    pub basis: Basis,
    pub judgment: Judgment,
    /// 各类别的概率。服务不提供时为空，不得自行估计。
    pub probabilities: BTreeMap<String, f64>,
}

/// 可以替换的判断服务。不接触文件与移动。
pub trait DecisionProvider {
    /// 用于记录的服务与模型标识。
    fn id(&self) -> &str;
    fn decide(&self, inquiry: &Inquiry) -> Result<Reply, String>;
}

/// 回答不能采用的原因。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    Failed(String),
    Stale,
    OutsideCandidates,
    Unsupported,
    InvalidProbability,
}

impl Refusal {
    pub fn message(&self) -> String {
        match self {
            Self::Failed(reason) => format!("没有得到回答：{reason}"),
            Self::Stale => "范围、规则或笔记已变化".into(),
            Self::OutsideCandidates => "回答的类别不在候选中".into(),
            Self::Unsupported => "回答没有可核对的依据".into(),
            Self::InvalidProbability => "回答的概率无效".into(),
        }
    }
}

impl<'a> Inquiry<'a> {
    /// 笔记不在授权范围内时返回 `None`。
    pub fn new(
        scope: &Scope,
        rules: &str,
        path: &Path,
        note: &Note,
        candidates: &'a [String],
    ) -> Option<Self> {
        scope.allows(path).then(|| Self {
            basis: Basis {
                scope: scope.revision,
                rules: rules.to_owned(),
                note: note.revision,
            },
            values: values(path, note),
            candidates,
        })
    }

    /// 向服务提问并校验回答。
    pub fn ask(&self, provider: &dyn DecisionProvider) -> Result<Reply, Refusal> {
        let reply = provider.decide(self).map_err(Refusal::Failed)?;
        self.check(&reply)?;
        Ok(reply)
    }

    /// 等待回答期间内容可能改变，因此应当用当前内容重新建立的提问来校验。
    pub fn check(&self, reply: &Reply) -> Result<(), Refusal> {
        if reply.basis != self.basis {
            return Err(Refusal::Stale);
        }
        let evidence = reply.judgment.evidence();
        let named = reply.judgment.target().into_iter();
        if named
            .chain(evidence.iter().map(|item| item.target.as_str()))
            .chain(reply.probabilities.keys().map(String::as_str))
            .any(|target| !self.candidates.iter().any(|known| known == target))
        {
            return Err(Refusal::OutsideCandidates);
        }
        let quoted = evidence.iter().all(|item| {
            self.values.iter().any(|(field, text, range)| {
                *field == item.field && *text == item.text && *range == item.range
            })
        });
        let supported = match &reply.judgment {
            Judgment::Suggest { target, evidence } => {
                !evidence.is_empty() && evidence.iter().all(|item| item.target == *target)
            }
            Judgment::Conflict(evidence) => !evidence.is_empty(),
            Judgment::Unknown => true,
        };
        if !quoted || !supported {
            return Err(Refusal::Unsupported);
        }
        if !is_distribution(&reply.probabilities, self.candidates.len())
            || reply.probability().is_some_and(|chosen| {
                reply
                    .probabilities
                    .values()
                    .any(|probability| *probability > chosen)
            })
        {
            return Err(Refusal::InvalidProbability);
        }
        Ok(())
    }
}

impl Reply {
    /// 所建议类别的概率；服务没有提供时为 `None`。
    pub fn probability(&self) -> Option<f64> {
        self.probabilities.get(self.judgment.target()?).copied()
    }
}

/// 没有概率，或每个候选各有一个概率且合计约为 1。
fn is_distribution(probabilities: &BTreeMap<String, f64>, candidates: usize) -> bool {
    probabilities.is_empty()
        || probabilities.len() == candidates
            && probabilities
                .values()
                .all(|probability| (0. ..=1.).contains(probability))
            && (probabilities.values().sum::<f64>() - 1.).abs() < 0.02
}

/// 现有的本地规则。没有概率，也不发送任何内容。
pub struct LocalRules<'a> {
    matcher: Matcher<'a>,
    version: String,
}

impl<'a> LocalRules<'a> {
    pub fn new(rules: &'a RuleSet) -> Self {
        Self {
            matcher: rules.matcher(),
            version: version(rules),
        }
    }
}

impl DecisionProvider for LocalRules<'_> {
    fn id(&self) -> &str {
        "local-rules"
    }

    fn decide(&self, inquiry: &Inquiry) -> Result<Reply, String> {
        Ok(Reply {
            basis: Basis {
                rules: self.version.clone(),
                ..inquiry.basis.clone()
            },
            judgment: self.matcher.judge_values(&inquiry.values),
            probabilities: BTreeMap::new(),
        })
    }
}

/// 规则内容的摘要。回退到旧版本后，与旧版本相同。
pub fn version(rules: &RuleSet) -> String {
    digest(&format!("{rules:?}"), 8)
}

/// 笔记中允许用于判断的内容。
pub(super) fn values(path: &Path, note: &Note) -> Vec<Value> {
    let mentions = |field, mentions: &[super::index::Mention]| {
        mentions
            .iter()
            .map(|item| (field, item.text.clone(), Some(item.range.clone())))
            .collect::<Vec<_>>()
    };
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    let mut values = vec![(Field::Filename, name.into_owned(), None)];
    values.extend(mentions(Field::Heading, &note.headings));
    values.extend(mentions(Field::Tag, &note.tags));
    values
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::organize::Evidence;

    /// 只用于检验校验逻辑，不代表任何真实服务。
    struct Fixed(Result<Reply, String>);

    impl DecisionProvider for Fixed {
        fn id(&self) -> &str {
            "test"
        }

        fn decide(&self, _: &Inquiry) -> Result<Reply, String> {
            self.0.clone()
        }
    }

    fn evidence(target: &str, text: &str) -> Evidence {
        Evidence {
            rule: String::new(),
            target: target.into(),
            field: Field::Heading,
            text: text.into(),
            range: Some(0..6),
        }
    }

    #[test]
    fn replies_outside_the_boundary_are_refused() {
        let candidates = ["algo".to_owned(), "net".to_owned()];
        let inquiry = Inquiry {
            basis: Basis {
                scope: 1,
                rules: "r".into(),
                note: Revision::of("正文"),
            },
            values: vec![(Field::Heading, "窗口".into(), Some(0..6))],
            candidates: &candidates,
        };
        let suggest = |target: &str, quoted: &str| Judgment::Suggest {
            target: target.into(),
            evidence: vec![evidence(target, quoted)],
        };
        let reply = |judgment, probabilities: &[(&str, f64)]| Reply {
            basis: inquiry.basis.clone(),
            judgment,
            probabilities: probabilities
                .iter()
                .map(|(target, value)| ((*target).to_owned(), *value))
                .collect(),
        };
        let ask = |reply: Reply| {
            inquiry
                .ask(&Fixed(Ok(reply)))
                .map(|reply| reply.probability())
        };

        assert_eq!(ask(reply(suggest("net", "窗口"), &[])), Ok(None));
        let sure = [("net", 0.9), ("algo", 0.1)];
        assert_eq!(ask(reply(suggest("net", "窗口"), &sure)), Ok(Some(0.9)));
        assert_eq!(ask(reply(Judgment::Unknown, &sure)), Ok(None));

        for path in ["other", "../net", "C:\net"] {
            assert_eq!(
                ask(reply(suggest(path, "窗口"), &[])),
                Err(Refusal::OutsideCandidates)
            );
        }
        let unquoted = Judgment::Suggest {
            target: "net".into(),
            evidence: Vec::new(),
        };
        let misattributed = Judgment::Suggest {
            target: "net".into(),
            evidence: vec![evidence("algo", "窗口")],
        };
        for judgment in [suggest("net", "没有这句"), unquoted, misattributed] {
            assert_eq!(ask(reply(judgment, &[])), Err(Refusal::Unsupported));
        }
        for probabilities in [
            &[("net", f64::NAN), ("algo", 0.1)][..],
            &[("net", 0.9)],
            &[("net", 0.9), ("algo", 0.9)],
            &[("net", 0.1), ("algo", 0.9)],
        ] {
            assert_eq!(
                ask(reply(suggest("net", "窗口"), probabilities)),
                Err(Refusal::InvalidProbability)
            );
        }
        for basis in [
            Basis {
                scope: 2,
                ..inquiry.basis.clone()
            },
            Basis {
                rules: "旧".into(),
                ..inquiry.basis.clone()
            },
            Basis {
                note: Revision::of("改过"),
                ..inquiry.basis.clone()
            },
        ] {
            let stale = Reply {
                basis,
                ..reply(suggest("net", "窗口"), &[])
            };
            assert_eq!(ask(stale), Err(Refusal::Stale));
        }
        assert!(matches!(
            inquiry.ask(&Fixed(Err("超时".into()))),
            Err(Refusal::Failed(_))
        ));
    }
}
