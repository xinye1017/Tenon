//! 将 `tenon-core::markdown::Document` 转换为供前端安全渲染的语义 JSON 模型。
//!
//! 所有链接改写、双链编码、图片白名单、提示块识别与 `tenon-ui` 围栏校验都在此完成；
//! 前端只需按节点类型渲染 React 组件，无需二次解析 Markdown 或注入原始 HTML。

use std::{collections::HashMap, ops::Range, path::PathBuf};

use markdown::mdast::{AlignKind, Node};
use serde::Serialize;

use crate::{
    anchor::DocumentId,
    interactive::{self, Component, LANGUAGE, Problem},
    links::WIKI_SCHEME,
    markdown::{CALLOUTS, Document, Heading, parse, range},
};

/// 传递给前端的完整文档语义模型。
#[derive(Debug, Clone, Serialize)]
pub struct DocumentModel {
    pub id: DocumentId,
    pub revision: String,
    pub plain: bool,
    pub source: String,
    pub headings: Vec<HeadingItem>,
    pub frontmatter: Option<FrontMatter>,
    pub blocks: Vec<DocBlock>,
    /// 图片 URL 到受控本地绝对路径的映射（供后端图片读取命令二次核验）。
    pub images: HashMap<String, PathBuf>,
    pub interactive_truncated: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct HeadingItem {
    pub level: u8,
    pub title: String,
    pub slug: String,
    pub offset: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct FrontMatter {
    pub format: &'static str,
    pub content: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DocBlock {
    Heading {
        level: u8,
        slug: String,
        children: Vec<Inline>,
        offset: usize,
    },
    Paragraph {
        children: Vec<Inline>,
        offset: usize,
    },
    Blockquote {
        children: Vec<DocBlock>,
        offset: usize,
    },
    Callout {
        kind: String,
        label: String,
        title: String,
        collapsible: bool,
        default_open: bool,
        children: Vec<DocBlock>,
        offset: usize,
    },
    List {
        ordered: bool,
        start: Option<u32>,
        items: Vec<ListItem>,
        offset: usize,
    },
    Code {
        lang: Option<String>,
        meta: Option<String>,
        value: String,
        offset: usize,
    },
    Interactive {
        raw: String,
        kind_label: Option<String>,
        component: Option<Component>,
        problem: Option<Problem>,
        problem_text: Option<String>,
        offset: usize,
    },
    Table {
        align: Vec<TableAlign>,
        header: Vec<Vec<Inline>>,
        rows: Vec<Vec<Vec<Inline>>>,
        offset: usize,
    },
    Math {
        value: String,
        offset: usize,
    },
    ThematicBreak {
        offset: usize,
    },
    FootnoteDefinition {
        identifier: String,
        label: Option<String>,
        children: Vec<DocBlock>,
        offset: usize,
    },
    Unsupported {
        raw: String,
        offset: usize,
    },
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum TableAlign {
    None,
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, Serialize)]
pub struct ListItem {
    pub checked: Option<bool>,
    pub children: Vec<DocBlock>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Inline {
    Text {
        value: String,
    },
    Strong {
        children: Vec<Inline>,
    },
    Emphasis {
        children: Vec<Inline>,
    },
    Delete {
        children: Vec<Inline>,
    },
    InlineCode {
        value: String,
    },
    InlineMath {
        value: String,
    },
    Break,
    Link {
        url: String,
        title: Option<String>,
        wiki: bool,
        children: Vec<Inline>,
    },
    Image {
        url: String,
        alt: String,
        title: Option<String>,
        resolved: bool,
    },
    FootnoteReference {
        identifier: String,
        label: Option<String>,
    },
}

impl DocumentModel {
    /// 由 `Document` 生成语义模型；`interactive_enabled` 控制是否解析 `tenon-ui` 围栏。
    pub fn from_document(document: &Document, interactive_enabled: bool) -> Self {
        let headings = document
            .headings
            .iter()
            .map(|heading| HeadingItem {
                level: heading.level,
                title: heading.title.clone(),
                slug: heading.slug.clone(),
                offset: heading.range.start,
            })
            .collect();

        if document.plain {
            return Self {
                id: document.id.clone(),
                revision: document.revision.into(),
                plain: true,
                source: document.source.clone(),
                headings,
                frontmatter: None,
                blocks: Vec::new(),
                images: HashMap::new(),
                interactive_truncated: false,
            };
        }

        let Some(tree) = parse(&document.display) else {
            return Self {
                id: document.id.clone(),
                revision: document.revision.into(),
                plain: true,
                source: document.source.clone(),
                headings,
                frontmatter: None,
                blocks: Vec::new(),
                images: document.images.clone(),
                interactive_truncated: false,
            };
        };

        let mut converter = Converter {
            document,
            display: &document.display,
            definitions: HashMap::new(),
            heading_index: 0,
            headings: &document.headings,
            interactive_enabled,
            interactive_count: 0,
            interactive_limit: document.interactive_limit,
            frontmatter: None,
        };
        converter.collect_definitions(&tree);
        let blocks = converter.convert_blocks(tree.children().map(Vec::as_slice).unwrap_or(&[]));

        Self {
            id: document.id.clone(),
            revision: document.revision.into(),
            plain: false,
            source: document.source.clone(),
            headings,
            frontmatter: converter.frontmatter,
            blocks,
            images: document.images.clone(),
            interactive_truncated: document.interactive_limit.is_some(),
        }
    }

    /// 供 AI 回复或实时预览使用的简化转换（禁用本地文件图片加载）。
    pub fn from_markdown(source: String, interactive_enabled: bool) -> Self {
        let document = Document::prepare(source, |_| Err("外部或未授权图片不自动加载"));
        Self::from_document(&document, interactive_enabled)
    }
}

struct Converter<'a> {
    document: &'a Document,
    display: &'a str,
    definitions: HashMap<String, (String, Option<String>)>,
    heading_index: usize,
    headings: &'a [Heading],
    interactive_enabled: bool,
    interactive_count: usize,
    interactive_limit: Option<usize>,
    frontmatter: Option<FrontMatter>,
}

impl<'a> Converter<'a> {
    fn collect_definitions(&mut self, node: &Node) {
        if let Node::Definition(def) = node {
            self.definitions
                .entry(def.identifier.clone())
                .or_insert_with(|| (def.url.clone(), def.title.clone()));
        }
        for child in node.children().into_iter().flatten() {
            self.collect_definitions(child);
        }
    }

    fn convert_blocks(&mut self, nodes: &[Node]) -> Vec<DocBlock> {
        let mut out = Vec::with_capacity(nodes.len());
        for node in nodes {
            if let Some(block) = self.convert_block(node) {
                out.push(block);
            }
        }
        out
    }

    fn convert_block(&mut self, node: &Node) -> Option<DocBlock> {
        let node_range = range(node);
        let offset = node_range.as_ref().map_or(0, |r| r.start);
        match node {
            Node::Yaml(yaml) => {
                if self.frontmatter.is_none() {
                    self.frontmatter = Some(FrontMatter {
                        format: "yaml",
                        content: yaml.value.clone(),
                    });
                }
                None
            }
            Node::Toml(toml) => {
                if self.frontmatter.is_none() {
                    self.frontmatter = Some(FrontMatter {
                        format: "toml",
                        content: toml.value.clone(),
                    });
                }
                None
            }
            Node::Definition(_) => None,
            Node::Heading(heading) => {
                let slug = self
                    .headings
                    .get(self.heading_index)
                    .map(|h| h.slug.clone())
                    .unwrap_or_default();
                self.heading_index += 1;
                Some(DocBlock::Heading {
                    level: heading.depth,
                    slug,
                    children: self.convert_inlines(&heading.children),
                    offset,
                })
            }
            Node::Paragraph(para) => Some(DocBlock::Paragraph {
                children: self.convert_inlines(&para.children),
                offset,
            }),
            Node::Blockquote(quote) => Some(self.convert_blockquote(&quote.children, node_range)),
            Node::List(list) => Some(DocBlock::List {
                ordered: list.ordered,
                start: list.start,
                items: list
                    .children
                    .iter()
                    .filter_map(|child| match child {
                        Node::ListItem(item) => Some(ListItem {
                            checked: item.checked,
                            children: self.convert_blocks(&item.children),
                        }),
                        _ => None,
                    })
                    .collect(),
                offset,
            }),
            Node::Code(code) => {
                if code.lang.as_deref() == Some(LANGUAGE)
                    && self.interactive_enabled
                    && self.interactive_count < interactive::MAX_BLOCKS
                    && self.interactive_limit.is_none_or(|limit| offset < limit)
                {
                    let raw = node_range
                        .as_ref()
                        .and_then(|r| self.display.get(r.clone()))
                        .unwrap_or_default();
                    if interactive::is_closed(raw) {
                        self.interactive_count += 1;
                        let kind_label =
                            interactive::declared(&code.value).map(|kind| kind.label.to_owned());
                        return Some(match interactive::parse(&code.value) {
                            Ok(component) => DocBlock::Interactive {
                                raw: code.value.clone(),
                                kind_label,
                                component: Some(component),
                                problem: None,
                                problem_text: None,
                                offset,
                            },
                            Err(problem) => {
                                let text = problem.to_string();
                                DocBlock::Interactive {
                                    raw: code.value.clone(),
                                    kind_label,
                                    component: None,
                                    problem: Some(problem),
                                    problem_text: Some(text),
                                    offset,
                                }
                            }
                        });
                    }
                }
                Some(DocBlock::Code {
                    lang: code.lang.clone(),
                    meta: code.meta.clone(),
                    value: code.value.clone(),
                    offset,
                })
            }
            Node::Table(table) => {
                let align = table
                    .align
                    .iter()
                    .map(|a| match a {
                        AlignKind::Left => TableAlign::Left,
                        AlignKind::Center => TableAlign::Center,
                        AlignKind::Right => TableAlign::Right,
                        AlignKind::None => TableAlign::None,
                    })
                    .collect();
                let mut header = Vec::new();
                let mut rows = Vec::new();
                for (index, row_node) in table.children.iter().enumerate() {
                    if let Node::TableRow(row) = row_node {
                        let cells: Vec<Vec<Inline>> = row
                            .children
                            .iter()
                            .filter_map(|cell_node| match cell_node {
                                Node::TableCell(cell) => Some(self.convert_inlines(&cell.children)),
                                _ => None,
                            })
                            .collect();
                        if index == 0 {
                            header = cells;
                        } else {
                            rows.push(cells);
                        }
                    }
                }
                Some(DocBlock::Table {
                    align,
                    header,
                    rows,
                    offset,
                })
            }
            Node::Math(math) => Some(DocBlock::Math {
                value: math.value.clone(),
                offset,
            }),
            Node::ThematicBreak(_) => Some(DocBlock::ThematicBreak { offset }),
            Node::FootnoteDefinition(def) => Some(DocBlock::FootnoteDefinition {
                identifier: def.identifier.clone(),
                label: def.label.clone(),
                children: self.convert_blocks(&def.children),
                offset,
            }),
            _ => {
                let raw = node_range
                    .and_then(|r| self.display.get(r))
                    .unwrap_or_default()
                    .to_owned();
                (!raw.is_empty()).then_some(DocBlock::Unsupported { raw, offset })
            }
        }
    }

    fn convert_blockquote(
        &mut self,
        children: &[Node],
        node_range: Option<Range<usize>>,
    ) -> DocBlock {
        let offset = node_range.as_ref().map_or(0, |r| r.start);
        if let Some(Node::Paragraph(first)) = children.first()
            && let Some((kind, label, rest_inlines)) = extract_callout_header(&first.children)
        {
            let (collapsible, default_open) = node_range
                .as_ref()
                .map(|r| callout_fold_hint(self.document, r.clone()))
                .unwrap_or((false, true));

            // 若 rewrite_callout 把标题拆成第二段加粗文本，尽量提取出纯标题。
            let mut body_start = 1;
            let title = if !rest_inlines.is_empty() {
                rest_inlines
            } else if let Some(Node::Paragraph(second)) = children.get(1)
                && second.children.len() == 1
                && let Some(Node::Strong(strong)) = second.children.first()
            {
                body_start = 2;
                plain_text(&strong.children)
            } else {
                label.to_owned()
            };

            let mut body_blocks = self.convert_blocks(&children[body_start..]);
            if body_blocks.is_empty() && !title.is_empty() && body_start == 1 {
                // 单行提示块时，标题本身就是正文内容。
                let _ = &mut body_blocks;
            }
            return DocBlock::Callout {
                kind,
                label: label.to_owned(),
                title,
                collapsible,
                default_open,
                children: body_blocks,
                offset,
            };
        }

        DocBlock::Blockquote {
            children: self.convert_blocks(children),
            offset,
        }
    }

    fn convert_inlines(&self, nodes: &[Node]) -> Vec<Inline> {
        let mut out = Vec::with_capacity(nodes.len());
        for node in nodes {
            match node {
                Node::Text(text) => out.push(Inline::Text {
                    value: text.value.clone(),
                }),
                Node::Strong(strong) => out.push(Inline::Strong {
                    children: self.convert_inlines(&strong.children),
                }),
                Node::Emphasis(em) => out.push(Inline::Emphasis {
                    children: self.convert_inlines(&em.children),
                }),
                Node::Delete(del) => out.push(Inline::Delete {
                    children: self.convert_inlines(&del.children),
                }),
                Node::InlineCode(code) => out.push(Inline::InlineCode {
                    value: code.value.clone(),
                }),
                Node::InlineMath(math) => out.push(Inline::InlineMath {
                    value: math.value.clone(),
                }),
                Node::Break(_) => out.push(Inline::Break),
                Node::Link(link) => out.push(Inline::Link {
                    url: link.url.clone(),
                    title: link.title.clone(),
                    wiki: link.url.starts_with(WIKI_SCHEME),
                    children: self.convert_inlines(&link.children),
                }),
                Node::LinkReference(link) => {
                    if let Some((url, title)) = self.definitions.get(&link.identifier) {
                        out.push(Inline::Link {
                            url: url.clone(),
                            title: title.clone(),
                            wiki: url.starts_with(WIKI_SCHEME),
                            children: self.convert_inlines(&link.children),
                        });
                    } else {
                        out.extend(self.convert_inlines(&link.children));
                    }
                }
                Node::Image(image) => out.push(Inline::Image {
                    url: image.url.clone(),
                    alt: image.alt.clone(),
                    title: image.title.clone(),
                    resolved: self.document.images.contains_key(&image.url),
                }),
                Node::ImageReference(image) => {
                    if let Some((url, title)) = self.definitions.get(&image.identifier) {
                        out.push(Inline::Image {
                            url: url.clone(),
                            alt: image.alt.clone(),
                            title: title.clone(),
                            resolved: self.document.images.contains_key(url),
                        });
                    } else {
                        out.push(Inline::Text {
                            value: format!("[{}]", image.alt),
                        });
                    }
                }
                Node::FootnoteReference(ref_node) => out.push(Inline::FootnoteReference {
                    identifier: ref_node.identifier.clone(),
                    label: ref_node.label.clone(),
                }),
                _ => {
                    if let Some(children) = node.children() {
                        out.extend(self.convert_inlines(children));
                    }
                }
            }
        }
        out
    }
}

fn extract_callout_header(children: &[Node]) -> Option<(String, &'static str, String)> {
    let Node::Text(first) = children.first()? else {
        return None;
    };
    let rest = first.value.strip_prefix("[!")?;
    let close = rest.find(']')?;
    let name = rest[..close].to_ascii_lowercase();
    let (_, label) = CALLOUTS.iter().find(|(known, _)| *known == name)?;
    let trailing = rest[close + 1..].trim();
    let mut title = trailing.to_owned();
    if children.len() > 1 {
        let extra = plain_text(&children[1..]);
        if !extra.trim().is_empty() {
            if !title.is_empty() {
                title.push(' ');
            }
            title.push_str(extra.trim());
        }
    }
    Some((name, label, title))
}

fn callout_fold_hint(document: &Document, display_range: Range<usize>) -> (bool, bool) {
    let src_range = document.source_range(display_range);
    let Some(slice) = document.source.get(src_range) else {
        return (false, true);
    };
    let first_line = slice.lines().next().unwrap_or_default();
    let Some(marker) = first_line.find("[!") else {
        return (false, true);
    };
    let Some(close) = first_line[marker..].find(']').map(|idx| marker + idx) else {
        return (false, true);
    };
    match first_line.as_bytes().get(close + 1) {
        Some(b'-') => (true, false),
        Some(b'+') => (true, true),
        _ => (false, true),
    }
}

fn plain_text(nodes: &[Node]) -> String {
    let mut text = String::new();
    for node in nodes {
        match node {
            Node::Text(t) => text.push_str(&t.value),
            Node::InlineCode(c) => text.push_str(&c.value),
            Node::InlineMath(m) => text.push_str(&m.value),
            _ => {
                if let Some(children) = node.children() {
                    text.push_str(&plain_text(children));
                }
            }
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_headings_callouts_wikilinks_and_interactive_blocks() {
        let source = r#"---
tags: [rust, notes]
---

# 主标题

参考 [[滑动窗口|滑窗]] 与 `inline`。

> [!tip]- 小提示标题
> 折叠内容。

```tenon-ui
{
  "version": 1,
  "type": "quiz",
  "title": "小测",
  "question": "1+1=?",
  "options": [
    {"text": "1", "feedback": "少了"},
    {"text": "2", "feedback": "正确"}
  ],
  "answer": 1
}
```
"#;
        let model = DocumentModel::from_markdown(source.to_owned(), true);
        assert!(!model.plain);
        assert!(model.frontmatter.is_some());
        assert_eq!(model.headings.len(), 1);
        assert_eq!(model.headings[0].title, "主标题");
        assert!(model.blocks.iter().any(|b| matches!(
            b,
            DocBlock::Callout { kind, collapsible: true, default_open: false, .. } if kind == "tip"
        )));
        assert!(model.blocks.iter().any(|b| matches!(
            b,
            DocBlock::Interactive {
                component: Some(Component::Quiz(_)),
                ..
            }
        )));
        assert!(model.blocks.iter().any(|b| {
            match b {
                DocBlock::Paragraph { children, .. } => children
                    .iter()
                    .any(|inline| matches!(inline, Inline::Link { wiki: true, .. })),
                _ => false,
            }
        }));
    }

    #[test]
    fn disables_html_and_rejects_remote_images() {
        let source = "<script>alert(1)</script>\n\n![远程](https://example.com/a.png)\n";
        let model = DocumentModel::from_markdown(source.to_owned(), true);
        let serialized = serde_json::to_string(&model).unwrap();
        assert!(!serialized.contains("\"type\":\"html\""));
        assert!(model.images.is_empty());
    }
}
