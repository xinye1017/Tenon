//! 把网页与富文本转换为 Markdown。只读取结构与文字，不执行脚本，不请求资源。

use std::{
    cell::RefCell,
    collections::HashMap,
    rc::Rc,
    time::{Duration, Instant},
};

use html5ever::{parse_document, tendril::TendrilSink as _};
use markup5ever_rcdom::{Handle, Node, NodeData, RcDom};
use url::Url;

/// 更深的嵌套只会出现在恶意页面中，忽略而不是耗尽线程栈。
const MAX_DEPTH: usize = 200;
/// 少于这些字时，页面多半需要登录或脚本才能显示。
const MIN_ARTICLE_CHARS: usize = 80;

const PARSE_CHUNK: usize = 16 * 1024;
const MAX_PARSE_TIME: Duration = Duration::from_secs(5);

const SKIPPED: &[&str] = &[
    "script", "style", "noscript", "template", "svg", "math", "iframe", "object", "embed", "head",
    "button", "input", "select", "textarea", "dialog", "canvas", "video", "audio",
];
const NOT_CONTENT: &[&str] = &["nav", "footer", "aside", "form", "menu"];
const BLOCKS: &[&str] = &[
    "p",
    "div",
    "section",
    "article",
    "main",
    "header",
    "figure",
    "figcaption",
    "address",
    "details",
    "summary",
    "dl",
    "dt",
    "dd",
    "body",
    "html",
    "center",
    "fieldset",
    "nav",
    "footer",
    "aside",
    "form",
    "menu",
];

#[derive(Debug, PartialEq, Eq)]
pub struct Article {
    pub title: Option<String>,
    pub markdown: String,
}

/// 提取正文。没有足够的正文时返回 `None`。
pub fn article(html: &str, base: &str) -> Option<Article> {
    let dom = parse(html)?;
    let mut writer = Writer::new(Some(base), true);
    let root = main_content(&dom.document)?;
    writer.children(&root, 0);
    let markdown = writer.finish();
    if visible_length(&markdown) < MIN_ARTICLE_CHARS {
        return None;
    }
    let title = find(&dom.document, "title", 0).map(|node| collapse(&text(&node, 0)));
    Some(Article {
        title: title.filter(|title| !title.is_empty()),
        markdown,
    })
}

/// 正文的字数，不含链接地址。
fn visible_length(markdown: &str) -> usize {
    let count = |text: &str| text.chars().filter(|c| !c.is_whitespace()).count();
    let mut parts = markdown.split("](");
    let first = parts.next().map_or(0, count);
    let rest = parts.map(|part| part.split_once(')').map_or(0, |(_, text)| count(text)));
    first + rest.sum::<usize>()
}

/// 转换用户选中的片段。结构过于复杂时返回 `None`。
pub fn fragment(html: &str, base: Option<&str>) -> Option<String> {
    let dom = parse(html)?;
    let mut writer = Writer::new(base, false);
    writer.children(&dom.document, 0);
    Some(writer.finish())
}

/// 纯文本按原样分行，转义会被当作格式的字符。
pub fn plain(text: &str) -> String {
    let mut writer = Writer::new(None, false);
    for line in text.lines() {
        if line.trim().is_empty() {
            writer.flush();
            continue;
        }
        if !writer.inline.get_mut().is_empty() {
            writer.inline.get_mut().push_str("  \n");
        }
        writer.text(line);
    }
    writer.finish()
}

/// 解析器处理极深的嵌套时耗时按平方增长，因此分块送入并限时。
fn parse(html: &str) -> Option<RcDom> {
    let started = Instant::now();
    let mut parser = parse_document(RcDom::default(), Default::default());
    let mut rest = html;
    while !rest.is_empty() {
        if started.elapsed() > MAX_PARSE_TIME {
            return None;
        }
        let (chunk, remaining) =
            rest.split_at(rest.floor_char_boundary(PARSE_CHUNK.min(rest.len())));
        parser.process(chunk.into());
        rest = remaining;
    }
    Some(parser.finish())
}

