use std::{
    collections::HashMap,
    ops::Range,
    path::{Path, PathBuf},
};

use markdown::{ParseOptions, mdast::Node};
use percent_encoding::{AsciiSet, CONTROLS, utf8_percent_encode};

use crate::{
    Result,
    anchor::{DocumentId, Revision},
    document::read_document,
    interactive::{display_limit_in, is_closed},
    links::{Listing, WIKI_SCHEME, is_image, resolve_image_in},
    workspace::{Workspace, is_markdown},
};

const LINK_ESCAPES: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'%')
    .add(b'<')
    .add(b'>')
    .add(b'(')
    .add(b')')
    .add(b'\\')
    .add(b'|');

/// 超过此大小的文档只显示纯文本：排版后的内存约为原文的 900 倍。
pub const MAX_FORMATTED_BYTES: usize = 512 * 1024;

/// 支持的提示块类型及默认标题。
pub const CALLOUTS: &[(&str, &str)] = &[
    ("note", "备注"),
    ("info", "信息"),
    ("abstract", "摘要"),
    ("summary", "摘要"),
    ("todo", "待办"),
    ("tip", "提示"),
    ("hint", "提示"),
    ("important", "重要"),
    ("success", "成功"),
    ("question", "问题"),
    ("warning", "警告"),
    ("caution", "注意"),
    ("attention", "注意"),
    ("failure", "失败"),
    ("danger", "危险"),
    ("error", "错误"),
    ("bug", "缺陷"),
    ("example", "示例"),
    ("quote", "引用"),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Heading {
    pub level: u8,
    pub title: String,
    pub slug: String,
    /// 在 `Document::display` 中的字节范围。
    pub range: Range<usize>,
}

/// 可能宽过正文的代码块或表格。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WideBlock {
    pub code: bool,
    /// 代码块最长一行或表格各行的末尾，为 `Document::display` 中的偏移。
    pub ends: Vec<usize>,
    /// 在 `Document::display` 中的字节范围。
    pub range: Range<usize>,
}

/// 一次读取得到的只读文档。`source` 与磁盘内容一致，`display` 只用于渲染。
#[derive(Debug, Clone, Default)]
pub struct Document {
    pub id: DocumentId,
    pub revision: Revision,
    pub source: String,
    pub display: String,
    /// 从 `display` 的此偏移开始，`tenon-ui` 围栏保持源码；`None` 表示没有超出上限。
    pub interactive_limit: Option<usize>,
    pub headings: Vec<Heading>,
    pub wide_blocks: Vec<WideBlock>,
    /// 图片地址到本地文件；被拒绝的图片已在 `display` 中替换为说明文字。
    pub images: HashMap<String, PathBuf>,
    /// 超过 `MAX_FORMATTED_BYTES`，没有解析；`display` 与 `source` 相同。
    pub plain: bool,
    /// 正文前 24 个不同的笔记双链（目标、已编码地址），供窄栏导航。无需二次解析。
    pub outgoing: Vec<(String, String)>,
    edits: Vec<Edit>,
}

/// 文档中的一处链接或图片。双链已改写为 `WIKI_SCHEME` 地址。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reference {
    /// 在 `Document::source` 中的字节范围。
    pub range: Range<usize>,
    pub url: String,
    pub image: bool,
}

#[derive(Debug, Clone)]
struct Edit {
    source: Range<usize>,
    display: Range<usize>,
}

type ImageResult = std::result::Result<PathBuf, &'static str>;

