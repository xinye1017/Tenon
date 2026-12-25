use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use super::{
    Index, Note, Scope,
    decide::{Inquiry, LocalRules, Value, values, version},
};
use crate::anchor::Revision;

const VERSION: u64 = 1;
pub const MAX_RULES: usize = 128;
const MAX_WORD: usize = 80;

/// 一组本地规则。顺序不影响结果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuleSet {
    version: u64,
    pub rules: Vec<Rule>,
}

impl Default for RuleSet {
    fn default() -> Self {
        Self {
            version: VERSION,
            rules: Vec::new(),
        }
    }
}

/// 同一个候选值包含 `all` 的全部词，且不含 `exclude` 的任何词时命中。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    pub id: String,
    pub field: Field,
    pub all: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exclude: Vec<String>,
    pub target: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Field {
    /// 去掉最终扩展名的文件名。
    Filename,
    Heading,
    Tag,
}

impl Field {
    pub fn name(self) -> &'static str {
        match self {
            Self::Filename => "文件名",
            Self::Heading => "标题",
            Self::Tag => "标签",
        }
    }
}

/// 笔记中命中规则的一处原文。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Evidence {
    pub rule: String,
    pub target: String,
    pub field: Field,
    pub text: String,
    /// 文件名没有正文位置。
    pub range: Option<Range<usize>>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Judgment {
    /// 命中的规则都指向同一个目标。
    Suggest {
        target: String,
        evidence: Vec<Evidence>,
    },
    /// 命中的规则指向不同目标，由用户判断。
    Conflict(Vec<Evidence>),
    #[default]
    Unknown,
}

impl Judgment {
    pub fn target(&self) -> Option<&str> {
        match self {
            Self::Suggest { target, .. } => Some(target),
            _ => None,
        }
    }

    pub fn evidence(&self) -> &[Evidence] {
        match self {
            Self::Suggest { evidence, .. } | Self::Conflict(evidence) => evidence,
            Self::Unknown => &[],
        }
    }
}

impl FromIterator<Rule> for RuleSet {
    fn from_iter<T: IntoIterator<Item = Rule>>(rules: T) -> Self {
        Self {
            rules: rules.into_iter().collect(),
            ..Self::default()
        }
    }
}

pub(super) fn normalize(text: &str) -> String {
    text.trim().to_lowercase()
}

impl RuleSet {
    /// 解析并检查结构；目标是否存在由 [`Self::check_targets`] 检查。
    pub fn parse(source: &str) -> Result<Self, String> {
        let set: Self = serde_json::from_str(source).map_err(|error| error.to_string())?;
        set.check()?;
        Ok(set)
    }

    pub fn check(&self) -> Result<(), String> {
        if self.version != VERSION {
            return Err(format!("不支持版本 {}", self.version));
        }
        if self.rules.len() > MAX_RULES {
            return Err(format!("规则超过 {MAX_RULES} 条"));
        }
        let mut ids = BTreeSet::new();
        for rule in &self.rules {
            if rule.id.trim().is_empty() || rule.id.chars().count() > MAX_WORD {
                return Err(format!("规则 ID 须为 1–{MAX_WORD} 个字符"));
            }
            if !ids.insert(&rule.id) {
                return Err(format!("规则 ID {} 重复", rule.id));
            }
            rule.check()
                .map_err(|message| format!("规则 {}：{message}", rule.id))?;
        }
        Ok(())
    }

    /// 目标只能取自用户已选择的文件夹。
    pub fn check_targets<'a>(
        &self,
        targets: impl IntoIterator<Item = &'a str>,
    ) -> Result<(), String> {
        let known: BTreeSet<_> = targets.into_iter().collect();
        match self
            .rules
            .iter()
            .find(|rule| !known.contains(rule.target.as_str()))
        {
            Some(rule) => Err(format!("规则 {}：目标 {} 不可用", rule.id, rule.target)),
            None => Ok(()),
        }
    }

    pub fn matcher(&self) -> Matcher<'_> {
        let words = |words: &[String]| words.iter().map(|word| normalize(word)).collect();
        Matcher(
            self.rules
                .iter()
                .map(|rule| (rule, words(&rule.all), words(&rule.exclude)))
                .collect(),
        )
    }
}

