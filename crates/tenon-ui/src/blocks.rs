//! 把正文与回复中的 `tenon-ui` 围栏显示为原生组件。

mod compare;
mod explorer;
mod frame;
mod panel;
mod quiz;
mod stepper;

use std::{
    collections::HashMap,
    sync::{
        Arc, LazyLock, Mutex, MutexGuard, PoisonError, Weak,
        atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering},
    },
};

use gpui_kit::{
    base::{
        TextSelection,
        input::Copy,
        text::{MarkdownExtensions, MarkdownNode, TextViewState, markdown_ast},
    },
    *,
};
use tenon_core::interactive::{self, Component, LANGUAGE};

pub fn init(cx: &mut App) {
    frame::init(cx);
}

/// 以起始位置与内容为键：两者都不变时保留进度。
type Blocks = HashMap<(usize, String), Arc<Block>>;

/// 一篇文档或一条回复中的组件，以及它们的进度。随所属视图释放。
#[derive(Clone, Default)]
pub struct BlockRenderers {
    enabled: bool,
    document: Arc<Mutex<String>>,
    /// 从此偏移开始的围栏保持源码。
    limit: Arc<AtomicUsize>,
    /// 内容已过时，不提供源码复制。
    outdated: Arc<AtomicBool>,
    blocks: Arc<Mutex<Blocks>>,
}

impl BlockRenderers {
    /// `enabled` 为 `false` 时全部显示为代码块。
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled,
            document: Arc::default(),
            limit: Arc::new(AtomicUsize::new(usize::MAX)),
            outdated: Arc::default(),
            blocks: Arc::default(),
        }
    }

    /// 复制原文是否会带出自测答案。
    pub fn contains_answers(&self) -> bool {
        lock(&self.blocks)
            .values()
            .any(|block| matches!(block.component, Some(Component::Quiz(_))))
    }

    pub fn set_outdated(&self, outdated: bool) {
        self.outdated.store(outdated, Ordering::Relaxed);
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// 内容即将替换：更新显示上限，并释放已不在文档中的组件。
    pub fn identify(&self, id: &tenon_core::anchor::DocumentId) {
        let mut key = lock(&self.document);
        let name = id.workspace.join(&id.path).to_string_lossy().into_owned();
        if *key != name {
            lock(&self.blocks).clear();
            *key = name;
        }
    }
    pub fn prepare(&self, limit: Option<usize>) {
        self.limit
            .store(limit.unwrap_or(usize::MAX), Ordering::Relaxed);
        lock(&self.blocks).retain(|_, block| Arc::strong_count(block) > 1);
    }

    /// 组件当前可见的文字。`start` 为围栏在显示文本中的偏移。
    pub fn visible_text(&self, start: usize, code: &str) -> Option<String> {
        let blocks = lock(&self.blocks);
        // 键包含整段内容，查找不多，不值得为此再建索引。
        let block = blocks
            .iter()
            .find(|((offset, known), _)| *offset == start && known == code)?
            .1;
        block.visible_text()
    }

    pub fn install(
        &self,
        extensions: MarkdownExtensions,
        text: WeakEntity<TextViewState>,
    ) -> MarkdownExtensions {
        if !self.enabled {
            return extensions;
        }
        let (blocks, limit) = (self.blocks.clone(), self.limit.clone());
        let outdated = self.outdated.clone();
        let document = self.document.clone();
        extensions
            .block_parser(move |node, context| {
                let markdown_ast::Node::Code(code) = node else {
                    return None;
                };
                let position = code.position.as_ref()?;
                if code.lang.as_deref() != Some(LANGUAGE) {
                    return None;
                }
                let markdown = context.node_source(node)?;
                let start = context.offset() + position.start.offset;
                // 不能显示的块保留为普通代码块。
                if start >= limit.load(Ordering::Relaxed) || !interactive::is_closed(markdown) {
                    return None;
                }
                let owner = lock(&document).clone();
                let block = lock(&blocks)
                    .entry((start, code.value.clone()))
                    .or_insert_with_key(|(_, code)| Block::new(code, markdown, &owner, start))
                    .clone();
                let component = block.component.as_ref()?;
                Some(
                    MarkdownNode::new(LANGUAGE, block.clone())
                        .text(block.placeholder(component))
                        .markdown(markdown.to_owned())
                        .accessibility_label(component.title().to_owned()),
                )
            })
            .block_renderer(LANGUAGE, move |node, window, cx| {
                match node.data::<Arc<Block>>() {
                    Some(block) => frame::render(
                        block,
                        frame::Owner::Document(text.clone()),
                        outdated.load(Ordering::Relaxed),
                        window,
                        cx,
                    )
                    .into_any_element(),
                    None => Empty.into_any_element(),
                }
            })
    }
}

