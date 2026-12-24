use std::{ops::Range, sync::Arc};

use tenon_core::{
    anchor::TextAnchor,
    interactive::{Fence, visible_text},
    markdown::Document,
};

/// 从文档中选出的一段文字。创建后不随选区或文件变化。
#[derive(Clone, Debug)]
pub struct Quote {
    text: Arc<str>,
    characters: usize,
    /// 选区无法对应到原文时没有锚点，只能作为纯文本引用。
    anchor: Option<TextAnchor>,
}

impl Quote {
    /// `range` 是原文的字节范围。其中的组件换成未操作时可见的文字，不带出自测答案。
    pub fn new(document: &Document, range: Range<usize>) -> Option<Self> {
        Self::visible(document, range, |_| None)
    }

    /// 与 `new` 相同，但由 `visible` 提供组件当前可见的文字。
    pub fn visible(
        document: &Document,
        range: Range<usize>,
        visible: impl Fn(&Fence) -> Option<String>,
    ) -> Option<Self> {
        let anchor = TextAnchor::new(document, range.clone())?;
        Some(Self {
            anchor: Some(anchor),
            ..Self::plain(&visible_text(document, range, visible))
        })
    }

    /// 只保留开头 `length` 字节。
    pub fn shortened(&self, document: &Document, length: usize) -> Option<Self> {
        let text = self.text.get(..length)?;
        match &self.anchor {
            Some(anchor) => {
                let start = anchor.range().start;
                if document.source.get(start..start + length) == Some(text) {
                    return Self::new(document, start..start + length);
                }
                // 组件已换成可见文字，长度不再对应原文；回跳到整段引用。
                Some(Self {
                    anchor: Some(anchor.clone()),
                    ..Self::plain(text)
                })
            }
            None => Some(Self::plain(text)),
        }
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