impl Document {
    /// 全部链接与图片；无法解析时返回 `None`。图片须在 `prepare` 时全部保留。
    pub fn references(&self) -> Option<Vec<Reference>> {
        fn definitions(node: &Node, found: &mut HashMap<String, String>) {
            if let Node::Definition(definition) = node {
                found
                    .entry(definition.identifier.clone())
                    .or_insert_with(|| definition.url.clone());
            }
            for child in node.children().into_iter().flatten() {
                definitions(child, found);
            }
        }
        fn collect(
            document: &Document,
            node: &Node,
            known: &HashMap<String, String>,
            found: &mut Vec<Reference>,
        ) {
            let reference = match node {
                Node::Link(link) => Some((&link.url, false)),
                Node::Image(image) => Some((&image.url, true)),
                Node::LinkReference(link) => known.get(&link.identifier).map(|url| (url, false)),
                Node::ImageReference(image) => known.get(&image.identifier).map(|url| (url, true)),
                _ => None,
            };
            if let (Some((url, image)), Some(range)) = (reference, range(node)) {
                found.push(Reference {
                    range: document.source_range(range),
                    url: url.clone(),
                    image,
                });
            }
            for child in node.children().into_iter().flatten() {
                collect(document, child, known, found);
            }
        }
        let tree = parse(&self.display)?;
        let (mut known, mut found) = (HashMap::new(), Vec::new());
        definitions(&tree, &mut known);
        collect(self, &tree, &known, &mut found);
        Some(found)
    }

    pub fn load(workspace: &Workspace, path: &Path) -> Result<Self> {
        workspace.ensure_inside(path)?;
        let source = read_document(path)?;
        let mut document = if source.len() > MAX_FORMATTED_BYTES || !is_markdown(path) {
            Self {
                revision: Revision::of(&source),
                display: source.clone(),
                source,
                plain: true,
                ..Self::default()
            }
        } else {
            let files = Listing::new(workspace);
            Self::prepare(source, |url| resolve_image_in(&files, workspace, path, url))
        };
        document.id = DocumentId {
            workspace: workspace.root().to_owned(),
            path: path
                .strip_prefix(workspace.root())
                .unwrap_or(path)
                .to_owned(),
        };
        Ok(document)
    }

    /// 把 GPUI Kit 不认识的双链、提示块标题和被拒绝的图片改写为标准 Markdown。
    pub fn prepare(source: String, resolve_image: impl Fn(&str) -> ImageResult) -> Self {
        let mut rewriter = Rewriter {
            source: &source,
            resolve_image: &resolve_image,
            definitions: HashMap::new(),
            outgoing: Vec::new(),
            replacements: Vec::new(),
            images: HashMap::new(),
            rejected: HashMap::new(),
        };
        let tree = parse(&source);
        if let Some(tree) = &tree {
            rewriter.collect_definitions(tree);
            for child in tree.children().into_iter().flatten() {
                rewriter.rewrite_callout(child);
            }
            rewriter.visit(tree);
        }
        let Rewriter {
            mut replacements,
            outgoing,
            images,
            ..
        } = rewriter;
        replacements.sort_by_key(|(range, _)| (range.start, range.end));
        let mut display = String::with_capacity(source.len());
        let mut edits = Vec::with_capacity(replacements.len());
        let mut copied = 0;
        for (range, text) in replacements {
            if range.start < copied {
                continue;
            }
            display.push_str(&source[copied..range.start]);
            let start = display.len();
            display.push_str(&text);
            copied = range.end;
            edits.push(Edit {
                source: range,
                display: start..display.len(),
            });
        }
        display.push_str(&source[copied..]);
        let mut titles = Vec::new();
        if let Some(tree) = &tree {
            collect_headings(tree, &mut titles);
        }
        for (_, title, range) in &mut titles {
            let shown = display_offset(&edits, range.start)..display_offset(&edits, range.end);
            // 只重新解析被改写过的标题；整篇再解析一次会让打开时间加倍。
            if display[shown.clone()] != source[range.clone()]
                && let Some(tree) = parse(&display[shown.clone()])
            {
                *title = tree.to_string();
            }
            *range = shown;
        }
        let mut wide_blocks = Vec::new();
        if let Some(tree) = &tree {
            collect_wide_blocks(tree, &source, &mut wide_blocks);
        }
        for block in &mut wide_blocks {
            block.range =
                display_offset(&edits, block.range.start)..display_offset(&edits, block.range.end);
            for end in &mut block.ends {
                *end = display_offset(&edits, *end);
            }
        }
        Self {
            id: DocumentId::default(),
            revision: Revision::of(&source),
            wide_blocks,
            headings: outline(titles),
            interactive_limit: tree
                .as_ref()
                .and_then(display_limit_in)
                .map(|limit| display_offset(&edits, limit)),
            source,
            display,
            images,
            plain: false,
            outgoing,
            edits,
        }
    }

