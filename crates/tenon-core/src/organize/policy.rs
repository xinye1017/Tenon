use serde::{Deserialize, Serialize};

use super::{Records, RuleSet, store::digest};

/// 最多保留的历史版本。
const MAX_VERSIONS: usize = 10;

/// 现行策略。规则与分类说明各有版本，互不影响。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Policy {
    pub rules: Versions<RuleSet>,
    pub guidance: Versions<Guidance>,
    /// 启用规则时的学习示例摘要，用来提示示例是否被撤回。
    learned: Vec<String>,
}

/// 供模型分类使用的说明，以及启用它所依据的真实核对。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Guidance {
    pub text: String,
    /// 完成核对的 Provider。
    pub provider: String,
    /// 核对时各篇笔记的修订摘要。
    pub checked: String,
}

impl Guidance {
    /// 按句比较：移除的句子，以及新增的句子。
    pub fn changes<'a>(&'a self, text: &'a str) -> (Vec<&'a str>, Vec<&'a str>) {
        let sentences = |text: &'a str| -> Vec<&'a str> {
            text.split_inclusive(['\n', '。', '；', '！', '？'])
                .map(str::trim)
                .filter(|sentence| !sentence.is_empty())
                .collect()
        };
        let (before, after) = (sentences(&self.text), sentences(text));
        let only = |own: &[&'a str], other: &[&'a str]| {
            let missing = own.iter().filter(|sentence| !other.contains(sentence));
            missing.copied().collect()
        };
        (only(&before, &after), only(&after, &before))
    }
}

/// 依次启用的版本。空列表表示仍在使用默认值。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Versions<T: Default> {
    last: u64,
    items: Vec<(u64, T)>,
    initial: T,
}

impl<T: Default + PartialEq> Versions<T> {
    pub fn current(&self) -> &T {
        self.items.last().map_or(&self.initial, |(_, value)| value)
    }

    pub fn revision(&self) -> u64 {
        self.items.last().map_or(0, |(revision, _)| *revision)
    }

    /// 可以回退到的上一版。
    pub fn previous(&self) -> Option<&T> {
        match self.items.len() {
            0 => None,
            1 => Some(&self.initial),
            count => Some(&self.items[count - 2].1),
        }
    }

    /// 启用新版本；与上一版相同时视为回退。
    pub fn enable(&mut self, value: T) {
        if self.previous() == Some(&value) {
            self.items.pop();
            return;
        }
        self.last += 1;
        self.items.push((self.last, value));
        if self.items.len() > MAX_VERSIONS {
            // 最早的一版成为回退的终点。
            self.initial = self.items.remove(0).1;
        }
    }
}

impl Policy {
    pub fn enable_rules(&mut self, rules: RuleSet, records: &Records) {
        self.rules.enable(rules);
        self.learned = examples(records);
    }

    /// 启用规则之后，有示例被撤回或移除。
    pub fn examples_withdrawn(&self, records: &Records) -> bool {
        let known = examples(records);
        !self.rules.current().rules.is_empty()
            && self.learned.iter().any(|example| !known.contains(example))
    }

    /// 用户知道示例已变化，继续使用现行规则。
    pub fn acknowledge(&mut self, records: &Records) {
        self.learned = examples(records);
    }
}

fn examples(records: &Records) -> Vec<String> {
    records
        .examples
        .iter()
        .map(|example| digest(&format!("{:?}{:?}", example.snippets, example.outcome), 8))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guidance_changes_are_listed_by_sentence() {
        let guidance = Guidance {
            text: "算法看题解。网络看协议。".into(),
            ..Guidance::default()
        };
        assert_eq!(
            guidance.changes("算法看题解。\n网络看报文；数据库看事务。"),
            (vec!["网络看协议。"], vec!["网络看报文；", "数据库看事务。"])
        );
        assert_eq!(guidance.changes(&guidance.text), (Vec::new(), Vec::new()));
        assert_eq!(guidance.changes("").0.len(), 2);
    }
}
