use std::{
    collections::HashMap,
    ops::Range,
    path::{Path, PathBuf},
};

use markdown::{ParseOptions, mdast::Node};
use serde::Serialize;

use crate::{
    Result,
    document::read_document,
    interactive::{self, Fault, Problem},
    links::{LinkTarget, resolve_image, resolve_link},
    markdown::{CALLOUTS, Document, parse, range},
    workspace::Workspace,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    /// 读者无法得到作者想要的内容，例如失效链接。
    Error,
    /// 可以阅读，但显示方式可能与预期不同。
    Warning,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Issue {
    pub severity: Severity,
    pub code: &'static str,
    pub message: String,
    /// 从 1 开始；列按 Unicode 字符计。
    pub line: usize,
    pub column: usize,
    /// 问题出在 `tenon-ui` 围栏中时，说明具体位置。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub block: Option<Block>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Block {
    /// 第几个 `tenon-ui` 围栏，从 1 开始。
    pub number: usize,
    /// 围栏在文件中的 UTF-8 字节范围，左闭右开。
    pub start: usize,
    pub end: usize,
    /// 出错的字段，例如 `steps[0].range`。
    pub path: Option<String>,
    /// 出错的行；JSON 语法与类型错误才有。
    pub line: Option<usize>,
}

/// 按阅读器的规则检查文档，不修改文件。
pub fn check_document(workspace: &Workspace, path: &Path) -> Result<Vec<Issue>> {
    workspace.ensure_inside(path)?;
    // 先保留全部图片，稍后逐个检查才能报告位置。
    let document = Document::prepare(read_document(path)?, |_| Ok(PathBuf::new()));
    let mut checker = Checker {
        workspace,
        path,
        document: &document,
        definitions: HashMap::new(),
        issues: Vec::new(),
    };
    if let Some(tree) = parse(&document.display) {
        checker.collect_definitions(&tree);
        checker.visit(&tree);
    }
    checker.check_interactive();
    checker.check_html();
    let mut issues = checker.issues;
    issues.sort_by_key(|issue| (issue.line, issue.column));
    Ok(issues)
}

struct Checker<'a> {
    workspace: &'a Workspace,
    path: &'a Path,
    document: &'a Document,
    definitions: HashMap<String, String>,
    issues: Vec<Issue>,
}