    /// 可以先单独显示的开头部分，在顶层标题前截断；没有合适位置时返回 `None`。
    pub fn opening(&self, limit: usize) -> Option<&str> {
        if self.display.len() <= limit {
            return None;
        }
        self.headings
            .iter()
            .map(|heading| heading.range.start)
            .take_while(|start| *start <= limit)
            // 引用与列表中的标题不在行首。
            .filter(|start| self.display[..*start].ends_with('\n'))
            .last()
            .map(|start| &self.display[..start])
    }

    /// 把显示文本的范围换算为原文范围；落在改写处时扩展到整个原始语法。
    pub fn source_range(&self, display: Range<usize>) -> Range<usize> {
        let start = self.source_offset(display.start, false);
        let end = self.source_offset(display.end, true);
        start..end.max(start)
    }

    /// 原文位置对应的显示位置；落在改写处时取改写结果的起点。
    pub fn display_offset(&self, source: usize) -> usize {
        display_offset(&self.edits, source)
    }

    fn source_offset(&self, offset: usize, end: bool) -> usize {
        let next = self
            .edits
            .partition_point(|edit| edit.display.end <= offset);
        if let Some(edit) = self.edits.get(next)
            && edit.display.start < offset
        {
            return if end {
                edit.source.end
            } else {
                edit.source.start
            };
        }
        match next.checked_sub(1).map(|index| &self.edits[index]) {
            Some(edit) => edit.source.end + (offset - edit.display.end),
            None => offset,
        }
    }

    /// 按标题文字或 GitHub 风格锚点查找标题。
    pub fn heading(&self, fragment: &str) -> Option<&Heading> {
        // Obsidian 的 `#一级#二级` 指向最后一级。
        let name = fragment.rsplit('#').next()?.trim();
        self.headings
            .iter()
            .find(|heading| heading.slug == name || heading.title == name)
            .or_else(|| {
                let slug = slugify(name);
                self.headings.iter().find(|heading| heading.slug == slug)
            })
    }
}

/// 与整篇解析的结果相同。
///
/// 解析器处理表格的时间随单次输入中的单元格总数平方增长，因此长文档分段解析。
pub(crate) fn parse(source: &str) -> Option<Node> {
    parse_in_pieces(source).or_else(|| parse_whole(source))
}

const PIECE_BYTES: usize = 8 * 1024;

fn parse_in_pieces(source: &str) -> Option<Node> {
    // 链接与脚注的定义对整篇生效。
    if source.len() <= PIECE_BYTES || source.contains("]:") {
        return None;
    }
    let mut merged: Option<Node> = None;
    let (mut start, mut lines) = (0, 0);
    while start < source.len() {
        let end = piece_end(source, start)?;
        let piece = &source[start..end];
        let mut tree = parse_whole(piece)?;
        if end < source.len() && ends_inside_fence(&tree, piece) {
            return None;
        }
        shift(&mut tree, start, lines);
        match &mut merged {
            None => merged = Some(tree),
            Some(root) => {
                if let (Some(whole), Some(added)) = (root.position_mut(), tree.position()) {
                    whole.end = added.end.clone();
                }
                root.children_mut()?.append(tree.children_mut()?);
            }
        }
        lines += piece.matches('\n').count();
        start = end;
    }
    merged
}

