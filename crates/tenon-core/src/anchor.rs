use std::{
    ops::Range,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use crate::markdown::Document;

/// 目标文本保留的开头长度；更长的部分只保留摘要。
const HEAD_BYTES: usize = 1024;
const CONTEXT_BYTES: usize = 160;
const MAX_CANDIDATES: usize = 1_000;

/// 原文的内容摘要，相同即为同一修订。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(into = "String", try_from = "String")]
pub struct Revision([u8; 32]);

impl Revision {
    pub fn of(source: &str) -> Self {
        Self(Sha256::digest(source).into())
    }
}

/// 十六进制，便于保存与核对。
impl From<Revision> for String {
    fn from(revision: Revision) -> Self {
        revision
            .0
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }
}

impl TryFrom<String> for Revision {
    type Error = &'static str;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        let mut bytes = [0; 32];
        if text.len() != 64 || !text.is_ascii() {
            return Err("内容摘要需要 64 个十六进制字符");
        }
        for (index, byte) in bytes.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&text[index * 2..index * 2 + 2], 16)
                .map_err(|_| "内容摘要需要 64 个十六进制字符")?;
        }
        Ok(Self(bytes))
    }
}

/// 文档来源。内容相同的两个文件不是同一来源。
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DocumentId {
    pub workspace: PathBuf,
    /// 相对工作区根目录。
    pub path: PathBuf,
}

/// 指向一段原文；原文修改后可重新定位。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextAnchor {
    pub document: DocumentId,
    revision: Revision,
    /// 原文中的 UTF-8 字节范围。
    range: Range<usize>,
    heading_path: Vec<String>,
    head: String,
    digest: Revision,
    /// 创建时目标文本在文档中只出现一次。
    unique: bool,
    before: String,
    after: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Located {
    Found(Range<usize>),
    /// 有多处可能的位置，无法确认是哪一处。
    Ambiguous,
    Missing,
}

impl TextAnchor {
    /// `range` 是原文的字节范围；为空、越界或不在字符边界时返回 `None`。
    pub fn new(document: &Document, range: Range<usize>) -> Option<Self> {
        let source = document.source.as_str();
        let text = source.get(range.clone()).filter(|text| !text.is_empty())?;
        let head = &text[..floor_boundary(text, HEAD_BYTES)];
        let digest = Revision::of(text);
        Some(Self {
            document: document.id.clone(),
            revision: document.revision,
            unique: candidates(source, head, text.len(), digest, 2).len() == 1,
            heading_path: heading_path(document, range.start),
            before: before(source, range.start).to_owned(),
            after: after(source, range.end).to_owned(),
            head: head.to_owned(),
            digest,
            range,
        })
    }

    /// 指向 `offset` 所在的非空行；其后没有正文时取之前最近的一行。
    pub fn line(document: &Document, offset: usize) -> Option<Self> {
        let source = document.source.as_str();
        source.is_char_boundary(offset).then_some(())?;
        let start = source[..offset].rfind('\n').map_or(0, |index| index + 1);
        let line = |start: usize| {
            let end = source[start..]
                .find('\n')
                .map_or(source.len(), |index| start + index);
            let end = start + source[start..end].trim_end().len();
            (end > start).then_some(start..end)
        };
        let following = std::iter::successors(Some(start), |start| {
            source[*start..].find('\n').map(|index| start + index + 1)
        })
        .find_map(line);
        let range = following.or_else(|| {
            let end = source[..start].trim_end().len();
            line(source[..end].rfind('\n').map_or(0, |index| index + 1))
        })?;
        Self::new(document, range)
    }

    /// 创建时的原文范围。
    pub fn range(&self) -> Range<usize> {
        self.range.clone()
    }

    /// 创建时所在的小节。
    pub fn heading(&self) -> Option<&str> {
        self.heading_path.last().map(String::as_str)
    }

    pub fn is_current(&self, document: &Document) -> bool {
        self.document == document.id && self.revision == document.revision
    }

    /// 只有已确认的重命名才能更新来源。
    pub fn rename(&mut self, path: &Path) {
        self.document.path = path.to_owned();
    }

