use std::{fmt, ops::Range};

use serde::{Deserialize, Deserializer, Serialize, de::Visitor};

use super::{
    Fault, Object, check_count, check_length, check_name, check_range, check_title, present,
    stepper::check_items,
};

/// 参数图解：在给定样本之间切换参数，查看指标与说明。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Explorer {
    pub title: String,
    pub parameter: String,
    pub metric: String,
    /// 只用于显示，不参与换算。
    pub unit: Option<String>,
    /// 为空时样本没有 `range`。
    pub items: Vec<String>,
    /// 按书写顺序排列；数值档严格递增。
    pub samples: Vec<Sample>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Sample {
    pub at: Position,
    /// 非负有限值。
    pub value: f64,
    pub range: Option<Range<usize>>,
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum Position {
    Number(f64),
    Label(String),
}

impl fmt::Display for Position {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Number(value) => format_number(*value).fmt(formatter),
            Self::Label(label) => label.fmt(formatter),
        }
    }
}

/// 可以还原原值的最短写法，不同的数不会显示成相同文字。
pub fn format_number(value: f64) -> String {
    let magnitude = value.abs();
    if magnitude != 0. && !(1e-4..1e15).contains(&magnitude) {
        format!("{value:e}")
    } else {
        value.to_string()
    }
}

impl Explorer {
    pub fn value_text(&self, sample: &Sample) -> String {
        let value = format_number(sample.value);
        match self.unit.as_deref() {
            Some("%") => format!("{value}%"),
            Some(unit) => format!("{value} {unit}"),
            None => value,
        }
    }

    pub fn text(&self, index: usize) -> String {
        let Some(sample) = self.samples.get(index) else {
            return self.title.clone();
        };
        let mut text = format!(
            "{}\n{} = {}\n{}：{}",
            self.title,
            self.parameter,
            sample.at,
            self.metric,
            self.value_text(sample)
        );
        if let Some(range) = &sample.range {
            let items = self.items[range.clone()].join(" ");
            text.push_str(&format!("\n范围 [{}, {})：{items}", range.start, range.end));
        }
        text.push('\n');
        text.push_str(&sample.note);
        text
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Raw {
    #[serde(rename = "version")]
    _version: u64,
    #[serde(rename = "type")]
    _kind: String,
    title: String,
    parameter: String,
    metric: String,
    #[serde(default, deserialize_with = "present")]
    unit: Option<String>,
    #[serde(default, deserialize_with = "present")]
    items: Option<Vec<String>>,
    samples: Vec<Object<RawSample>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSample {
    at: Position,
    value: f64,
    #[serde(default, deserialize_with = "present")]
    range: Option<[usize; 2]>,
    note: String,
}

impl<'de> Deserialize<'de> for Position {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct PositionVisitor;

        impl Visitor<'_> for PositionVisitor {
            type Value = Position;

            fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
                formatter.write_str("数字或字符串")
            }

            fn visit_i64<E>(self, value: i64) -> Result<Position, E> {
                Ok(Position::Number(value as f64))
            }

            fn visit_u64<E>(self, value: u64) -> Result<Position, E> {
                Ok(Position::Number(value as f64))
            }

            fn visit_f64<E>(self, value: f64) -> Result<Position, E> {
                // `-0.0` 与 `0` 是同一档。
                Ok(Position::Number(value + 0.))
            }

            fn visit_str<E>(self, value: &str) -> Result<Position, E> {
                Ok(Position::Label(value.trim().to_owned()))
            }
        }

        deserializer.deserialize_any(PositionVisitor)
    }
}

impl Raw {
    pub(super) fn check(self) -> Result<Explorer, Fault> {
        check_title(&self.title)?;
        check_length("parameter", &self.parameter, 1..=40)?;
        check_length("metric", &self.metric, 1..=40)?;
        let unit = self.unit.map(|unit| unit.trim().to_owned());
        if let Some(unit) = &unit {
            check_length("unit", unit, 1..=12)?;
        }
        if let Some(items) = &self.items {
            check_items(items)?;
        }
        check_count("samples", self.samples.len(), 2..=64)?;
        let mut samples: Vec<Sample> = Vec::with_capacity(self.samples.len());
        for (index, Object(raw)) in self.samples.into_iter().enumerate() {
            let name = format!("samples[{index}]");
            check_position(&name, &raw.at, &samples)?;
            if !raw.value.is_finite() || raw.value < 0. {
                return Err(Fault::new(format!("{name}.value"), "需要非负的有限数"));
            }
            check_length(&format!("{name}.note"), &raw.note, 1..=300)?;
            let range = match (&self.items, raw.range) {
                (Some(items), Some(range)) => {
                    Some(check_range(range, &format!("{name}.range"), items.len())?)
                }
                (Some(_), None) => return Err(Fault::new(name, "缺少 range")),
                (None, Some(_)) => {
                    return Err(Fault::new(format!("{name}.range"), "需要与 items 一起使用"));
                }
                (None, None) => None,
            };
            samples.push(Sample {
                at: raw.at,
                value: raw.value + 0.,
                range,
                note: raw.note,
            });
        }
        Ok(Explorer {
            title: self.title,
            parameter: self.parameter,
            metric: self.metric,
            unit,
            items: self.items.unwrap_or_default(),
            samples,
        })
    }
}

fn check_position(name: &str, at: &Position, earlier: &[Sample]) -> Result<(), Fault> {
    let mixed = || {
        Err(Fault::new(
            format!("{name}.at"),
            "应与前面同为数字或同为文字",
        ))
    };
    match at {
        Position::Number(value) => match earlier.last().map(|sample| &sample.at) {
            _ if !value.is_finite() => Err(Fault::new(format!("{name}.at"), "需要有限数")),
            Some(Position::Number(previous)) if value <= previous => {
                Err(Fault::new(format!("{name}.at"), "需要大于前一项"))
            }
            Some(Position::Label(_)) => mixed(),
            _ => Ok(()),
        },
        Position::Label(label) => {
            let mut labels = Vec::with_capacity(earlier.len());
            for sample in earlier {
                match &sample.at {
                    Position::Label(label) => labels.push(label.as_str()),
                    Position::Number(_) => return mixed(),
                }
            }
            check_name(&format!("{name}.at"), label, &labels, 32)
        }
    }
}