/// 空行之后、行首为普通文字、标题或表格的位置，此前的列表与引用必然已经结束。
fn piece_end(source: &str, start: usize) -> Option<usize> {
    let mut offset = start;
    let mut after_blank = false;
    let mut front_matter = match &source[start..] {
        rest if start == 0 && rest.starts_with("---") => Some("---"),
        rest if start == 0 && rest.starts_with("+++") => Some("+++"),
        _ => None,
    };
    for line in source[start..].split_inclusive('\n') {
        let text = line.trim_end();
        if let Some(fence) = front_matter {
            if offset > start && text == fence {
                front_matter = None;
            }
        } else if after_blank
            && offset - start >= PIECE_BYTES
            && text.starts_with(|first: char| first == '#' || first == '|' || first.is_alphabetic())
        {
            return Some(offset);
        }
        after_blank = text.is_empty();
        offset += line.len();
    }
    // 没有结束的 Front Matter 会按普通内容解析。
    front_matter.is_none().then_some(source.len())
}

fn ends_inside_fence(tree: &Node, source: &str) -> bool {
    let mut last = tree;
    while let Some(child) = last.children().and_then(|children| children.last()) {
        last = child;
    }
    let (Node::Code(_) | Node::Math(_)) = last else {
        return false;
    };
    let Some(block) = range(last).map(|range| &source[range]) else {
        return true;
    };
    match last {
        Node::Code(_) => block.starts_with(['`', '~']) && !is_closed(block),
        _ => block.lines().count() < 2 || !block.trim_end().ends_with("$$"),
    }
}

fn shift(node: &mut Node, offset: usize, lines: usize) {
    if let Some(position) = node.position_mut() {
        for point in [&mut position.start, &mut position.end] {
            point.offset += offset;
            point.line += lines;
        }
    }
    for child in node.children_mut().into_iter().flatten() {
        shift(child, offset, lines);
    }
}

/// 解析选项必须与阅读器一致。
fn parse_whole(source: &str) -> Option<Node> {
    let mut options = ParseOptions::gfm();
    options.constructs.frontmatter = true;
    options.constructs.math_text = true;
    options.constructs.math_flow = true;
    options.constructs.html_flow = false;
    options.constructs.html_text = false;
    markdown::to_mdast(source, &options).ok()
}

struct Rewriter<'a> {
    source: &'a str,
    resolve_image: &'a dyn Fn(&str) -> ImageResult,
    definitions: HashMap<String, String>,
    outgoing: Vec<(String, String)>,
    replacements: Vec<(Range<usize>, String)>,
    images: HashMap<String, PathBuf>,
    rejected: HashMap<String, &'static str>,
}