    /// 在 `document` 中查找目标。修订不同时可能扫描全文，应在后台调用。
    pub fn locate(&self, document: &Document) -> Located {
        if self.document != document.id {
            return Located::Missing;
        }
        let source = document.source.as_str();
        if self.revision == document.revision {
            return match source.get(self.range.clone()) {
                Some(_) => Located::Found(self.range.clone()),
                None => Located::Missing,
            };
        }
        let length = self.range.len();
        let found = candidates(source, &self.head, length, self.digest, MAX_CANDIDATES + 1);
        match found.as_slice() {
            [] => return Located::Missing,
            [start] if self.unique => return Located::Found(*start..start + length),
            _ if found.len() > MAX_CANDIDATES => return Located::Ambiguous,
            _ => {}
        }
        // 标题路径与前后文中至少两项吻合才算有依据；全部吻合的优先。
        let evidence = |start: usize| {
            [
                heading_path(document, start) == self.heading_path,
                before(source, start) == self.before,
                after(source, start + length) == self.after,
            ]
            .into_iter()
            .filter(|matches| *matches)
            .count()
        };
        let scores: Vec<_> = found
            .into_iter()
            .map(|start| (start, evidence(start)))
            .collect();
        for required in [3, 2] {
            let mut confirmed = scores.iter().filter(|(_, score)| *score >= required);
            match (confirmed.next(), confirmed.next()) {
                (Some((start, _)), None) => return Located::Found(*start..start + length),
                (Some(_), Some(_)) => return Located::Ambiguous,
                _ => {}
            }
        }
        Located::Ambiguous
    }
}

/// 与目标完全相同的文本的起点，可以互相重叠。
fn candidates(
    source: &str,
    head: &str,
    length: usize,
    digest: Revision,
    limit: usize,
) -> Vec<usize> {
    let mut found = Vec::new();
    let mut from = 0;
    while found.len() < limit
        && let Some(start) = source[from..].find(head).map(|index| from + index)
    {
        if source
            .get(start..start + length)
            .is_some_and(|text| length == head.len() || Revision::of(text) == digest)
        {
            found.push(start);
        }
        from = start + source[start..].chars().next().map_or(1, char::len_utf8);
    }
    found
}

fn heading_path(document: &Document, offset: usize) -> Vec<String> {
    let mut path: Vec<(u8, &str)> = Vec::new();
    for heading in &document.headings {
        if document.source_range(heading.range.clone()).start > offset {
            break;
        }
        path.retain(|(level, _)| *level < heading.level);
        path.push((heading.level, &heading.title));
    }
    path.into_iter()
        .map(|(_, title)| title.to_owned())
        .collect()
}

fn before(source: &str, offset: usize) -> &str {
    let text = source[..offset].trim_end();
    let mut start = text.len().saturating_sub(CONTEXT_BYTES);
    while !text.is_char_boundary(start) {
        start += 1;
    }
    &text[start..]
}

fn after(source: &str, offset: usize) -> &str {
    let text = source[offset..].trim_start();
    &text[..floor_boundary(text, CONTEXT_BYTES)]
}

fn floor_boundary(text: &str, limit: usize) -> usize {
    let mut end = limit.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    end
}

#[cfg(test)]
mod tests {
    use super::*;

    fn document(source: &str) -> Document {
        let mut document = Document::prepare(source.to_owned(), |_| Err("不支持的图片地址"));
        document.id = DocumentId {
            workspace: "vault".into(),
            path: "a.md".into(),
        };
        document
    }

    fn anchor(document: &Document, text: &str) -> TextAnchor {
        let start = document.source.find(text).unwrap();
        TextAnchor::new(document, start..start + text.len()).unwrap()
    }

