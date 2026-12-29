//! A closed expression vocabulary. No host functions, file paths or script evaluation.
use super::{Fault, check_count, check_name, check_title};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Panel {
    #[serde(rename = "type")]
    kind: String,
    version: u64,
    pub title: String,
    pub columns: u8,
    pub expression: Expression,
    pub rows: Vec<Row>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Row {
    pub label: String,
    pub value: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Expression {
    Sum,
    Count,
    Remaining,
}

impl Panel {
    pub(super) fn check(self) -> Result<Self, Fault> {
        check_title(&self.title)?;
        check_count("columns", self.columns.into(), 1..=2)?;
        check_count("rows", self.rows.len(), 1..=16)?;
        let mut labels = Vec::new();
        for (i, row) in self.rows.iter().enumerate() {
            check_name(&format!("rows[{i}].label"), &row.label, &labels, 48)?;
            if row.value > 1_000_000 {
                return Err(Fault::new(format!("rows[{i}].value"), "最大值为 1000000"));
            }
            labels.push(&row.label);
        }
        Ok(self)
    }

    pub fn result(&self, mask: u16) -> String {
        let selected = |i: usize| mask & (1 << i) != 0;
        let sum = |enabled| {
            self.rows
                .iter()
                .enumerate()
                .filter(|(i, _)| selected(*i) == enabled)
                .map(|(_, row)| row.value)
                .sum::<u32>()
        };
        match self.expression {
            Expression::Sum => format!("已选合计 {}", sum(true)),
            Expression::Remaining => format!("剩余合计 {}", sum(false)),
            Expression::Count => format!(
                "已选 {} / {}",
                (0..self.rows.len()).filter(|&i| selected(i)).count(),
                self.rows.len()
            ),
        }
    }

    pub fn text(&self, mask: u16) -> String {
        let mut text = format!("{}\n{}", self.title, self.result(mask));
        for (i, row) in self.rows.iter().enumerate() {
            text.push_str(&format!(
                "\n[{}] {} · {}",
                if mask & (1 << i) != 0 { "x" } else { " " },
                row.label,
                row.value
            ));
        }
        text
    }
}