/// 用户在组件中的操作结果，不写入工作区。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Progress {
    /// Stepper 的当前步骤，或 Explorer 的当前样本。
    index: usize,
    mask: u16,
    /// 本次图解的对照样本，切换参数时保留，不写入文档。
    reference: Option<usize>,
    /// Compare 只显示各列不同的行。
    differences: bool,
    /// Quiz 选中的选项。
    chosen: Option<usize>,
    /// Quiz 已提交，选择不再改变。
    locked: bool,
}

impl Progress {
    fn choose(&mut self, index: usize) {
        if !self.locked {
            self.chosen = Some(index);
        }
    }

    fn submit(&mut self) {
        self.locked = self.chosen.is_some();
    }

    /// 已提交的选项；此前不能显示答案与反馈。
    fn submitted(&self) -> Option<usize> {
        self.chosen.filter(|_| self.locked)
    }
}

/// 组件的内容与当前进度。
struct Block {
    id: u32,
    component: Option<Component>,
    panel_key: Option<String>,
    /// 完整围栏。
    markdown: SharedString,
    progress: Mutex<Progress>,
    source_visible: AtomicBool,
    /// 上一帧的内容宽度，逻辑像素；尚未绘制时视为足够宽。
    width: AtomicU32,
}

const START: char = '\u{E0F0}';
const END: char = '\u{E0F1}';
const PRIVATE_USE: u32 = 0xF_0000;
const PRIVATE_USE_LENGTH: u32 = 0xFFFE;

static NEXT_ID: AtomicU32 = AtomicU32::new(0);
static LIVE: LazyLock<Mutex<HashMap<u32, Weak<Block>>>> = LazyLock::new(Default::default);

impl Block {
    fn new(code: &str, markdown: &str, owner: &str, start: usize) -> Arc<Self> {
        let component = interactive::parse(code).ok();
        let panel_key = (matches!(component, Some(Component::Panel(_)))
            && std::path::Path::new(owner).is_absolute())
        .then(|| format!("{owner}\0{start}\0{code}"));
        let block = Arc::new(Self {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed) % PRIVATE_USE_LENGTH,
            component,
            panel_key,
            markdown: markdown.to_owned().into(),
            progress: Mutex::default(),
            source_visible: AtomicBool::new(false),
            width: AtomicU32::new(u32::MAX),
        });
        lock(&LIVE).insert(block.id, Arc::downgrade(&block));
        block
    }

    fn progress(&self) -> Progress {
        *lock(&self.progress)
    }

    /// GPUI Kit 在解析时固定每个块的纯文本。这里写入可供查找的全部文字，
    /// 复制时由 `expand` 换成当前可见的内容。
    fn placeholder(&self, component: &Component) -> String {
        let id = char::from_u32(PRIVATE_USE + self.id).unwrap_or_default();
        format!("{START}{id}{}{END}", component.searchable_text())
    }

    fn visible_text(&self) -> Option<String> {
        let progress = self.progress();
        Some(match self.component.as_ref()? {
            Component::Stepper(stepper) => stepper.text(progress.index),
            Component::Compare(compare) => compare.text(progress.differences),
            Component::Explorer(explorer) => {
                let mut text = explorer.text(progress.index);
                if let Some(line) =
                    explorer::comparison(explorer, progress.index, progress.reference)
                {
                    text.push('\n');
                    text.push_str(&line);
                }
                text
            }
            Component::Quiz(quiz) => quiz.text(progress.submitted()),
            Component::Panel(panel) => panel.text(progress.mask),
        })
    }
}