impl Rewriter<'_> {
    /// 同一张图片可能出现多次，只检查一次。
    fn image(&mut self, url: &str) -> Result<(), &'static str> {
        if self.images.contains_key(url) {
            return Ok(());
        }
        if let Some(reason) = self.rejected.get(url) {
            return Err(reason);
        }
        match (self.resolve_image)(url) {
            Ok(path) => {
                self.images.insert(url.to_owned(), path);
                Ok(())
            }
            Err(reason) => {
                self.rejected.insert(url.to_owned(), reason);
                Err(reason)
            }
        }
    }

    fn collect_definitions(&mut self, node: &Node) {
        if let Node::Definition(definition) = node {
            self.definitions
                .entry(definition.identifier.clone())
                .or_insert_with(|| definition.url.clone());
        }
        for child in node.children().into_iter().flatten() {
            self.collect_definitions(child);
        }
    }

    fn visit(&mut self, node: &Node) {
        match node {
            Node::Text(_) => {
                if let Some(range) = range(node) {
                    self.rewrite_wiki_links(range);
                }
            }
            Node::Image(image) => self.check_image(node, &image.url, &image.alt),
            Node::ImageReference(image) => {
                if let Some(url) = self.definitions.get(&image.identifier).cloned() {
                    self.check_image(node, &url, &image.alt);
                }
            }
            // 链接文字里不能再嵌套链接。
            Node::Link(_) | Node::LinkReference(_) => {
                for child in node.children().into_iter().flatten() {
                    if !matches!(child, Node::Text(_)) {
                        self.visit(child);
                    }
                }
            }
            _ => {
                for child in node.children().into_iter().flatten() {
                    self.visit(child);
                }
            }
        }
    }

    fn check_image(&mut self, node: &Node, url: &str, alt: &str) {
        let Some(range) = range(node) else { return };
        if let Err(reason) = self.image(url) {
            self.replacements.push((range, placeholder(reason, alt)));
        }
    }

    fn rewrite_wiki_links(&mut self, range: Range<usize>) {
        let text = &self.source[range.clone()];
        let mut position = 0;
        while let Some(open) = text[position..].find("[[").map(|index| position + index) {
            let Some(close) = text[open..].find("]]").map(|index| open + index) else {
                return;
            };
            let inner = &text[open + 2..close];
            if inner.trim().is_empty()
                || inner.contains(['\n', '['])
                || text[..open].ends_with('\\')
            {
                position = open + 2;
                continue;
            }
            position = close + 2;
            // 表格中的分隔符写作 `\|`。
            let (target, label) = match inner.split_once('|') {
                Some((target, label)) => (target.trim_end_matches('\\'), Some(label)),
                None => (inner, None),
            };
            let target = target.trim();
            let url = format!("{WIKI_SCHEME}{}", utf8_percent_encode(target, LINK_ESCAPES));
            let embedded = text[..open].ends_with('!');
            let file = target.split('#').next().unwrap_or(target);
            let start = open - usize::from(embedded);
            let replacement = if embedded && is_image(Path::new(file)) {
                match self.image(&url) {
                    Ok(()) => format!("![{}]({url})", escape(file)),
                    Err(reason) => placeholder(reason, file),
                }
            } else {
                if self.outgoing.len() < 24
                    && !file.is_empty()
                    && target.len() <= 1024
                    && !is_image(Path::new(file))
                    && !self.outgoing.iter().any(|(_, known)| known == &url)
                {
                    self.outgoing.push((target.to_owned(), url.clone()));
                }
                format!("[{}]({url})", escape(label.unwrap_or(target).trim()))
            };
            self.replacements
                .push((range.start + start..range.start + position, replacement));
        }
    }

    /// `> [!note]- 标题` 改写为 `> [!note]` 加一段粗体标题。
    fn rewrite_callout(&mut self, node: &Node) {
        let Node::Blockquote(_) = node else { return };
        let Some(quote) = range(node) else { return };
        let line_end = self.source[quote.clone()]
            .find(['\r', '\n'])
            .map_or(quote.end, |index| quote.start + index);
        let line = &self.source[quote.start..line_end];
        let Some(marker) = line.find("[!") else {
            return;
        };
        if !line[..marker].chars().all(|c| "> \t".contains(c)) {
            return;
        }
        let Some(close) = line[marker..].find(']').map(|index| marker + index) else {
            return;
        };
        let name = line[marker + 2..close].to_ascii_lowercase();
        if !CALLOUTS.iter().any(|(known, _)| *known == name) {
            return;
        }
        let rest = line[close + 1..].trim_start_matches(['+', '-']);
        let title = rest.trim();
        let after = quote.start + close + 1;
        if title.is_empty() {
            if after < line_end {
                self.replacements.push((after..line_end, String::new()));
            }
            return;
        }
        let title_start = line_end - rest.trim_start().len();
        self.replacements
            .push((after..title_start, "\n> **".to_owned()));
        self.replacements
            .push((title_start + title.len()..line_end, "**\n>".to_owned()));
    }
}