impl Rule {
    fn check(&self) -> Result<(), String> {
        if !(1..=3).contains(&self.all.len()) {
            return Err("all 须有 1–3 个词".into());
        }
        if self.exclude.len() > 2 {
            return Err("exclude 最多 2 个词".into());
        }
        let mut words = BTreeSet::new();
        for word in self.all.iter().chain(&self.exclude) {
            let word = normalize(word);
            if word.is_empty() || word.chars().count() > MAX_WORD {
                return Err(format!("每个词须为 1–{MAX_WORD} 个字符"));
            }
            if !words.insert(word) {
                return Err("词重复，或同时要求包含与排除".into());
            }
        }
        // 必须包含的词里已有要排除的词，规则永远不会命中。
        let contradicts = self.exclude.iter().any(|closed| {
            let closed = normalize(closed);
            self.all
                .iter()
                .any(|word| normalize(word).contains(&closed))
        });
        if contradicts {
            return Err("all 与 exclude 互相矛盾".into());
        }
        Ok(())
    }

    /// 一句话说明，例如“标题包含『ACK』时，建议归入计算机网络”。
    pub fn describe(&self, target: &str) -> String {
        let quote = |words: &[String], joint: &str| {
            words
                .iter()
                .map(|word| format!("『{}』", word.trim()))
                .collect::<Vec<_>>()
                .join(joint)
        };
        let field = self.field.name();
        let both = if self.all.len() > 1 { "同时" } else { "" };
        let mut text = format!("{field}{both}包含{}", quote(&self.all, "和"));
        if !self.exclude.is_empty() {
            text += &format!("，且不含{}", quote(&self.exclude, "或"));
        }
        format!("{text}时，建议归入{target}")
    }
}

/// 已统一大小写的规则。
pub struct Matcher<'a>(Vec<(&'a Rule, Vec<String>, Vec<String>)>);

impl Matcher<'_> {
    pub fn judge(&self, path: &Path, note: &Note) -> Judgment {
        self.judge_values(&values(path, note))
    }

    /// 每个值单独检验，不跨多个标题或标签凑条件。
    pub fn judge_values(&self, values: &[Value]) -> Judgment {
        let mut evidence = Vec::new();
        for (field, text, range) in values {
            let value = normalize(text);
            for (rule, all, exclude) in &self.0 {
                if rule.field == *field
                    && all.iter().all(|word| value.contains(word))
                    && !exclude.iter().any(|word| value.contains(word))
                {
                    evidence.push(Evidence {
                        rule: rule.id.clone(),
                        target: rule.target.clone(),
                        field: *field,
                        text: text.clone(),
                        range: range.clone(),
                    });
                }
            }
        }
        // 与规则和原文的书写顺序无关。
        evidence.sort_by(|a, b| {
            let key = |item: &Evidence| (item.rule.clone(), item.range.as_ref().map(|r| r.start));
            key(a).cmp(&key(b))
        });
        let targets: BTreeSet<_> = evidence.iter().map(|item| item.target.as_str()).collect();
        match targets.len() {
            0 => Judgment::Unknown,
            1 => Judgment::Suggest {
                target: evidence[0].target.clone(),
                evidence,
            },
            _ => Judgment::Conflict(evidence),
        }
    }
}

/// 全部笔记的判断。规则与目标不变时，只重算内容改变的笔记。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Judgments {
    rules: RuleSet,
    notes: BTreeMap<PathBuf, (Revision, Judgment)>,
}

impl Judgments {
    /// 指向已移除目标的规则不起作用。返回重新判断的篇数。
    pub fn refresh(&mut self, index: &Index, rules: &RuleSet, scope: &Scope) -> usize {
        let mut rules = rules.clone();
        rules
            .rules
            .retain(|rule| scope.target(&rule.target).is_some());
        if rules != self.rules {
            self.notes.clear();
        }
        let candidates = candidates(scope);
        let (provider, version) = (LocalRules::new(&rules), version(&rules));
        let mut previous = std::mem::take(&mut self.notes);
        let mut judged = 0;
        for (path, note) in &index.notes {
            let known = previous
                .remove(path)
                .filter(|(revision, _)| *revision == note.revision);
            let entry = known.unwrap_or_else(|| {
                judged += 1;
                let inquiry = Inquiry::new(scope, &version, path, note, &candidates);
                (note.revision, judge(inquiry, &provider))
            });
            self.notes.insert(path.clone(), entry);
        }
        drop(provider);
        self.rules = rules;
        judged
    }