impl Checker<'_> {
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
        let source = range(node).map(|range| self.document.source_range(range));
        if let Some(source) = source {
            match node {
                Node::Link(link) => self.check_link(source, &link.url),
                Node::Image(image) => self.check_image(source, &image.url),
                Node::LinkReference(link) => {
                    if let Some(url) = self.definitions.get(&link.identifier).cloned() {
                        self.check_link(source, &url);
                    }
                }
                Node::ImageReference(image) => {
                    if let Some(url) = self.definitions.get(&image.identifier).cloned() {
                        self.check_image(source, &url);
                    }
                }
                Node::Blockquote(_) => self.check_callout(source),
                _ => {}
            }
        }
        for child in node.children().into_iter().flatten() {
            self.visit(child);
        }
    }

    fn check_link(&mut self, source: Range<usize>, url: &str) {
        match resolve_link(self.workspace, self.path, url) {
            LinkTarget::External(_) | LinkTarget::File(_) => {}
            LinkTarget::Heading(fragment) => {
                if self.document.heading(&fragment).is_none() {
                    self.missing_heading(source, &fragment);
                }
            }
            LinkTarget::Document { path, fragment } => {
                let Some(fragment) = fragment.filter(|fragment| !fragment.is_empty()) else {
                    return;
                };
                let found = read_document(&path).is_ok_and(|text| {
                    Document::prepare(text, |_| Ok(PathBuf::new()))
                        .heading(&fragment)
                        .is_some()
                });
                if !found {
                    self.missing_heading(source, &fragment);
                }
            }
            LinkTarget::Ambiguous { paths, .. } => self.report(
                source,
                Severity::Warning,
                "ambiguous-link",
                format!("有 {} 个同名文件，请写出路径", paths.len()),
            ),
            LinkTarget::Missing(target) => self.report(
                source,
                Severity::Error,
                "missing-target",
                format!("找不到“{target}”"),
            ),
            LinkTarget::Blocked(target) => self.report(
                source,
                Severity::Error,
                "blocked-link",
                format!("Tenon 不会打开“{target}”"),
            ),
        }
    }

    fn missing_heading(&mut self, source: Range<usize>, fragment: &str) {
        self.report(
            source,
            Severity::Error,
            "missing-heading",
            format!("目标文档中没有标题“{fragment}”"),
        );
    }

    fn check_image(&mut self, source: Range<usize>, url: &str) {
        let Err(reason) = resolve_image(self.workspace, self.path, url) else {
            return;
        };
        let remote = matches!(
            resolve_link(self.workspace, self.path, url),
            LinkTarget::External(_)
        );
        let (severity, code) = if remote {
            (Severity::Warning, "remote-image")
        } else {
            (Severity::Error, "invalid-image")
        };
        self.report(source, severity, code, format!("{reason}：{url}"));
    }

    fn check_callout(&mut self, source: Range<usize>) {
        let line = self.document.source[source.clone()]
            .lines()
            .next()
            .unwrap_or_default()
            .trim_start_matches(['>', ' ', '\t']);
        let Some((name, _)) = line
            .strip_prefix("[!")
            .and_then(|rest| rest.split_once(']'))
        else {
            return;
        };
        if !CALLOUTS
            .iter()
            .any(|(known, _)| name.eq_ignore_ascii_case(known))
        {
            self.report(
                source,
                Severity::Warning,
                "unknown-callout",
                format!("不支持的提示块“{name}”，按普通引用显示"),
            );
        }
    }

    fn check_interactive(&mut self) {
        for diagnosis in interactive::diagnose(&self.document.source) {
            let (severity, code, message, fault) = match diagnosis.problem {
                // 本版本无法校验，因此不能算作通过。
                Some(problem @ Problem::Unsupported(_)) => (
                    Severity::Error,
                    "unsupported-block",
                    format!("{problem}，按代码块显示"),
                    Fault::default(),
                ),
                Some(Problem::Invalid(fault)) => (
                    Severity::Error,
                    "invalid-block",
                    format!("组件格式有误：{fault}"),
                    fault,
                ),
                None => (
                    Severity::Warning,
                    "block-limit",
                    "组件数量或总大小超出上限，按代码块显示".into(),
                    Fault::default(),
                ),
            };
            let range = diagnosis.range;
            self.report(range.clone(), severity, code, message);
            if let Some(issue) = self.issues.last_mut() {
                issue.block = Some(Block {
                    number: diagnosis.number,
                    start: range.start,
                    end: range.end,
                    path: fault.path,
                    line: fault.line.map(|line| issue.line + line),
                });
            }
        }
    }

    /// 阅读器关闭了 HTML 语法，因此用启用 HTML 的选项另行解析。
    fn check_html(&mut self) {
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
        if let Ok(tree) = markdown::to_mdast(&self.document.source, &options) {
            collect(&tree, &mut found);
        }
        for source in found {
            self.report(
                source,
                Severity::Warning,
                "raw-html",
                "HTML 不会渲染，按原文显示".into(),
            );
        }
    }

    fn report(
        &mut self,
        source: Range<usize>,
        severity: Severity,
        code: &'static str,
        message: String,
    ) {
        let before = &self.document.source[..source.start];
        let line_start = before.rfind('\n').map_or(0, |index| index + 1);
        self.issues.push(Issue {
            severity,
            code,
            message,
            line: before.matches('\n').count() + 1,
            column: before[line_start..].chars().count() + 1,
            block: None,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(name: &str) -> Vec<(usize, &'static str)> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/markdown");
        let workspace = Workspace::open(&root, Vec::new()).unwrap();
        check_document(&workspace, &workspace.root().join(name))
            .unwrap()
            .into_iter()
            .map(|issue| (issue.line, issue.code))
            .collect()
    }

    #[test]
    fn reports_links_and_images_at_their_source_position() {
        assert_eq!(
            check("links.md"),
            [
                (5, "ambiguous-link"),
                (5, "missing-target"),
                (7, "blocked-link"),
                (7, "blocked-link"),
                (7, "blocked-link"),
                (11, "remote-image"),
                (13, "invalid-image"),
                (15, "invalid-image"),
            ]
        );
    }

    #[test]
    fn reports_syntax_shown_as_plain_text() {
        assert_eq!(
            check("unsafe.md")
                .into_iter()
                .map(|(line, _)| line)
                .collect::<Vec<_>>(),
            [3, 5, 7, 7, 11]
        );
        assert_eq!(check("obsidian.md"), [(17, "unknown-callout")]);
        assert_eq!(check("empty.md"), []);
    }

    #[test]
    fn reports_blocks_that_cannot_be_shown() {
        assert_eq!(
            check("interactive.md"),
            [
                (19, "invalid-block"),
                (27, "unsupported-block"),
                (35, "invalid-block"),
            ]
        );
    }
}