pub(crate) fn range(node: &Node) -> Option<Range<usize>> {
    let position = node.position()?;
    Some(position.start.offset..position.end.offset)
}

fn placeholder(reason: &str, alt: &str) -> String {
    if alt.is_empty() {
        format!("\\[{reason}\\]")
    } else {
        format!("\\[{reason}：{}\\]", escape(alt))
    }
}

fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        if matches!(character, '\n' | '\r') {
            escaped.push(' ');
            continue;
        }
        if "\\`*_[]<>|~!$".contains(character) {
            escaped.push('\\');
        }
        escaped.push(character);
    }
    escaped
}

/// 改写内容之外的原文位置在显示文本中的位置。
fn display_offset(edits: &[Edit], offset: usize) -> usize {
    let next = edits.partition_point(|edit| edit.source.end <= offset);
    if let Some(edit) = edits.get(next)
        && edit.source.start < offset
    {
        return edit.display.start;
    }
    match next.checked_sub(1).map(|index| &edits[index]) {
        Some(edit) => edit.display.end + (offset - edit.source.end),
        None => offset,
    }
}

/// 不超过这么多字节的代码行在最窄的正文中也能显示完整。
const SHORT_LINE: usize = 30;

fn collect_wide_blocks(node: &Node, source: &str, blocks: &mut Vec<WideBlock>) {
    let Some(range) = range(node) else {
        return;
    };
    let (code, ends) = match node {
        Node::Code(_) => {
            let mut start = range.start;
            let longest = source[range.clone()]
                .split_inclusive('\n')
                .map(|line| {
                    let text = line.trim_end();
                    let end = start + text.len();
                    start += line.len();
                    (text.len(), end)
                })
                .filter(|(length, _)| *length > SHORT_LINE)
                .max_by_key(|(length, _)| *length);
            (true, longest.map(|(_, end)| end).into_iter().collect())
        }
        Node::Table(table) => {
            let last_text = |row: &Node| {
                let cell = row.children()?.last()?;
                self::range(cell.children()?.last()?).map(|range| range.end)
            };
            (false, table.children.iter().filter_map(last_text).collect())
        }
        _ => {
            for child in node.children().into_iter().flatten() {
                collect_wide_blocks(child, source, blocks);
            }
            return;
        }
    };
    let ends: Vec<_> = ends;
    if !ends.is_empty() {
        blocks.push(WideBlock { code, ends, range });
    }
}

fn collect_headings(node: &Node, titles: &mut Vec<(u8, String, Range<usize>)>) {
    if let Node::Heading(heading) = node {
        if let Some(range) = range(node) {
            titles.push((heading.depth, node.to_string(), range));
        }
        return;
    }
    for child in node.children().into_iter().flatten() {
        collect_headings(child, titles);
    }
}

fn outline(titles: Vec<(u8, String, Range<usize>)>) -> Vec<Heading> {
    let mut used: HashMap<String, usize> = HashMap::new();
    titles
        .into_iter()
        .map(|(level, title, range)| {
            let base = slugify(&title);
            let count = used.entry(base.clone()).or_default();
            let slug = if *count == 0 {
                base
            } else {
                format!("{base}-{count}")
            };
            *count += 1;
            Heading {
                level,
                title,
                slug,
                range,
            }
        })
        .collect()
}

fn slugify(title: &str) -> String {
    title
        .trim()
        .to_lowercase()
        .chars()
        .filter_map(|character| match character {
            ' ' => Some('-'),
            '-' | '_' => Some(character),
            _ => character.is_alphanumeric().then_some(character),
        })
        .collect()
}