    fn found<'a>(anchor: &TextAnchor, document: &'a Document) -> (&'a str, usize) {
        match anchor.locate(document) {
            Located::Found(range) => (&document.source[range.clone()], range.start),
            other => panic!("{other:?}"),
        }
    }

    const NOTES: &str =
        "# 窗口\n\n## 思路\n\n- 要点 🙂\n\n思路正文。\n\n## 实现\n\n- 要点 🙂\n\n实现正文。\n";

    #[test]
    fn rejects_empty_and_misaligned_ranges() {
        let document = document("榫卯🙂");
        assert!(TextAnchor::new(&document, 0..0).is_none());
        assert!(TextAnchor::new(&document, 1..3).is_none());
        assert!(TextAnchor::new(&document, 6..8).is_none());
        assert!(TextAnchor::new(&document, 6..99).is_none());
        assert_eq!(TextAnchor::new(&document, 6..10).unwrap().range(), 6..10);
    }

    #[test]
    fn the_same_revision_returns_the_original_range() {
        let document = document(NOTES);
        let second = document.source.rfind("- 要点").unwrap();
        let anchor = TextAnchor::new(&document, second..second + 8).unwrap();
        assert_eq!(anchor.locate(&document), Located::Found(second..second + 8));
    }

    #[test]
    fn text_inserted_before_moves_the_range() {
        let before = document(NOTES);
        let anchor = anchor(&before, "实现正文。");
        let after = document(&NOTES.replace("# 窗口\n", "# 窗口\n\n新增中文与 emoji 🙂🙂\n"));
        let (text, start) = found(&anchor, &after);
        assert_eq!(text, "实现正文。");
        assert_eq!(start, after.source.find("实现正文。").unwrap());
    }

    #[test]
    fn repeated_text_is_told_apart_by_heading_and_context() {
        let before = document(NOTES);
        let start = NOTES.rfind("- 要点 🙂").unwrap();
        let anchor = TextAnchor::new(&before, start..start + "- 要点 🙂".len()).unwrap();
        let after = document(&NOTES.replace("# 窗口\n", "# 窗口\n\n前言。\n"));
        assert_eq!(
            found(&anchor, &after).1,
            after.source.rfind("- 要点").unwrap()
        );
        // 前文与标题都变化，剩余依据不足。
        let changed = document(
            &NOTES
                .replace("## 实现", "## 代码")
                .replace("实现正文", "改写"),
        );
        assert_eq!(anchor.locate(&changed), Located::Ambiguous);
    }

    #[test]
    fn a_deleted_duplicate_does_not_jump_to_the_survivor() {
        let before = document(NOTES);
        let start = NOTES.rfind("- 要点 🙂").unwrap();
        let anchor = TextAnchor::new(&before, start..start + "- 要点 🙂".len()).unwrap();
        let after = document(&NOTES.replace("## 实现\n\n- 要点 🙂", "## 实现"));
        assert_eq!(anchor.locate(&after), Located::Ambiguous);
    }

    #[test]
    fn identical_repeats_are_ambiguous() {
        let source =
            "# 题\n\n同样的段落。\n\n同样的段落。\n\n同样的段落。\n\n同样的段落。\n\n尾。\n";
        let before = document(source);
        let start = source.find("同样").unwrap();
        let repeated = "同样的段落。".len();
        let second = start + repeated + 2;
        let anchor = TextAnchor::new(&before, second..second + repeated).unwrap();
        let after = document(&source.replace("尾。", "同样的段落。\n\n尾。"));
        assert_eq!(anchor.locate(&after), Located::Ambiguous);
    }

    #[test]
    fn rewritten_and_deleted_text_is_missing() {
        let before = document(NOTES);
        let anchor = anchor(&before, "实现正文。");
        for text in ["实现，正文。", ""] {
            let after = document(&NOTES.replace("实现正文。", text));
            assert_eq!(anchor.locate(&after), Located::Missing);
        }
    }

    #[test]
    fn only_a_confirmed_rename_changes_the_source() {
        let original = document(NOTES);
        let mut anchor = anchor(&original, "实现正文。");
        let mut other = document(NOTES);
        other.id.path = "b.md".into();
        assert_eq!(anchor.locate(&other), Located::Missing);
        anchor.rename(Path::new("b.md"));
        assert!(matches!(anchor.locate(&other), Located::Found(_)));
    }

    #[test]
    fn long_targets_compare_the_whole_text() {
        let long = "很长的段落，".repeat(400);
        let before = document(&format!("前\n\n{long}甲\n"));
        let anchor = anchor(&before, &format!("{long}甲"));
        let moved = document(&format!("前\n\n新增\n\n{long}甲\n"));
        assert_eq!(found(&anchor, &moved).0.len(), long.len() + 3);
        let changed = document(&format!("前\n\n{long}乙\n"));
        assert_eq!(anchor.locate(&changed), Located::Missing);
    }

    #[test]
    fn display_offsets_are_converted_before_anchoring() {
        let document = document("见[[双指针|左右指针]]的说明。\n\n目标段落。\n");
        let shown = document.display.find("目标").unwrap();
        assert_ne!(shown, document.source.find("目标").unwrap());
        let source = document.source_range(shown..shown + "目标段落。".len());
        let anchor = TextAnchor::new(&document, source).unwrap();
        assert_eq!(found(&anchor, &document).0, "目标段落。");
        assert_eq!(document.display_offset(anchor.range().start), shown);
    }

    #[test]
    fn a_line_anchor_skips_blank_lines() {
        let document = document("一\n\n  \n二🙂\r\n\n");
        let text = |offset| {
            let range = TextAnchor::line(&document, offset).unwrap().range();
            &document.source[range]
        };
        assert_eq!(text(0), "一");
        assert_eq!(text(4), "二🙂");
        assert_eq!(text(document.source.len()), "二🙂");
        assert!(TextAnchor::line(&self::document("\n \n"), 0).is_none());
    }
}
