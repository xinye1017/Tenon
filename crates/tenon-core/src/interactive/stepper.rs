use std::{fmt, ops::Range};

use serde::{
    Deserialize, Deserializer, Serialize,
    de::{Error as _, MapAccess, Visitor},
};

use super::{Fault, Object, check_count, check_length, check_range, check_title};

/// 逐步演示：一个序列，以及每一步高亮的区间、变量与说明。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Stepper {
    pub title: String,
    pub items: Vec<String>,
    pub steps: Vec<Step>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Step {
    /// `items` 的下标范围；空范围表示没有高亮项。
    pub range: Range<usize>,
    /// 按书写顺序排列。
    pub values: Vec<(String, Value)>,
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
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

impl Stepper {
    /// 标题与某一步的说明。
    pub fn text(&self, step: usize) -> String {
        let note = self.steps.get(step).map_or("", |step| step.note.as_str());
        format!("{}\n{note}", self.title)
    }
}

/// Stepper 与 Explorer 共用的序列约束。
pub(super) fn check_items(items: &[String]) -> Result<(), Fault> {
    check_count("items", items.len(), 1..=64)?;
    for (index, item) in items.iter().enumerate() {
        check_length(&format!("items[{index}]"), item, 1..=32)?;
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Raw {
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

impl Raw {
    pub(super) fn check(self) -> Result<Stepper, Fault> {
        check_title(&self.title)?;
        check_items(&self.items)?;
        check_count("steps", self.steps.len(), 1..=128)?;
        let mut steps = Vec::with_capacity(self.steps.len());
        for (index, Object(step)) in self.steps.into_iter().enumerate() {
            let range = check_range(
                step.range,
                &format!("steps[{index}].range"),
                self.items.len(),
            )?;
            check_length(&format!("steps[{index}].note"), &step.note, 1..=300)?;
            steps.push(Step {
                range,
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