    /// 按上次的规则重新判断一篇笔记；笔记已不在索引中时移除。
    pub fn update(&mut self, index: &Index, scope: &Scope, path: &Path) {
        let Some(note) = index.notes.get(path) else {
            self.notes.remove(path);
            return;
        };
        let known = self.notes.get(path);
        if known.is_none_or(|(revision, _)| *revision != note.revision) {
            let (candidates, version) = (candidates(scope), version(&self.rules));
            let inquiry = Inquiry::new(scope, &version, path, note, &candidates);
            let judgment = judge(inquiry, &LocalRules::new(&self.rules));
            self.notes
                .insert(path.to_owned(), (note.revision, judgment));
        }
    }

    pub fn get(&self, path: &Path) -> &Judgment {
        const UNKNOWN: &Judgment = &Judgment::Unknown;
        self.notes
            .get(path)
            .map_or(UNKNOWN, |(_, judgment)| judgment)
    }
}

fn candidates(scope: &Scope) -> Vec<String> {
    scope
        .targets
        .iter()
        .map(|target| target.id.clone())
        .collect()
}

/// 范围之外的笔记与未通过校验的回答都保持待判断。
fn judge(inquiry: Option<Inquiry>, provider: &LocalRules) -> Judgment {
    inquiry
        .and_then(|inquiry| inquiry.ask(provider).ok())
        .map_or(Judgment::Unknown, |reply| reply.judgment)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heading(rules: &str, headings: &[&str]) -> Judgment {
        let set = RuleSet::parse(rules).unwrap();
        let values: Vec<_> = headings
            .iter()
            .map(|text| (Field::Heading, (*text).to_owned(), None))
            .collect();
        set.matcher().judge_values(&values)
    }

    const COMBINED: &str = r#"{"version": 1, "rules": [
        {"id": "r4", "field": "heading", "all": ["滑动窗口", "TCP"], "exclude": ["题解"], "target": "net"},
        {"id": "r5", "field": "tag", "all": ["计算机网络"], "target": "net"}
    ]}"#;

    #[test]
    fn conditions_apply_to_a_single_value() {
        assert_eq!(heading(COMBINED, &["tcp 滑动窗口"]).target(), Some("net"));
        assert_eq!(heading(COMBINED, &["TCP 滑动窗口题解"]), Judgment::Unknown);
        assert_eq!(heading(COMBINED, &["TCP", "滑动窗口"]), Judgment::Unknown);
        // 标签规则不匹配标题。
        assert_eq!(heading(COMBINED, &["计算机网络"]), Judgment::Unknown);
    }

    #[test]
    fn invalid_rules_are_refused() {
        let rule = |fields: &str| format!(r#"{{"version": 1, "rules": [{{{fields}}}]}}"#);
        let long = "长".repeat(81);
        for source in [
            r#"{"version": 2, "rules": []}"#.to_owned(),
            r#"{"version": 1, "rules": [], "extra": 1}"#.to_owned(),
            rule(r#""id": "a", "field": "body", "all": ["x"], "target": "t""#),
            rule(r#""id": "a", "field": "heading", "all": [], "target": "t""#),
            rule(r#""id": "a", "field": "heading", "all": [" "], "target": "t""#),
            rule(r#""id": "a", "field": "heading", "all": ["A", "a "], "target": "t""#),
            rule(
                r#""id": "a", "field": "heading", "all": ["ab"], "exclude": ["B"], "target": "t""#,
            ),
            rule(r#""id": "a", "id": "b", "field": "heading", "all": ["x"], "target": "t""#),
            rule(&format!(
                r#""id": "a", "field": "heading", "all": ["{long}"], "target": "t""#
            )),
            rule(
                r#""id": "a", "field": "heading", "all": ["x"], "target": "t"}, {"id": "a", "field": "heading", "all": ["y"], "target": "t""#,
            ),
        ] {
            assert!(RuleSet::parse(&source).is_err(), "{source}");
        }
        let set = RuleSet::parse(COMBINED).unwrap();
        assert!(set.check_targets(["net"]).is_ok());
        assert!(set.check_targets(["算法"]).is_err());
    }
}
