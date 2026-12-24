//! `tenon-ui` 围栏：以有界的 JSON 描述可交互的演示，不含任何可执行内容。

use std::{fmt, marker::PhantomData, ops::Range};

use serde::{
    Deserialize, Deserializer,
    de::{Error as _, MapAccess, Visitor, value::MapAccessDeserializer},
};

/// 围栏的语言标识。
pub const LANGUAGE: &str = "tenon-ui";
const MAX_BYTES: usize = 64 * 1024;
const VERSION: u64 = 1;
const STEPPER: &str = "stepper";

/// 逐步演示：一个序列，以及每一步高亮的区间、变量与说明。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stepper {
    pub title: String,
    pub items: Vec<String>,
    pub steps: Vec<Step>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    /// `items` 的下标范围；空范围表示没有高亮项。
    pub range: Range<usize>,
    /// 按书写顺序排列。
    pub values: Vec<(String, Value)>,
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Integer(i64),
    Text(String),
}

impl fmt::Display for Value {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Integer(value) => value.fmt(formatter),
            Self::Text(value) => value.fmt(formatter),
        }
    }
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
pub fn parse(code: &str) -> Result<Stepper, Problem> {
    if code.len() > MAX_BYTES {
        return Err(Problem::Invalid("内容超过 64 KiB".into()));
    }
    let header: Object<Header> = read(code)?;
    let Header {
        version: Some(version),
        kind: Some(kind),
    } = header.0
    else {
        return Err(Problem::Unsupported("没有声明 version 与 type".into()));
    };
    if kind != STEPPER || version != VERSION {
        return Err(Problem::Unsupported(format!(
            "不支持类型“{}”的版本 {version}",
            kind.chars().take(32).collect::<String>()
        )));
    }
    let raw: Object<RawStepper> = read(code)?;
    raw.0.check().map_err(Problem::Invalid)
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawStepper {
    #[serde(rename = "version")]
    _version: u64,
    #[serde(rename = "type")]
    _kind: String,
    title: String,
    items: Vec<String>,
    steps: Vec<Object<RawStep>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawStep {
    range: [usize; 2],
    #[serde(deserialize_with = "read_values")]
    values: Vec<(String, Value)>,
    note: String,
}

const MAX_VALUES: usize = 8;

fn read_values<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<(String, Value)>, D::Error> {
    struct ValuesVisitor;

    impl<'de> Visitor<'de> for ValuesVisitor {
        type Value = Vec<(String, Value)>;

        fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
            formatter.write_str("变量对象")
        }

        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut values: Self::Value = Vec::new();
            while let Some(name) = map.next_key::<String>()? {
                if values.iter().any(|(known, _)| *known == name) {
                    return Err(A::Error::custom("变量名重复"));
                }
                if values.len() == MAX_VALUES {
                    return Err(A::Error::custom("每步最多 8 个变量"));
                }
                check_length("变量名", &name, 1..=24).map_err(A::Error::custom)?;
                values.push((name, map.next_value()?));
            }
            Ok(values)
        }
    }

    deserializer.deserialize_map(ValuesVisitor)
}

impl<'de> Deserialize<'de> for Value {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ValueVisitor;

        impl Visitor<'_> for ValueVisitor {
            type Value = Value;

            fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
                formatter.write_str("64 位整数或字符串")
            }

            fn visit_i64<E: serde::de::Error>(self, value: i64) -> Result<Value, E> {
                Ok(Value::Integer(value))
            }

            fn visit_u64<E: serde::de::Error>(self, value: u64) -> Result<Value, E> {
                i64::try_from(value)
                    .map(Value::Integer)
                    .map_err(|_| E::custom("整数超出 64 位有符号范围"))
            }

            fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<Value, E> {
                check_length("变量值", value, 0..=64).map_err(E::custom)?;
                Ok(Value::Text(value.to_owned()))
            }
        }

        deserializer.deserialize_any(ValueVisitor)
    }
}

