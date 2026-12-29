//! `tenon-ui` 围栏：以有界的 JSON 描述可交互的组件，不含任何可执行内容。

mod compare;
mod explorer;
mod panel;
pub use panel::Panel;
mod quiz;
mod stepper;

use std::{fmt, marker::PhantomData, ops::Range, ops::RangeInclusive};

use markdown::mdast::Node;
use serde::{
    Deserialize, Deserializer, Serialize,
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
pub const SUPPORTED: [Kind; 5] = [
    Kind {
        name: "stepper",
        label: "逐步演示",
        purpose: "逐步回放一个过程",
        version: 1,
        read: |code| read_as(code, stepper::Raw::check).map(Component::Stepper),
    },
    Kind {
        name: "compare",
        label: "对照",
        purpose: "按相同维度对照二到四个对象",
        version: 1,
        read: |code| read_as(code, compare::Raw::check).map(Component::Compare),
    },
    Kind {
        name: "explorer",
        label: "参数图解",
        purpose: "改变一个参数，观察给定样本的结果",
        version: 1,
        read: |code| read_as(code, explorer::Raw::check).map(Component::Explorer),
    },
    Kind {
        name: "quiz",
        label: "自测",
        purpose: "先作答，再看理由",
        version: 1,
        read: |code| read_as(code, quiz::Raw::check).map(Component::Quiz),
    },
    Kind {
        name: "panel",
        label: "数据面板",
        purpose: "勾选条目并聚合数值",
        version: 1,
        read: |code| read_as(code, Panel::check).map(Component::Panel),
    },
];

pub struct Kind {
    pub name: &'static str,
    /// 界面中的名称。
    pub label: &'static str,
    /// 适合表达的内容。
    pub purpose: &'static str,
    pub version: u64,
    read: fn(&str) -> Result<Component, Problem>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Component {
    Stepper(Stepper),
    Compare(Compare),
    Explorer(Explorer),
    Quiz(Quiz),
    Panel(Panel),
}

impl Component {
    pub fn title(&self) -> &str {
        match self {
            Self::Stepper(stepper) => &stepper.title,
            Self::Compare(compare) => &compare.title,
            Self::Explorer(explorer) => &explorer.title,
            Self::Quiz(quiz) => &quiz.title,
            Self::Panel(panel) => &panel.title,
        }
    }

    /// 尚未操作时可见的文字，不含自测的答案。
    pub fn initial_text(&self) -> String {
        match self {
            Self::Stepper(stepper) => stepper.text(0),
            Self::Compare(compare) => compare.text(false),
            Self::Explorer(explorer) => explorer.text(0),
            Self::Quiz(quiz) => quiz.text(None),
            Self::Panel(panel) => panel.text(0),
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
            Self::Panel(_) | Self::Compare(_) | Self::Quiz(_) => self.initial_text(),
        }
    }
}

fn joined<'a>(title: &'a str, lines: impl Iterator<Item = &'a str>) -> String {
    std::iter::once(title)
        .chain(lines)
        .collect::<Vec<_>>()
        .join("\n")
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", content = "detail", rename_all = "lowercase")]
pub enum Problem {
    /// 本版本不认识的类型或版本，内容不一定有误。
    Unsupported(String),
    Invalid(Fault),
}

/// 一处不符合约束的内容。`reason` 不包含用户写入的文字。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Fault {
    /// 出错的字段，例如 `steps[0].range`；JSON 语法错误没有字段。
    pub path: Option<String>,
    /// 围栏内容中的行号，从 1 开始。
    pub line: Option<usize>,
    pub reason: String,
}

impl Fault {
    fn new(path: impl Into<String>, reason: impl Into<String>) -> Self {
        Self {
            path: Some(path.into()),
            line: None,
            reason: reason.into(),
        }
    }

    fn whole(reason: impl Into<String>) -> Self {
        Self {
            reason: reason.into(),
            ..Self::default()
        }
    }
}

impl fmt::Display for Fault {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(line) = self.line {
            write!(formatter, "第 {line} 行：")?;
        }
        if let Some(path) = &self.path {
            write!(formatter, "{path} ")?;
        }
        formatter.write_str(&self.reason)
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported(message) => message.fmt(formatter),
            Self::Invalid(fault) => fault.fmt(formatter),
        }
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
        return Err(Problem::Invalid(Fault::whole("内容超过 64 KiB")));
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

/// 围栏声明的类型，不要求其余内容有效；JSON 有语法错误时无法得知。
pub fn declared(code: &str) -> Option<&'static Kind> {
    let Object(Header { kind, .. }) = read(code).ok()?;
    SUPPORTED
        .iter()
        .find(|supported| Some(supported.name) == kind.as_deref())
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

/// 不能显示为组件的围栏。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnosis {
    /// 第几个围栏，从 1 开始。
    pub number: usize,
    pub range: Range<usize>,
    /// 为 `None` 时内容正确，但超出了显示上限。
    pub problem: Option<Problem>,
}

