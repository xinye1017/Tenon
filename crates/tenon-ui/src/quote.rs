use std::{ops::Range, sync::Arc};

use tenon_core::{anchor::TextAnchor, markdown::Document};

/// 从文档中选出的一段文字。创建后不随选区或文件变化。
#[derive(Clone, Debug)]
pub struct Quote {
    text: Arc<str>,
    characters: usize,
    /// 选区无法对应到原文时没有锚点，只能作为纯文本引用。
    anchor: Option<TextAnchor>,
}

impl Quote {
    /// `range` 是原文的字节范围。
    pub fn new(document: &Document, range: Range<usize>) -> Option<Self> {
        let anchor = TextAnchor::new(document, range.clone())?;
        Some(Self {
            anchor: Some(anchor),
            ..Self::plain(&document.source[range])
        })
    }

    pub fn plain(text: &str) -> Self {
        Self {
            characters: text.chars().count(),
            text: text.into(),
            anchor: None,
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn characters(&self) -> usize {
        self.characters
    }

    pub fn anchor(&self) -> Option<&TextAnchor> {
        self.anchor.as_ref()
    }

    pub(crate) fn anchor_mut(&mut self) -> Option<&mut TextAnchor> {
        self.anchor.as_mut()
    }
}

impl PartialEq for Quote {
    fn eq(&self, other: &Self) -> bool {
        self.anchor == other.anchor && self.text == other.text
    }
}
