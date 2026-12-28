use serde::{Deserialize, Serialize};

use super::{Fault, Object, check_count, check_length, check_name, check_title};

/// 单选自测。`answer` 与各项的 `feedback` 只能在提交后显示。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Quiz {
    pub title: String,
    pub question: String,
    pub options: Vec<Choice>,
    /// `options` 的下标。
    pub answer: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Choice {
    pub text: String,
    pub feedback: String,
}

impl Quiz {
    /// `submitted` 为已提交的选项；提交前不含答案与反馈。
    pub fn text(&self, submitted: Option<usize>) -> String {
        let mut text = format!("{}\n{}", self.title, self.question);
        for option in &self.options {
            text.push_str("\n- ");
            text.push_str(&option.text);
        }
        if let Some(chosen) = submitted.and_then(|index| self.options.get(index)) {
            text.push_str(&format!(
                "\n已选：{}\n{}\n正确答案：{}",
                chosen.text, chosen.feedback, self.options[self.answer].text
            ));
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
    question: String,
    options: Vec<Object<RawChoice>>,
    answer: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawChoice {
    text: String,
    feedback: String,
}

impl Raw {
    pub(super) fn check(self) -> Result<Quiz, Fault> {
        check_title(&self.title)?;
        check_length("question", &self.question, 1..=400)?;
        check_count("options", self.options.len(), 2..=6)?;
        let mut texts = Vec::new();
        for (index, Object(option)) in self.options.iter().enumerate() {
            check_name(&format!("options[{index}].text"), &option.text, &texts, 160)?;
            texts.push(&option.text);
            check_name(
                &format!("options[{index}].feedback"),
                &option.feedback,
                &[],
                300,
            )?;
        }
        if self.answer >= self.options.len() {
            return Err(Fault::new(
                "answer",
                format!("需要小于 {}", self.options.len()),
            ));
        }
        Ok(Quiz {
            title: self.title,
            question: self.question,
            options: self
                .options
                .into_iter()
                .map(|Object(option)| Choice {
                    text: option.text,
                    feedback: option.feedback,
                })
                .collect(),
            answer: self.answer,
        })
    }
}
