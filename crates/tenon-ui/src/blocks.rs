//! 把正文与回复中的 `tenon-ui` 围栏显示为原生组件。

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
use tenon_core::interactive::{self, LANGUAGE, Stepper};

pub fn init(cx: &mut App) {
    stepper::init(cx);
}

/// 以起始位置与内容为键：两者都不变时保留进度。
type Blocks = HashMap<(usize, String), Arc<Block>>;

/// 一篇文档或一条回复中的组件，以及它们的进度。随所属视图释放。
#[derive(Clone, Default)]
pub struct BlockRenderers {
    enabled: bool,
    blocks: Arc<Mutex<Blocks>>,
}

impl BlockRenderers {
    /// `enabled` 为 `false` 时全部显示为代码块。
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled,
            ..Default::default()
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// 释放已不在文档中的组件。
    pub fn prune(&self) {
        lock(&self.blocks).retain(|_, block| Arc::strong_count(block) > 1);
    }

    pub fn install(
        &self,
        extensions: MarkdownExtensions,
        text: WeakEntity<TextViewState>,
    ) -> MarkdownExtensions {
        if !self.enabled {
            return extensions;
        }
        let blocks = self.blocks.clone();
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
                // 不能显示的块保留为普通代码块。
                if !interactive::is_closed(markdown) {
                    return None;
                }
                let block = lock(&blocks)
                    .entry((context.offset() + position.start.offset, code.value.clone()))
                    .or_insert_with_key(|(_, code)| Block::new(code, markdown))
                    .clone();
                let stepper = block.stepper.as_ref()?;
                Some(
                    MarkdownNode::new(LANGUAGE, block.clone())
                        .text(block.placeholder(stepper))
                        .markdown(markdown.to_owned())
                        .accessibility_label(stepper.title.clone()),
                )
            })
            .block_renderer(LANGUAGE, move |node, window, cx| {
                match node.data::<Arc<Block>>() {
                    Some(block) => stepper::render(block, &text, window, cx).into_any_element(),
                    None => Empty.into_any_element(),
                }
            })
    }
}

/// 组件的内容与当前进度。
struct Block {
    id: u32,
    stepper: Option<Stepper>,
    /// 完整围栏。
    markdown: SharedString,
    step: AtomicUsize,
    source_visible: AtomicBool,
}

const START: char = '\u{E0F0}';
const END: char = '\u{E0F1}';
const PRIVATE_USE: u32 = 0xF_0000;
const PRIVATE_USE_LENGTH: u32 = 0xFFFE;

static NEXT_ID: AtomicU32 = AtomicU32::new(0);
static LIVE: LazyLock<Mutex<HashMap<u32, Weak<Block>>>> = LazyLock::new(Default::default);

impl Block {
    fn new(code: &str, markdown: &str) -> Arc<Self> {
        let block = Arc::new(Self {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed) % PRIVATE_USE_LENGTH,
            stepper: interactive::parse(code).ok(),
            markdown: markdown.to_owned().into(),
            step: AtomicUsize::new(0),
            source_visible: AtomicBool::new(false),
        });
        lock(&LIVE).insert(block.id, Arc::downgrade(&block));
        block
    }

    fn step(&self) -> usize {
        self.step.load(Ordering::Relaxed)
    }

    /// GPUI Kit 在解析时固定每个块的纯文本。这里写入全部说明供查找使用，
    /// 复制时由 `expand` 换成当前一步。
    fn placeholder(&self, stepper: &Stepper) -> String {
        let id = char::from_u32(PRIVATE_USE + self.id).unwrap_or_default();
        let mut text = format!("{START}{id}{}", stepper.title);
        for step in &stepper.steps {
            text.push('\n');
            text.push_str(&step.note);
        }
        text.push(END);
        text
    }

    fn plain_text(&self) -> Option<String> {
        let stepper = self.stepper.as_ref()?;
        let step = stepper.steps.get(self.step())?;
        Some(format!("{}\n{}", stepper.title, step.note))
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

/// 把选区文字中的组件换成标题与当前一步的说明。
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
            block.and_then(|block| block.plain_text()),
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
        Ok(_) => "围栏没有闭合".into(),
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
        let (first, second) = (Block::new(CODE, ""), Block::new(CODE, ""));
        let text = format!(
            "前\n{}\n{}\n后",
            first.placeholder(first.stepper.as_ref().unwrap()),
            second.placeholder(second.stepper.as_ref().unwrap())
        );
        second.step.store(1, Ordering::Relaxed);
        assert_eq!(expand(&text), "前\n题\n一\n题\n二\n后");
        drop((first, second));
        assert_eq!(expand(&text), text);
        assert_eq!(expand("\u{E0F0}"), "\u{E0F0}");
    }
}