/// 原始 HTML 的位置。阅读器关闭了 HTML 语法，因此另行解析。
pub(crate) fn html(source: &str) -> Vec<Range<usize>> {
    fn collect(node: &Node, found: &mut Vec<Range<usize>>) {
        if matches!(node, Node::Html(_)) {
            found.extend(range(node));
        }
        for child in node.children().into_iter().flatten() {
            collect(child, found);
        }
    }
    let mut options = ParseOptions::gfm();
    options.constructs.frontmatter = true;
    options.constructs.math_text = true;
    options.constructs.math_flow = true;
    let mut found = Vec::new();
    if let Ok(tree) = markdown::to_mdast(source, &options) {
        collect(&tree, &mut found);
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prepare(source: &str) -> Document {
        Document::prepare(source.to_owned(), |url| {
            if url.starts_with("http") {
                Err("远程图片未加载")
            } else {
                Ok(PathBuf::from(url))
            }
        })
    }

    #[test]
    fn rewrites_wiki_links_outside_code() {
        let document = prepare("见 [[笔记 A#标题|别名]]，`[[代码]]`\n\n```\n[[代码块]]\n```\n");
        assert_eq!(
            document.display,
            "见 [别名](tenon-wiki:%E7%AC%94%E8%AE%B0%20A#%E6%A0%87%E9%A2%98)，`[[代码]]`\n\n```\n[[代码块]]\n```\n"
        );
    }

    #[test]
    fn outgoing_links_keep_targets_and_exclude_duplicates_code_and_images() {
        let document =
            prepare("[[索引|入口]] [[索引]] [[章节#概念]] `[[示例]]` ![[图.png]] [[#本节]]");
        let targets: Vec<_> = document
            .outgoing
            .iter()
            .map(|(name, _)| name.as_str())
            .collect();
        assert_eq!(targets, ["索引", "章节#概念"]);
        assert!(
            document
                .outgoing
                .iter()
                .all(|(_, url)| document.display.contains(url))
        );
    }

    #[test]
    fn rewrites_wiki_links_in_tables_and_embeds() {
        let document = prepare("| a |\n|---|\n| [[b\\|c]] |\n\n![[图.png]] ![[笔记]]\n");
        assert!(document.display.contains("| [c](tenon-wiki:b) |"));
        assert!(document.display.contains("![图.png](tenon-wiki:"));
        assert!(document.display.contains(" [笔记](tenon-wiki:"));
        assert_eq!(document.images.len(), 1);
    }

    #[test]
    fn replaces_rejected_images_with_text() {
        let document = prepare("![a*b](https://x/y.png) ![c][r]\n\n[r]: local.png\n");
        assert!(
            document
                .display
                .starts_with("\\[远程图片未加载：a\\*b\\] ![c][r]")
        );
        assert_eq!(document.images["local.png"], PathBuf::from("local.png"));
    }

    #[test]
    fn moves_callout_titles_into_the_body() {
        assert_eq!(
            prepare("> [!Warning]- 当心\n> 正文\n").display,
            "> [!Warning]\n> **当心**\n>\n> 正文\n"
        );
        assert_eq!(
            prepare("> [!note]\n> 正文\n").display,
            "> [!note]\n> 正文\n"
        );
        let unknown = "> [!自定义] 标题\n";
        assert_eq!(prepare(unknown).display, unknown);
    }

    #[test]
    fn maps_display_ranges_back_to_the_source() {
        let source = "前 [[目标|别名]] 后\n";
        let document = prepare(source);
        let map = |text: &str| {
            let start = document.display.find(text).unwrap();
            &document.source[document.source_range(start..start + text.len())]
        };
        assert_eq!(map("前"), "前");
        assert_eq!(map("别名"), "[[目标|别名]]");
        assert_eq!(map("后"), "后");
        assert_eq!(
            document.source_range(0..document.display.len()),
            0..source.len()
        );
        assert_eq!(document.source, source);
    }

    #[test]
    fn the_opening_ends_before_a_top_level_heading() {
        let document = prepare("# 甲\n\n正文\n\n> ## 引用\n\n# 乙\n\n正文\n");
        assert_eq!(document.opening(40), Some("# 甲\n\n正文\n\n> ## 引用\n\n"));
        assert_eq!(document.opening(3), None);
        assert_eq!(document.opening(1_000), None);
    }

    #[test]
    fn headings_follow_rewritten_text() {
        let document = prepare("[[甲]]\n\n# 见 [[乙|别名]]\n\n[[丙]]\n\n## 末尾\n");
        let headings: Vec<_> = document
            .headings
            .iter()
            .map(|heading| {
                (
                    heading.title.as_str(),
                    &document.display[heading.range.clone()],
                )
            })
            .collect();
        assert_eq!(headings[0].0, "见 别名");
        assert!(headings[0].1.starts_with("# 见 ["));
        assert_eq!(headings[1], ("末尾", "## 末尾"));
    }

    #[test]
    fn builds_an_outline_with_unique_anchors() {
        let document = prepare("---\ntitle: x\n---\n# 标题 `A`!\n\n## B\n\n## B\n");
        let slugs: Vec<_> = document
            .headings
            .iter()
            .map(|heading| (heading.level, heading.slug.as_str()))
            .collect();
        assert_eq!(slugs, [(1, "标题-a"), (2, "b"), (2, "b-1")]);
        assert_eq!(document.heading("标题 A!").unwrap().level, 1);
        assert_eq!(document.heading("上级#B").unwrap().slug, "b");
    }

    #[test]
    fn parsing_in_pieces_gives_the_same_tree() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures");
        let mut fixtures = Vec::new();
        let mut pending = vec![root];
        while let Some(directory) = pending.pop() {
            for entry in std::fs::read_dir(directory).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    pending.push(path);
                } else if path.extension().is_some_and(|extension| extension == "md") {
                    fixtures.extend(read_document(&path));
                }
            }
        }
        let long = "填充 *文字* 与 `代码`。\n\n".repeat(260);
        let table = "| 甲 | 乙 |\n|---|---|\n| 1 | **2** |\n";
        let samples = [
            "- 项目\n\n  续行\n\n",
            "- 项目\n\n  ```\n  没有结束\n\n",
            "> 引用\n惰性续行\n\n",
            "1. 甲\n\n\n2. 乙\n\n",
            "```\n代码\n\n# 不是标题\n\n",
            "~~~\n代码\n\n# 不是标题\n~~~\n\n",
            "$$\nx\n\n# 不是标题\n\n",
            "$$\nx\n\n# 不是标题\n$$\n\n",
            "    缩进代码\n\n",
            "[^1] 与 [名]\n\n",
            table,
        ];
        for sample in &fixtures {
            let text = format!("{long}{sample}\n\n{long}{sample}");
            assert_eq!(parse(&text), parse_whole(&text), "{sample}");
        }
        for sample in samples {
            for text in [
                format!("{long}{sample}\n\n{long}{sample}"),
                format!("{sample}\n\n{long}{table}\n\n# 标题\n\n{long}"),
                format!("---\na: 1\n\nb: 2\n{long}---\n\n{sample}\n\n{long}"),
                format!("---\n\n{long}{sample}\n\n{long}"),
                format!("[名]: a.md\n\n{long}{sample}\n\n{long}"),
            ] {
                for text in [text.replace('\n', "\r\n"), text] {
                    assert_eq!(parse(&text), parse_whole(&text), "{sample}");
                }
            }
        }
        assert!(parse_in_pieces(&long).is_some());
    }

    #[test]
    fn a_repeated_image_is_checked_once() {
        let checked = std::cell::Cell::new(0);
        let document = Document::prepare("![](a.png) ![[b.png]]\n\n".repeat(50), |url| {
            checked.set(checked.get() + 1);
            if url == "a.png" {
                Ok("a.png".into())
            } else {
                Err("找不到图片")
            }
        });
        assert_eq!(checked.get(), 2);
        assert_eq!(document.display.matches("找不到图片").count(), 50);
    }
}