fn tag(node: &Node) -> Option<&str> {
    match &node.data {
        NodeData::Element { name, .. } => Some(&name.local),
        _ => None,
    }
}

fn attribute(node: &Node, wanted: &str) -> Option<String> {
    let NodeData::Element { attrs, .. } = &node.data else {
        return None;
    };
    let attrs = attrs.borrow();
    let found = attrs.iter().find(|attr| &*attr.name.local == wanted)?;
    Some(found.value.to_string())
}

fn is_hidden(node: &Node) -> bool {
    attribute(node, "hidden").is_some()
        || attribute(node, "aria-hidden").is_some_and(|value| value == "true")
}

fn text(node: &Handle, depth: usize) -> String {
    if let NodeData::Text { contents } = &node.data {
        return contents.borrow().to_string();
    }
    let skipped = tag(node).is_some_and(|tag| SKIPPED.contains(&tag));
    if skipped || depth > MAX_DEPTH {
        return String::new();
    }
    let children = node.children.borrow();
    children
        .iter()
        .map(|child| text(child, depth + 1))
        .collect()
}

fn collapse(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn find(node: &Handle, wanted: &str, depth: usize) -> Option<Handle> {
    if tag(node) == Some(wanted) {
        return Some(node.clone());
    }
    if depth > MAX_DEPTH {
        return None;
    }
    let children = node.children.borrow();
    children
        .iter()
        .find_map(|child| find(child, wanted, depth + 1))
}

/// 优先用页面自己标出的正文，否则选择直接包含段落文字最多的容器。
fn main_content(document: &Handle) -> Option<Handle> {
    let mut search = Search::default();
    search.visit(document, None, None, 0);
    let marked = search.marked.into_iter().max_by_key(|(length, _)| *length);
    if let Some((length, node)) = marked
        && length >= MIN_ARTICLE_CHARS
    {
        return Some(node);
    }
    let best = search.scores.into_values().max_by_key(|(score, _)| *score);
    best.map(|(_, node)| node)
        .or_else(|| find(document, "body", 0))
}

#[derive(Default)]
struct Search {
    marked: Vec<(usize, Handle)>,
    scores: HashMap<*const Node, (usize, Handle)>,
}

impl Search {
    fn visit(
        &mut self,
        node: &Handle,
        parent: Option<&Handle>,
        grandparent: Option<&Handle>,
        depth: usize,
    ) {
        let name = tag(node);
        let ignored = name.is_some_and(|tag| SKIPPED.contains(&tag) || NOT_CONTENT.contains(&tag));
        if ignored && name != Some("head") || depth > MAX_DEPTH || is_hidden(node) {
            return;
        }
        let role = attribute(node, "role");
        if matches!(name, Some("article" | "main")) || role.as_deref() == Some("main") {
            self.marked
                .push((collapse(&text(node, 0)).chars().count(), node.clone()));
        }
        if matches!(name, Some("p" | "pre" | "li" | "blockquote")) {
            let length = collapse(&text(node, 0)).chars().count();
            for (container, share) in [(parent, 1), (grandparent, 2)] {
                if let Some(container) = container {
                    let entry = self.scores.entry(Rc::as_ptr(container));
                    entry.or_insert((0, container.clone())).0 += length / share;
                }
            }
        }
        for child in node.children.borrow().iter() {
            self.visit(child, Some(node), parent, depth + 1);
        }
    }
}

/// 段落之间用空行分隔；`inline` 收集当前段落。
struct Writer {
    base: Option<Url>,
    article: bool,
    blocks: Vec<String>,
    inline: RefCell<String>,
}

impl Writer {
    fn new(base: Option<&str>, article: bool) -> Self {
        Self {
            base: base.and_then(|base| Url::parse(base).ok()),
            article,
            blocks: Vec::new(),
            inline: RefCell::default(),
        }
    }

    fn nested(&self) -> Self {
        Self {
            base: self.base.clone(),
            article: self.article,
            blocks: Vec::new(),
            inline: RefCell::default(),
        }
    }

    fn finish(mut self) -> String {
        self.flush();
        let mut markdown = self.blocks.join("\n\n");
        if !markdown.is_empty() {
            markdown.push('\n');
        }
        markdown
    }

    fn flush(&mut self) {
        let text = self.inline.take();
        // 文字中的空白已经合并，行尾的两个空格只来自换行。
        let lines = text.lines().map(|line| {
            let end = if line.ends_with("  ") { "  " } else { "" };
            format!("{}{end}", line.trim())
        });
        let lines: Vec<_> = lines.collect();
        let text = lines.join("\n");
        let text = text.trim();
        if !text.is_empty() {
            self.blocks.push(escape_start(text));
        }
    }

    fn render(&self, node: &Handle, depth: usize) -> String {
        let mut nested = self.nested();
        nested.children(node, depth + 1);
        nested.finish().trim_end().to_owned()
    }

    fn children(&mut self, node: &Handle, depth: usize) {
        for child in node.children.borrow().iter() {
            self.node(child, depth + 1);
        }
    }

    fn node(&mut self, node: &Handle, depth: usize) {
        if depth > MAX_DEPTH {
            return;
        }
        if let NodeData::Text { contents } = &node.data {
            return self.text(&contents.borrow());
        }
        let Some(tag) = tag(node) else { return };
        let skipped = SKIPPED.contains(&tag) || (self.article && NOT_CONTENT.contains(&tag));
        if skipped || is_hidden(node) {
            return;
        }
        match tag {
            "br" => self.inline.get_mut().push_str("  \n"),
            "hr" => self.block("---".into()),
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                let level = usize::from(tag.as_bytes()[1] - b'0');
                let title = self.render(node, depth).replace('\n', " ");
                if !title.is_empty() {
                    self.block(format!("{} {title}", "#".repeat(level)));
                }
            }
            "pre" => self.code(node),
            "blockquote" => {
                let content = self.render(node, depth);
                let lines: Vec<_> = content.lines().map(|line| format!("> {line}")).collect();
                self.block(lines.join("\n").replace("> \n", ">\n"));
            }
            "ul" | "ol" => self.list(node, tag == "ol", depth),
            "table" => self.table(node, depth),
            "a" => self.link(node, depth),
            "img" => self.image(node),
            "strong" | "b" => self.wrap(node, "**", depth),
            "em" | "i" => self.wrap(node, "*", depth),
            "del" | "s" => self.wrap(node, "~~", depth),
            "code" | "kbd" | "samp" => {
                let code = collapse(&text(node, 0));
                if !code.is_empty() {
                    let fence = "`".repeat(longest_run(&code) + 1);
                    let space = if code.contains('`') { " " } else { "" };
                    let code = format!("{fence}{space}{code}{space}{fence}");
                    self.inline.get_mut().push_str(&code);
                }
            }
            _ if BLOCKS.contains(&tag) => {
                self.flush();
                self.children(node, depth);
                self.flush();
            }
            _ => self.children(node, depth),
        }
    }

    fn block(&mut self, text: String) {
        self.flush();
        if !text.is_empty() {
            self.blocks.push(text);
        }
    }

    fn text(&mut self, text: &str) {
        let inline = self.inline.get_mut();
        for character in text.chars() {
            if character.is_whitespace() {
                if !inline.is_empty() && !inline.ends_with([' ', '\n']) {
                    inline.push(' ');
                }
                continue;
            }
            if matches!(character, '\\' | '`' | '*' | '_' | '[' | ']' | '<') {
                inline.push('\\');
            }
            inline.push(character);
        }
    }

    fn wrap(&mut self, node: &Handle, mark: &str, depth: usize) {
        let content = self.render(node, depth);
        // 跨段的强调在 Markdown 中无法表示，只保留文字。
        let text = if content.contains('\n') || content.is_empty() {
            content
        } else {
            format!("{mark}{content}{mark}")
        };
        self.inline.get_mut().push_str(&text);
    }

    fn resolve(&self, address: &str) -> Option<String> {
        let url = match &self.base {
            Some(base) => base.join(address.trim()).ok()?,
            None => Url::parse(address.trim()).ok()?,
        };
        let allowed = matches!(url.scheme(), "http" | "https" | "mailto");
        allowed.then(|| url.as_str().replace('(', "%28").replace(')', "%29"))
    }

    fn link(&mut self, node: &Handle, depth: usize) {
        let content = self.render(node, depth);
        let target = attribute(node, "href").and_then(|href| self.resolve(&href));
        let text = match target {
            Some(url) if !content.is_empty() && !content.contains("\n\n") => {
                format!("[{}]({url})", content.replace('\n', " "))
            }
            _ => content,
        };
        self.inline.get_mut().push_str(&text);
    }

    fn image(&mut self, node: &Handle) {
        let source = attribute(node, "src").and_then(|source| self.resolve(&source));
        if let Some(url) = source {
            let alt = collapse(&attribute(node, "alt").unwrap_or_default());
            let alt = alt.replace(['[', ']', '\\'], " ");
            self.inline.get_mut().push_str(&format!("![{alt}]({url})"));
        }
    }
}

