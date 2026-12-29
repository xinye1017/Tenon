use serde::{Deserialize, Serialize};

use super::{Fault, Object, check_count, check_length, check_name, check_title};

/// 对照：若干对象按相同维度逐行比较。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Compare {
    pub title: String,
    pub columns: Vec<String>,
    pub rows: Vec<Row>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Row {
    pub label: String,
    /// 与 `columns` 一一对应。
    pub cells: Vec<String>,
}

impl Row {
    /// 逐字符比较，不归并空白，也不判断含义是否相近。
    pub fn differs(&self) -> bool {
        self.cells.windows(2).any(|pair| pair[0] != pair[1])
    }
}

impl Compare {
    pub fn visible_rows(&self, differences_only: bool) -> impl Iterator<Item = &Row> {
        self.rows
            .iter()
            .filter(move |row| !differences_only || row.differs())
    }

    pub fn text(&self, differences_only: bool) -> String {
        let mut text = format!("{}\n\t{}", self.title, self.columns.join("\t"));
        for row in self.visible_rows(differences_only) {
            text.push_str(&format!("\n{}\t{}", row.label, row.cells.join("\t")));
        }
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
    columns: Vec<String>,
    rows: Vec<Object<RawRow>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRow {
    label: String,
    cells: Vec<String>,
}

impl Raw {
    pub(super) fn check(self) -> Result<Compare, Fault> {
        check_title(&self.title)?;
        check_count("columns", self.columns.len(), 2..=4)?;
        let mut names = Vec::new();
        for (index, column) in self.columns.iter().enumerate() {
            check_name(&format!("columns[{index}]"), column, &names, 40)?;
            names.push(column);
        }
        check_count("rows", self.rows.len(), 1..=16)?;
        let mut labels = Vec::new();
        for (index, Object(row)) in self.rows.iter().enumerate() {
            check_name(&format!("rows[{index}].label"), &row.label, &labels, 40)?;
            labels.push(&row.label);
            if row.cells.len() != self.columns.len() {
                return Err(Fault::new(
                    format!("rows[{index}].cells"),
                    format!(
                        "有 {} 格，应与 {} 列对应",
                        row.cells.len(),
                        self.columns.len()
                    ),
                ));
            }
            for (column, cell) in row.cells.iter().enumerate() {
                check_length(&format!("rows[{index}].cells[{column}]"), cell, 1..=240)?;
            }
        }
        Ok(Compare {
            title: self.title,
            columns: self.columns,
            rows: self
                .rows
                .into_iter()
                .map(|Object(row)| Row {
                    label: row.label,
                    cells: row.cells,
                })
                .collect(),
        })
    }
}
