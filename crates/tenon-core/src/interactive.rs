//! `tenon-ui` 围栏：以有界的 JSON 描述可交互的组件，不含任何可执行内容。

mod compare;
mod explorer;
mod quiz;
mod stepper;

use std::{fmt, marker::PhantomData, ops::Range, ops::RangeInclusive};

use markdown::mdast::Node;
use serde::{
    Deserialize, Deserializer,
    de::{MapAccess, Visitor, value::MapAccessDeserializer},
};

use crate::markdown::{Document, parse as parse_markdown, range};

pub use compare::{Compare, Row};
pub use explorer::{Explorer, Position, Sample, format_number};
pub use quiz::{Choice, Quiz};
pub use stepper::{Step, Stepper, Value};

/// 围栏的语言标识。
pub const LANGUAGE: &str = "tenon-ui";
pub const MAX_BYTES: usize = 64 * 1024;
/// 每篇文档或每条回复显示为组件的上限；其余围栏保持源码。
pub const MAX_BLOCKS: usize = 32;
pub const MAX_TOTAL_BYTES: usize = 512 * 1024;

/// 支持的类型与版本。各类型的版本独立，只在自身的数据结构不兼容时改变。
pub const SUPPORTED: [Kind; 4] = [
    Kind {
        name: "stepper",
        version: 1,
        read: |code| read_as(code, stepper::Raw::check).map(Component::Stepper),
    },
    Kind {
        name: "compare",
        version: 1,
        read: |code| read_as(code, compare::Raw::check).map(Component::Compare),
    },
    Kind {
        name: "explorer",
        version: 1,
        read: |code| read_as(code, explorer::Raw::check).map(Component::Explorer),
    },
    Kind {
        name: "quiz",
        version: 1,
        read: |code| read_as(code, quiz::Raw::check).map(Component::Quiz),
    },
];

pub struct Kind {
    pub name: &'static str,
    pub version: u64,
    read: fn(&str) -> Result<Component, Problem>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Component {
    Stepper(Stepper),
    Compare(Compare),
    Explorer(Explorer),
    Quiz(Quiz),
}

impl Component {
    pub fn title(&self) -> &str {
        match self {
            Self::Stepper(stepper) => &stepper.title,
            Self::Compare(compare) => &compare.title,
            Self::Explorer(explorer) => &explorer.title,
            Self::Quiz(quiz) => &quiz.title,
        }
    }

    /// 尚未操作时可见的文字，不含自测的答案。
    pub fn initial_text(&self) -> String {
        match self {
            Self::Stepper(stepper) => stepper.text(0),
            Self::Compare(compare) => compare.text(false),
            Self::Explorer(explorer) => explorer.text(0),
            Self::Quiz(quiz) => quiz.text(None),
        }
    }

    /// 供查找使用的文字，包含全部可以操作到的说明，但不含自测的答案。
    pub fn searchable_text(&self) -> String {
        match self {
            Self::Stepper(stepper) => {
                let notes = stepper.steps.iter().map(|step| step.note.as_str());
                joined(&stepper.title, notes)
            }
            Self::Explorer(explorer) => {
                let notes = explorer.samples.iter().map(|sample| sample.note.as_str());
                joined(&explorer.title, notes)
            }
            Self::Compare(_) | Self::Quiz(_) => self.initial_text(),
        }
    }
}

fn joined<'a>(title: &'a str, lines: impl Iterator<Item = &'a str>) -> String {
    std::iter::once(title)
        .chain(lines)
        .collect::<Vec<_>>()
        .join("\n")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// 本版本不认识的类型或版本，内容不一定有误。
    Unsupported(String),
    Invalid(String),
}

impl fmt::Display for Problem {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (Self::Unsupported(message) | Self::Invalid(message)) = self;
        message.fmt(formatter)
    }
}

/// 围栏是否已显式闭合。`source` 为代码块的 Markdown，包含围栏本身。
pub fn is_closed(source: &str) -> bool {
    let mut lines = source.lines();
    let Some(open) = lines.next().map(str::trim_start) else {
        return false;
    };
    let Some(mark) = open.chars().next().filter(|mark| ['`', '~'].contains(mark)) else {
        return false;
    };
    let length = |line: &str| line.chars().take_while(|next| *next == mark).count();
    lines.next_back().is_some_and(|line| {
        // 引用块与列表中的围栏带有前缀。
        let line = line.trim_start_matches([' ', '\t', '>']).trim_end();
        length(line) >= length(open) && line.chars().all(|next| next == mark)
    })
}

/// 解析围栏中的 JSON，任何一项不符合约束都会拒绝整块。
pub fn parse(code: &str) -> Result<Component, Problem> {
    if code.len() > MAX_BYTES {
        return Err(Problem::Invalid("内容超过 64 KiB".into()));
    }
    let Object(Header {
        version: Some(version),
        kind: Some(name),
    }) = read(code)?
    else {
        return Err(Problem::Unsupported("没有声明 version 与 type".into()));
    };
    match SUPPORTED
        .iter()
        .find(|kind| kind.name == name && kind.version == version)
    {
        Some(kind) => (kind.read)(code),
        None => Err(Problem::Unsupported(format!(
            "不支持类型“{}”的版本 {version}",
            name.chars().take(32).collect::<String>()
        ))),
    }
}

/// 文档中的一个 `tenon-ui` 围栏。
pub struct Fence {
    pub range: Range<usize>,
    pub code: String,
}

/// 原文是否带有自测答案；复制前需要提示。
pub fn contains_answers(source: &str) -> bool {
    fences(source)
        .iter()
        .any(|fence| matches!(parse(&fence.code), Ok(Component::Quiz(_))))
}