/// 检查全部围栏；与显示时使用同一套规则。
pub fn diagnose(source: &str) -> Vec<Diagnosis> {
    let limit = display_limit(source);
    fences(source)
        .into_iter()
        .enumerate()
        .filter_map(|(index, fence)| {
            let problem = match parse(&fence.code) {
                Err(problem) => Some(problem),
                Ok(_) if !is_closed(&source[fence.range.clone()]) => {
                    Some(Problem::Invalid(Fault::whole("围栏没有闭合")))
                }
                Ok(_) if fence.range.start >= limit => None,
                Ok(_) => return None,
            };
            Some(Diagnosis {
                number: index + 1,
                range: fence.range,
                problem,
            })
        })
        .collect()
}

/// 把组件的 JSON 放入围栏。`code` 不是受支持的单个组件时返回 `None`。
pub fn wrap(code: &str) -> Option<String> {
    let code = code.trim();
    parse(code).ok()?;
    // 围栏必须长于内容中最长的一串反引号。
    let longest = code.split(|next| next != '`').map(str::len).max();
    let fence = "`".repeat(longest.unwrap_or(0).max(2) + 1);
    Some(format!("{fence}{LANGUAGE}\n{code}\n{fence}\n"))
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
    // 纯文本文档中的组件本来就显示为源码。
    if document.plain {
        return document.source[range].to_owned();
    }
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
    check: fn(Raw) -> Result<T, Fault>,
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
        Problem::Invalid(Fault {
            line: Some(error.line()),
            ..Fault::whole(explain(reason))
        })
    })
}

/// 说明如何修正。serde 会引用出错的值，其中可能是正文或答案，因此不照原样显示。
fn explain(reason: &str) -> String {
    let field = || reason.split('`').nth(1).unwrap_or_default();
    let fixed = match reason {
        _ if reason.starts_with("EOF") => "JSON 不完整，可能缺少引号或括号",
        _ if reason.starts_with("expected `,`") => "缺少逗号，或引号、括号没有配对",
        "expected value" => "多了一个逗号，或缺少值",
        "trailing comma" => "最后一项后面不能有逗号",
        "trailing characters" => "JSON 对象之后还有多余内容",
        "key must be a string" => "字段名需要双引号",
        _ if reason.starts_with("control character") => "字符串不能直接换行，请写成 \\n",
        _ if reason.starts_with("unknown field") => return format!("没有字段 {}，请删除", field()),
        _ if reason.starts_with("missing field") => return format!("缺少字段 {}", field()),
        _ if reason.starts_with("duplicate field") => return format!("字段 {} 重复", field()),
        _ if reason.starts_with("invalid ") => {
            let expected =
                reason
                    .split_once(", expected ")
                    .map_or("其他类型", |(_, expected)| match expected {
                        "f64" => "数字",
                        "u8" | "u32" | "u64" | "usize" => "非负整数",
                        "a string" => "字符串",
                        "a boolean" => "true 或 false",
                        "a sequence" => "数组",
                        _ if expected.starts_with("struct ") => "对象",
                        _ => expected,
                    });
            return format!("类型不符，需要{expected}");
        }
        _ => reason,
    };
    fixed.to_owned()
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

fn check_title(title: &str) -> Result<(), Fault> {
    check_length("title", title, 1..=80)
}

fn check_count(name: &str, count: usize, allowed: RangeInclusive<usize>) -> Result<(), Fault> {
    if allowed.contains(&count) {
        return Ok(());
    }
    Err(Fault::new(
        name,
        format!(
            "需要 {} 到 {} 项，现有 {count} 项",
            allowed.start(),
            allowed.end()
        ),
    ))
}

fn check_length(name: &str, text: &str, allowed: RangeInclusive<usize>) -> Result<(), Fault> {
    if allowed.contains(&text.chars().count()) {
        return Ok(());
    }
    Err(Fault::new(
        name,
        format!("需要 {} 到 {} 个字符", allowed.start(), allowed.end()),
    ))
}

/// 有内容且互不相同的名称。
fn check_name(name: &str, text: &str, earlier: &[&str], limit: usize) -> Result<(), Fault> {
    check_length(name, text, 1..=limit)?;
    if text.trim().is_empty() {
        return Err(Fault::new(name, "不能只有空白"));
    }
    if earlier.contains(&text) {
        return Err(Fault::new(name, "与前面重复"));
    }
    Ok(())
}

/// 下标范围为左闭右开；相等表示空范围。
fn check_range([start, end]: [usize; 2], name: &str, count: usize) -> Result<Range<usize>, Fault> {
    if start > end || end > count {
        return Err(Fault::new(
            name,
            format!("的范围 [{start}, {end}] 不在 0 到 {count} 之间"),
        ));
    }
    Ok(start..end)
}

/// CLI 的交互状态与原生组件使用同一份文本计算逻辑。
pub fn simulate(component: &Component, state: usize) -> Result<String, String> {
    match component {
        Component::Stepper(x) if state < x.steps.len() => Ok(x.text(state)),
        Component::Compare(x) if state <= 1 => Ok(x.text(state == 1)),
        Component::Explorer(x) if state < x.samples.len() => Ok(x.text(state)),
        Component::Quiz(x) if state < x.options.len() => Ok(x.text(Some(state))),
        Component::Panel(x) if state < (1 << x.rows.len()) => Ok(x.text(state as u16)),
        _ => Err("状态超出组件允许范围".into()),
    }
}

#[cfg(test)]
mod tests;