impl Writer {
    fn code(&mut self, node: &Handle) {
        let code = text(node, 0);
        let code = code.trim_end().trim_start_matches(['\r', '\n']);
        if code.is_empty() {
            return;
        }
        let class = find(node, "code", 0)
            .and_then(|code| attribute(&code, "class"))
            .or_else(|| attribute(node, "class"))
            .unwrap_or_default();
        let language = class
            .split_whitespace()
            .find_map(|name| {
                name.strip_prefix("language-")
                    .or(name.strip_prefix("lang-"))
            })
            .filter(|name| {
                name.chars()
                    .all(|c| c.is_ascii_alphanumeric() || "+-#".contains(c))
            })
            .unwrap_or_default();
        let fence = "`".repeat((longest_run(code) + 1).max(3));
        self.block(format!("{fence}{language}\n{code}\n{fence}"));
    }

    fn list(&mut self, node: &Handle, ordered: bool, depth: usize) {
        let start = attribute(node, "start").and_then(|start| start.parse::<u32>().ok());
        let mut number = start.unwrap_or(1);
        let mut items = Vec::new();
        for child in node.children.borrow().iter() {
            if tag(child) != Some("li") {
                continue;
            }
            let marker = if ordered {
                format!("{number}. ")
            } else {
                "- ".into()
            };
            number = number.saturating_add(1);
            let content = self.render(child, depth);
            let indent = " ".repeat(marker.len());
            let lines = content
                .lines()
                .enumerate()
                .map(|(index, line)| match index {
                    0 => format!("{marker}{line}"),
                    _ if line.is_empty() => String::new(),
                    _ => format!("{indent}{line}"),
                });
            items.push(lines.collect::<Vec<_>>().join("\n"));
        }
        items.retain(|item| !item.is_empty());
        self.block(items.join("\n"));
    }