impl Drop for Block {
    fn drop(&mut self) {
        let mut live = lock(&LIVE);
        // 编号可能已经循环给了新的块。
        if live
            .get(&self.id)
            .is_some_and(|block| block.strong_count() == 0)
        {
            live.remove(&self.id);
        }
    }
}

/// 把选区文字中的组件换成当前可见的内容。
pub fn expand(text: &str) -> String {
    let mut expanded = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find(START) {
        let (before, marked) = rest.split_at(start);
        expanded.push_str(before);
        let mut characters = marked.chars();
        characters.next();
        let block = characters
            .next()
            .and_then(|id| u32::from(id).checked_sub(PRIVATE_USE))
            .and_then(|id| lock(&LIVE).get(&id)?.upgrade());
        let content = characters.as_str();
        match (
            block.and_then(|block| block.visible_text()),
            content.find(END),
        ) {
            (Some(text), Some(end)) => {
                expanded.push_str(&text);
                rest = &content[end + END.len_utf8()..];
            }
            _ => {
                expanded.push(START);
                rest = &marked[START.len_utf8()..];
            }
        }
    }
    expanded.push_str(rest);
    expanded
}

/// 选区包含组件时，代替 GPUI Kit 复制纯文本。
pub fn copy_selection(_: &Copy, window: &mut Window, cx: &mut App) {
    let text = TextSelection::selected_text(window, cx);
    let expanded = expand(&text);
    if expanded == text {
        return cx.propagate();
    }
    cx.write_to_clipboard(ClipboardItem::new_string(expanded.trim().to_owned()));
    cx.stop_propagation();
}

/// 代码块仍显示为源码时，说明原因。
pub(crate) fn problem(code: &str) -> SharedString {
    match interactive::parse(code) {
        Err(problem) => problem.to_string().into(),
        Ok(_) => "围栏没有闭合，或这一篇中的演示超出数量上限".into(),
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    // `super::*` 带入了 GPUI 的同名属性宏。
    use core::prelude::v1::test;

    use super::*;

    const CODE: &str = r#"{"version":1,"type":"stepper","title":"题","items":["a"],"steps":[
        {"range":[0,1],"values":{},"note":"一"},{"range":[1,1],"values":{},"note":"二"}]}"#;

    #[test]
    fn copied_text_follows_the_current_step() {
        let (first, second) = (Block::new(CODE, "", "", 0), Block::new(CODE, "", "", 1));
        let text = format!(
            "前\n{}\n{}\n后",
            first.placeholder(first.component.as_ref().unwrap()),
            second.placeholder(second.component.as_ref().unwrap())
        );
        lock(&second.progress).index = 1;
        assert_eq!(expand(&text), "前\n题\n一\n题\n二\n后");
        drop((first, second));
        assert_eq!(expand(&text), text);
        assert_eq!(expand("\u{E0F0}"), "\u{E0F0}");
    }
}

/// 主页示例与 Markdown 共用组件，不注册文档路径或持久化状态。
pub struct Example(Arc<Block>);

impl Example {
    pub fn new(code: &str) -> Self {
        let markdown = interactive::wrap(code).unwrap_or_default();
        Self(Block::new(code, &markdown, "", 0))
    }
}

impl Render for Example {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        frame::render(
            &self.0,
            frame::Owner::Example(cx.weak_entity()),
            false,
            window,
            cx,
        )
    }
}