impl RawStepper {
    fn check(self) -> Result<Stepper, String> {
        check_length("标题", &self.title, 1..=80)?;
        if !(1..=64).contains(&self.items.len()) {
            return Err("items 需要 1 到 64 项".into());
        }
        for item in &self.items {
            check_length("items 的每一项", item, 1..=32)?;
        }
        if !(1..=128).contains(&self.steps.len()) {
            return Err("steps 需要 1 到 128 步".into());
        }
        let mut steps = Vec::with_capacity(self.steps.len());
        for (index, Object(step)) in self.steps.into_iter().enumerate() {
            let [start, end] = step.range;
            if start > end || end > self.items.len() {
                return Err(format!(
                    "第 {} 步的范围 [{start}, {end}] 超出 0 到 {}",
                    index + 1,
                    self.items.len()
                ));
            }
            check_length("说明", &step.note, 1..=300)
                .map_err(|message| format!("第 {} 步：{message}", index + 1))?;
            steps.push(Step {
                range: start..end,
                values: step.values,
                note: step.note,
            });
        }
        Ok(Stepper {
            title: self.title,
            items: self.items,
            steps,
        })
    }
}

fn check_length(
    name: &str,
    text: &str,
    allowed: std::ops::RangeInclusive<usize>,
) -> Result<(), String> {
    if allowed.contains(&text.chars().count()) {
        return Ok(());
    }
    Err(format!(
        "{name}需要 {} 到 {} 个字符",
        allowed.start(),
        allowed.end()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stepper(items: &str, steps: &str) -> String {
        format!(
            r#"{{"version":1,"type":"stepper","title":"题","items":{items},"steps":[{steps}]}}"#
        )
    }

    fn step(range: &str, values: &str) -> String {
        stepper(
            r#"["a","b","b","a"]"#,
            &format!(r#"{{"range":{range},"values":{values},"note":"说明"}}"#),
        )
    }

    fn reason(code: &str) -> String {
        match parse(code) {
            Err(Problem::Invalid(message)) => message,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn the_sample_matches_a_known_answer() {
        let source = include_str!("../../../fixtures/experience/滑动窗口.md");
        let code = source
            .split_once("```tenon-ui\n")
            .and_then(|(_, rest)| rest.split_once("\n```"))
            .unwrap()
            .0;
        let stepper = parse(code).unwrap();
        assert_eq!(stepper.items.concat(), "abba");
        // 独立计算最长无重复子串，与样本逐步对照。
        let (mut left, mut best) = (0, 0);
        for (right, step) in stepper.steps.iter().enumerate() {
            while stepper.items[left..right].contains(&stepper.items[right]) {
                left += 1;
            }
            best = best.max(right + 1 - left);
            assert_eq!(step.range, left..right + 1);
            assert_eq!(
                step.values,
                [("left", left), ("right", right), ("best", best)]
                    .map(|(name, value)| (name.to_owned(), Value::Integer(value as i64)))
            );
        }
        assert_eq!(stepper.steps.len(), 4);
    }

    #[test]
    fn empty_windows_are_allowed_at_every_position() {
        for (text, range) in [("[0,0]", 0..0), ("[2,2]", 2..2), ("[4,4]", 4..4)] {
            let stepper = parse(&step(text, "{}")).unwrap();
            assert_eq!(stepper.steps[0].range, range);
            assert!(stepper.steps[0].values.is_empty());
        }
        for range in [
            "[3,2]",
            "[0,5]",
            "[-1,2]",
            "[0,1.0]",
            "[0]",
            "[0,1,2]",
            "[0,18446744073709551615]",
        ] {
            reason(&step(range, "{}"));
        }
    }

    #[test]
    fn duplicate_keys_are_rejected_after_decoding() {
        for values in [r#"{"left":1,"left":2}"#, r#"{"a":1,"\u0061":2}"#] {
            assert!(reason(&step("[0,1]", values)).contains("变量名重复"));
        }
        let twice = r#""title":"一","\u0074itle":"二","#;
        reason(&step("[0,1]", "{}").replace(r#""title":"题","#, twice));
        reason(&step("[0,1]", "{}").replace(r#""note""#, r#""note":"一","note""#));
        reason(&step("[0,1]", "{}").replace(r#""version":1"#, r#""version":1,"version":1"#));
    }

    #[test]
    fn values_keep_their_order_and_limits() {
        let values = |count: usize| {
            let values: Vec<_> = (0..count)
                .map(|index| format!(r#""v{index}":{index}"#))
                .collect();
            format!("{{{}}}", values.join(","))
        };
        let stepper = parse(&step("[0,1]", &values(8))).unwrap();
        assert_eq!(stepper.steps[0].values[7], ("v7".into(), Value::Integer(7)));
        assert!(reason(&step("[0,1]", &values(9))).contains("8 个变量"));
        parse(&step("[0,1]", r#"{"b":-9223372036854775808,"a":"是"}"#)).unwrap();
        for values in [
            r#"{"a":9223372036854775808}"#,
            r#"{"a":1.5}"#,
            r#"{"a":null}"#,
            r#"{"a":[1]}"#,
            r#"{"":1}"#,
        ] {
            reason(&step("[0,1]", values));
        }
    }

    #[test]
    fn every_limit_rejects_one_past_the_end() {
        let one = r#"{"range":[0,0],"values":{},"note":"说"}"#;
        let list = |item: &str, count: usize| vec![item; count].join(",");
        let items = |count| format!("[{}]", list(r#""榫""#, count));
        parse(&stepper(&items(64), &list(one, 128))).unwrap();
        for code in [
            stepper(&items(0), one),
            stepper(&items(65), one),
            stepper(&items(1), ""),
            stepper(&items(1), &list(one, 129)),
            stepper(&format!(r#"["{}"]"#, "榫".repeat(33)), one),
            stepper(&items(1), &one.replace('说', &"说".repeat(301))),
            stepper(&items(1), one).replace('题', &"题".repeat(81)),
            stepper(&items(1), one).replace('题', ""),
        ] {
            reason(&code);
        }
        let code = stepper(&items(1), one);
        let padded = |length: usize| code.clone() + &" ".repeat(length - code.len());
        parse(&padded(MAX_BYTES)).unwrap();
        assert!(reason(&padded(MAX_BYTES + 1)).contains("64 KiB"));
    }

    #[test]
    fn only_one_strict_object_is_accepted() {
        let valid = step("[0,1]", "{}");
        for code in [
            String::new(),
            "[]".into(),
            format!("{valid}{valid}"),
            valid.replace(r#""title""#, r#""extra":1,"title""#),
            valid.replace(r#""note""#, r#""script":"","note""#),
            valid.replace(r#""note":"说明""#, r#""none":1"#),
            stepper(r#"["a"]"#, r#"[[0,1],{},"说明"]"#),
            r#"[1,"stepper","题",["a"],[]]"#.into(),
        ] {
            reason(&code);
        }
        for code in [
            valid.replace(r#""version":1"#, r#""version":2,"later":true"#),
            valid.replace("stepper", "chart"),
            r#"{"component":"card"}"#.into(),
        ] {
            assert!(matches!(parse(&code), Err(Problem::Unsupported(_))));
        }
    }

    #[test]
    fn fences_must_be_closed() {
        for closed in [
            "```tenon-ui\n{}\n```",
            "~~~~ tenon-ui\n{}\n~~~~~ ",
            "```tenon-ui\n> {}\n> ```",
        ] {
            assert!(is_closed(closed), "{closed}");
        }
        for open in [
            "```tenon-ui",
            "```tenon-ui\n{}",
            "````tenon-ui\n{}\n```",
            "```tenon-ui\n{} ```",
            "    {}",
        ] {
            assert!(!is_closed(open), "{open}");
        }
    }
}