    fn table(&mut self, node: &Handle, depth: usize) {
        let mut rows = Vec::new();
        self.rows(node, depth, &mut rows);
        let width = rows.iter().map(Vec::len).max().unwrap_or(0);
        // 单列的表格几乎都用于布局。
        if width < 2 {
            self.flush();
            return self.children(node, depth);
        }
        let mut lines: Vec<_> = rows
            .into_iter()
            .map(|mut row| {
                row.resize(width, String::new());
                format!("| {} |", row.join(" | "))
            })
            .collect();
        lines.insert(1, format!("|{}", " --- |".repeat(width)));
        self.block(lines.join("\n"));
    }

    fn rows(&self, node: &Handle, depth: usize, rows: &mut Vec<Vec<String>>) {
        for child in node.children.borrow().iter() {
            match tag(child) {
                Some("tr") => {
                    let cells = child.children.borrow();
                    let cells = cells
                        .iter()
                        .filter(|cell| matches!(tag(cell), Some("td" | "th")))
                        .map(|cell| {
                            let content = self.render(cell, depth + 1);
                            collapse(&content).replace('|', "\\|")
                        });
                    rows.push(cells.collect());
                }
                Some("thead" | "tbody" | "tfoot") if depth < MAX_DEPTH => {
                    self.rows(child, depth + 1, rows);
                }
                _ => {}
            }
        }
    }
}