/// 按出现顺序列出全部 `tenon-ui` 围栏，包括不能显示的。
pub fn fences(source: &str) -> Vec<Fence> {
    source
        .contains(LANGUAGE)
        .then(|| parse_markdown(source))
        .flatten()
        .map(|tree| fences_in(&tree))
        .unwrap_or_default()
}

fn fences_in(tree: &Node) -> Vec<Fence> {
    fn collect(node: &Node, found: &mut Vec<Fence>) {
        if let Node::Code(code) = node
            && code.lang.as_deref() == Some(LANGUAGE)
            && let Some(range) = range(node)
        {
            found.push(Fence {
                range,
                code: code.value.clone(),
            });
        }
        for child in node.children().into_iter().flatten() {
            collect(child, found);
        }
    }
    let mut found = Vec::new();
    collect(tree, &mut found);
    found
}

/// 从此偏移开始的围栏超出显示上限，保持源码。
pub fn display_limit(source: &str) -> usize {
    first_beyond_limit(&fences(source)).unwrap_or(usize::MAX)
}

/// 与 `display_limit` 相同，使用已有的解析结果。
pub(crate) fn display_limit_in(tree: &Node) -> Option<usize> {
    first_beyond_limit(&fences_in(tree))
}

fn first_beyond_limit(fences: &[Fence]) -> Option<usize> {
    let mut bytes = 0;
    fences
        .iter()
        .enumerate()
        .find(|(index, fence)| {
            bytes += fence.code.len();
            *index == MAX_BLOCKS || bytes > MAX_TOTAL_BYTES
        })
        .map(|(_, fence)| fence.range.start)
}

/// `range` 内的原文，其中的组件换成可见文字。`visible` 返回 `None` 时使用未操作的状态。
///
/// 必须解析整篇文档：从围栏中间截取的片段会改变后文的含义。
pub fn visible_text(
    document: &Document,
    range: Range<usize>,
    visible: impl Fn(&Fence) -> Option<String>,
) -> String {
    let mut text = String::new();
    let mut copied = range.start;
    for fence in fences(&document.source) {
        if fence.range.start < copied || fence.range.end > range.end {
            continue;
        }
        let source = &document.source[fence.range.clone()];
        let Some(shown) = is_closed(source)
            .then(|| parse(&fence.code).ok())
            .flatten()
            .map(|component| visible(&fence).unwrap_or_else(|| component.initial_text()))
        else {
            continue;
        };
        text.push_str(&document.source[copied..fence.range.start]);
        text.push_str(&shown);
        copied = fence.range.end;
    }
    text.push_str(&document.source[copied..range.end]);
    text
}

fn read_as<'a, Raw: Deserialize<'a>, T>(
    code: &'a str,
    check: fn(Raw) -> Result<T, String>,
) -> Result<T, Problem> {
    let Object(raw) = read(code)?;
    check(raw).map_err(Problem::Invalid)
}

fn read<'a, T: Deserialize<'a>>(code: &'a str) -> Result<T, Problem> {
    serde_json::from_str(code).map_err(|error| {
        let message = error.to_string();
        let reason = message
            .rsplit_once(" at line ")
            .map_or(message.as_str(), |(reason, _)| reason);
        Problem::Invalid(format!("第 {} 行：{reason}", error.line()))
    })
}

/// 只接受 JSON 对象；派生的结构体默认也接受数组。
struct Object<T>(T);

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Object<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ObjectVisitor<T>(PhantomData<T>);

        impl<'de, T: Deserialize<'de>> Visitor<'de> for ObjectVisitor<T> {
            type Value = T;

            fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
                formatter.write_str("JSON 对象")
            }

            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<T, A::Error> {
                T::deserialize(MapAccessDeserializer::new(map))
            }
        }

        deserializer
            .deserialize_map(ObjectVisitor(PhantomData))
            .map(Self)
    }
}

#[derive(Deserialize)]
struct Header {
    version: Option<u64>,
    #[serde(rename = "type")]
    kind: Option<String>,
}

/// 字段可以省略，但不接受 `null`。
fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(deserializer).map(Some)
}

fn check_title(title: &str) -> Result<(), String> {
    check_length("title", title, 1..=80)
}

fn check_count(name: &str, count: usize, allowed: RangeInclusive<usize>) -> Result<(), String> {
    if allowed.contains(&count) {
        return Ok(());
    }
    Err(format!(
        "{name} 需要 {} 到 {} 项，现有 {count} 项",
        allowed.start(),
        allowed.end()
    ))
}

fn check_length(name: &str, text: &str, allowed: RangeInclusive<usize>) -> Result<(), String> {
    if allowed.contains(&text.chars().count()) {
        return Ok(());
    }
    Err(format!(
        "{name} 需要 {} 到 {} 个字符",
        allowed.start(),
        allowed.end()
    ))
}

/// 有内容且互不相同的名称。
fn check_name(name: &str, text: &str, earlier: &[&str], limit: usize) -> Result<(), String> {
    check_length(name, text, 1..=limit)?;
    if text.trim().is_empty() {
        return Err(format!("{name} 不能只有空白"));
    }
    if earlier.contains(&text) {
        return Err(format!("{name} 与前面重复"));
    }
    Ok(())
}

/// 下标范围为左闭右开；相等表示空范围。
fn check_range([start, end]: [usize; 2], name: &str, count: usize) -> Result<Range<usize>, String> {
    if start > end || end > count {
        return Err(format!(
            "{name} 的范围 [{start}, {end}] 不在 0 到 {count} 之间"
        ));
    }
    Ok(start..end)
}

#[cfg(test)]
mod tests;
