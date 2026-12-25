use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

use super::{Index, Judgment, Judgments, Note, Records, SuspectedRename, rules::normalize};

const MAX_KEYWORDS: usize = 128;
/// 每轮最多提问的次数，跳过也计入。
pub const MAX_QUESTIONS: usize = 3;

/// 一篇最值得询问的笔记，以及可能与它相关的其他待判断笔记。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    pub path: PathBuf,
    pub related: Vec<PathBuf>,
    /// 共有的文字，例如“接收窗口”；无法还原时为空。
    pub shared: Option<String>,
}

/// 一轮提问。只在用户打开整理页后推进。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Round {
    asked: usize,
    /// 已问过的笔记及其同组笔记，本轮不再追问。
    covered: BTreeSet<PathBuf>,
}

impl Round {
    pub fn is_finished(&self) -> bool {
        self.asked >= MAX_QUESTIONS
    }

    /// 回答或跳过后调用。
    pub fn finish(&mut self, question: &Question) {
        self.asked += 1;
        self.covered.insert(question.path.clone());
        self.covered.extend(question.related.iter().cloned());
    }

    pub fn next(
        &self,
        index: &Index,
        records: &Records,
        judgments: &Judgments,
        suspected: &[SuspectedRename],
    ) -> Option<Question> {
        if self.is_finished() {
            return None;
        }
        // 可能只是改了名，先由用户确认，不重复提问。
        let renamed: BTreeSet<_> = suspected.iter().flat_map(|item| &item.to).collect();
        let open: Vec<_> = index
            .notes
            .iter()
            .filter(|(path, note)| {
                let judgment = judgments.get(path);
                !renamed.contains(path)
                    && !self.covered.contains(*path)
                    && judgment.target().is_none()
                    && records.outcome(path).is_none()
                    && !records.is_skipped(path, note, judgment)
            })
            .collect();
        let groups = group(&open);
        let mut ranked: Vec<_> = open
            .iter()
            .map(|(path, note)| {
                let shared = groups.get(*path);
                let size = shared.map_or(0, |(_, members)| members.len());
                let conflicts = matches!(judgments.get(path), Judgment::Conflict(_));
                (std::cmp::Reverse(size), !conflicts, *path, *note, shared)
            })
            .collect();
        ranked.sort_by(|a, b| (a.0, a.1, a.2).cmp(&(b.0, b.1, b.2)));
        let (_, _, path, note, shared) = ranked.into_iter().next()?;
        let related: Vec<_> = shared.map_or_else(Vec::new, |(_, members)| {
            members
                .iter()
                .filter(|member| *member != path)
                .cloned()
                .collect()
        });
        let shared = shared.and_then(|(keyword, _)| {
            let others: Vec<_> = related
                .iter()
                .map(|path| values(path, &index.notes[path]))
                .collect();
            shared_text(keyword, &values(path, note), &others)
                .filter(|text| text.chars().count() > 2)
        });
        Some(Question {
            path: path.clone(),
            related,
            shared,
        })
    }
}

/// 每篇笔记所在的最大一组：共有的关键词与组内笔记。
fn group(open: &[(&PathBuf, &Note)]) -> BTreeMap<PathBuf, (String, BTreeSet<PathBuf>)> {
    let mut siblings: BTreeMap<&Path, usize> = BTreeMap::new();
    let mut found: BTreeMap<(&Path, String), BTreeSet<PathBuf>> = BTreeMap::new();
    for (path, note) in open {
        let parent = path.parent().unwrap_or(Path::new(""));
        *siblings.entry(parent).or_default() += 1;
        for keyword in keywords(path, note) {
            found
                .entry((parent, keyword))
                .or_default()
                .insert((*path).clone());
        }
    }
    let mut largest: BTreeMap<PathBuf, (String, BTreeSet<PathBuf>)> = BTreeMap::new();
    for ((parent, keyword), members) in found {
        let total = siblings[parent];
        // 覆盖超过一半的泛词会把无关笔记混在一起。
        if members.len() < 2 || total >= 4 && members.len() * 2 > total {
            continue;
        }
        for path in &members {
            if largest
                .get(path)
                .is_none_or(|(_, known)| known.len() < members.len())
            {
                largest.insert(path.clone(), (keyword.clone(), members.clone()));
            }
        }
    }
    largest
}

fn values(path: &Path, note: &Note) -> Vec<String> {
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    std::iter::once(normalize(&name))
        .chain(
            note.headings
                .iter()
                .chain(&note.tags)
                .map(|item| normalize(&item.text)),
        )
        .collect()
}

/// 英文与数字按词，汉字按相邻两字；不跨标点、空白与字段。
fn keywords(path: &Path, note: &Note) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    for word in values(path, note).iter().flat_map(|value| words(value)) {
        if found.len() == MAX_KEYWORDS {
            break;
        }
        found.insert(word);
    }
    found
}

/// 一个已统一大小写的值中的关键词，按原文次序。
pub(super) fn words(value: &str) -> Vec<String> {
    let characters: Vec<_> = value.chars().collect();
    characters
        .chunk_by(|a, b| class(*a) == class(*b))
        .flat_map(|run| match class(run[0]) {
            Class::Latin if run.len() > 1 && !run.iter().all(char::is_ascii_digit) => {
                vec![run.iter().collect()]
            }
            Class::Han => run.windows(2).map(|pair| pair.iter().collect()).collect(),
            _ => Vec::new(),
        })
        .collect()
}

#[derive(PartialEq)]
enum Class {
    Latin,
    Han,
    Other,
}

fn class(character: char) -> Class {
    match character {
        'a'..='z' | '0'..='9' => Class::Latin,
        '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' | '\u{20000}'..='\u{323af}' => Class::Han,
        _ => Class::Other,
    }
}

/// 向两侧扩展关键词，直到不再是所有笔记共有的文字。
pub(super) fn shared_text(keyword: &str, own: &[String], others: &[Vec<String>]) -> Option<String> {
    let value = own.iter().find(|value| value.contains(keyword))?;
    let common = |text: &str| {
        others
            .iter()
            .all(|values| values.iter().any(|value| value.contains(text)))
    };
    let mut start = value.find(keyword)?;
    let mut end = start + keyword.len();
    while let Some(next) = value[end..].chars().next() {
        if class(next) == Class::Other || !common(&value[start..end + next.len_utf8()]) {
            break;
        }
        end += next.len_utf8();
    }
    while let Some(previous) = value[..start].chars().next_back() {
        if class(previous) == Class::Other || !common(&value[start - previous.len_utf8()..end]) {
            break;
        }
        start -= previous.len_utf8();
    }
    Some(value[start..end].to_owned())
}