/// 行首的 `#`、`-`、`1.` 等会被当作标题或列表。
fn escape_start(text: &str) -> String {
    let lines = text.lines().map(|line| {
        let digits = line.trim_start_matches(|c: char| c.is_ascii_digit());
        let marker = line.len() - digits.len();
        if marker > 0 && digits.starts_with(['.', ')']) {
            return format!("{}\\{digits}", &line[..marker]);
        }
        match line.chars().next() {
            Some('#' | '>' | '+' | '-' | '=' | '~' | '|') => format!("\\{line}"),
            _ => line.to_owned(),
        }
    });
    lines.collect::<Vec<_>>().join("\n")
}

fn longest_run(text: &str) -> usize {
    text.split(|character| character != '`')
        .map(str::len)
        .max()
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_structure_and_drops_scripts() {
        let html = "<h2>标题</h2><p>看<b>重点</b>与<a href='/x(1)'>链接</a><script>alert(1)</script>\
            <a href='javascript:alert(1)'>坏</a></p><ol start=3><li>甲<ul><li>子</li></ul></li><li>乙</li></ol>\
            <pre><code class='hljs language-rust'>let a = `1`;\n</code></pre>\
            <table><tr><th>a</th><th>b</th></tr><tr><td>1|2</td><td>3</td></tr></table>";
        let markdown = fragment(html, Some("https://a.cn/b/")).unwrap();
        let expected = "## 标题\n\n看**重点**与[链接](https://a.cn/x%281%29)坏\n\n\
            3. 甲\n\n   - 子\n4. 乙\n\n```rust\nlet a = `1`;\n```\n\n\
            | a | b |\n| --- | --- |\n| 1\\|2 | 3 |\n";
        assert_eq!(markdown, expected);
        assert_eq!(
            fragment("# 不是标题 &lt;b&gt;", None).unwrap(),
            "\\# 不是标题 \\<b>\n"
        );
    }

    #[test]
    fn plain_text_keeps_its_lines() {
        assert_eq!(plain("a*b\r\n- c\r\n\r\n\r\nd"), "a\\*b  \n\\- c\n\nd\n");
    }

    #[test]
    fn finds_the_article_among_navigation() {
        let body = "正文段落说明榫卯结构如何承受拉力。".repeat(8);
        let html = format!(
            "<title> 榫 卯 </title><nav><p>{}</p></nav><div><p>{body}</p><p>第二段</p></div><footer>版权</footer>",
            "导航".repeat(300)
        );
        let article = article(&html, "https://a.cn/").unwrap();
        assert_eq!(article.title.as_deref(), Some("榫 卯"));
        assert_eq!(article.markdown, format!("{body}\n\n第二段\n"));
    }

    #[test]
    fn pages_without_text_or_with_extreme_nesting_are_rejected() {
        assert_eq!(
            article("<div id=app></div><script>x()</script>", "https://a.cn/"),
            None
        );
        let login = format!(
            "<main><p>New here? <a href='/{}'>Sign up</a></p></main>",
            "a".repeat(200)
        );
        assert_eq!(article(&login, "https://a.cn/"), None);
        let deep = "<div>".repeat(100_000);
        assert_eq!(article(&deep, "https://a.cn/"), None);
    }
}
