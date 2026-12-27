//! 各类组件共用的外框、键盘操作与源码入口。

use std::sync::{Arc, atomic::Ordering};

use gpui_kit::{
    base::{ElementExt as _, TextSelection, text::TextViewState},
    component::{
        ActiveTheme as _, IconName, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        menu::{DropdownMenu as _, PopupMenuItem},
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use tenon_core::interactive::Component;

use super::{Block, Progress, compare, explorer, lock, quiz, stepper};
use gpui_kit::{assets::IconName as Glyph, component::Icon};

actions!(interactive_block, [Previous, Next, Submit]);

const CONTEXT: &str = "InteractiveBlock";

pub(super) fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("left", Previous, Some(CONTEXT)),
        KeyBinding::new("up", Previous, Some(CONTEXT)),
        KeyBinding::new("right", Next, Some(CONTEXT)),
        KeyBinding::new("down", Next, Some(CONTEXT)),
        KeyBinding::new("enter", Submit, Some(CONTEXT)),
    ]);
}

/// 各类组件自己的部分，由外框统一排版。
pub(super) struct Content {
    /// 标题右侧的简短状态。
    pub status: Option<SharedString>,
    pub body: Vec<AnyElement>,
    pub controls: Vec<AnyElement>,
}

#[derive(Clone)]
pub(super) enum Owner {
    Document(WeakEntity<TextViewState>),
    Example(WeakEntity<super::Example>),
}

/// 供控件修改进度。
#[derive(Clone)]
pub(super) struct Handle {
    pub(super) block: Arc<Block>,
    owner: Owner,
    focus: FocusHandle,
}

impl Handle {
    pub fn update(&self, update: impl FnOnce(&mut Progress), window: &mut Window, cx: &mut App) {
        // 点击按钮后，方向键应继续操作同一个组件。
        window.focus(&self.focus, cx);
        update(&mut lock(&self.block.progress));
        self.remeasure(window, cx);
    }

    pub fn id(&self) -> usize {
        self.block.id as usize
    }

    /// 选择一项而不移动焦点，用于自带焦点的控件。
    pub fn select(&self, index: usize, window: &mut Window, cx: &mut App) {
        let previous = std::mem::replace(&mut lock(&self.block.progress).index, index);
        if previous != index {
            self.remeasure(window, cx);
        }
    }

    /// 块高可能随内容改变；只重新测量，不重新解析。
    fn remeasure(&self, window: &mut Window, cx: &mut App) {
        // 选区按位置计算，高度改变时须由正文保留。
        let has_selection = TextSelection::has_selection(window, cx);
        let text = match &self.owner {
            Owner::Example(example) => {
                let _ = example.update(cx, |_, cx| cx.notify());
                return;
            }
            Owner::Document(text) => text,
        };
        let _ = text.update(cx, |text, cx| {
            if has_selection {
                return text.invalidate_inline_layout(cx);
            }
            // 可见的块每帧都会测量，其余的块没有变化。首个可见块变矮时，还要据此修正滚动位置。
            let list = text.list_state();
            let first = list.logical_scroll_top().item_ix;
            if first < list.item_count() {
                list.remeasure_items(first..first + 1);
            }
            cx.notify();
        });
    }

    pub fn is_narrower_than(&self, width: Pixels) -> bool {
        px(self.block.width.load(Ordering::Relaxed) as f32) < width
    }

    /// 宽度改变后按新的宽度重新排版。
    fn set_width(&self, width: Pixels, window: &Window, cx: &mut App) {
        let width = f32::from(width) as u32;
        if self.block.width.swap(width, Ordering::Relaxed) != width {
            let handle = self.clone();
            window.defer(cx, move |window, cx| handle.remeasure(window, cx));
        }
    }

    pub fn button(&self, name: &'static str) -> Button {
        let title = self.title();
        Button::new(name)
            .ghost()
            .small()
            .debug_selector(move || format!("{title}/{name}"))
    }

    fn title(&self) -> String {
        let component = self.block.component.as_ref();
        component.map_or_else(String::new, |component| component.title().to_owned())
    }

    /// 方向键移动到相邻的一项，首尾不越界。
    fn step(&self, offset: isize, window: &mut Window, cx: &mut App) {
        let count = match &self.block.component {
            Some(Component::Stepper(stepper)) => stepper.steps.len(),
            Some(Component::Explorer(explorer)) => explorer.samples.len(),
            Some(Component::Quiz(quiz)) => {
                let last = quiz.options.len() - 1;
                return self.update(
                    |progress| {
                        progress.choose(match progress.chosen {
                            Some(index) => index.saturating_add_signed(offset).min(last),
                            None if offset < 0 => last,
                            None => 0,
                        });
                    },
                    window,
                    cx,
                );
            }
            _ => return cx.propagate(),
        };
        self.update(
            |progress| {
                progress.index = progress.index.saturating_add_signed(offset).min(count - 1);
            },
            window,
            cx,
        );
    }

    /// 焦点在内部的按钮上时，Enter 仍归按钮。
    fn submit(&self, window: &mut Window, cx: &mut App) {
        if matches!(self.block.component, Some(Component::Quiz(_))) && self.focus.is_focused(window)
        {
            self.update(Progress::submit, window, cx);
        } else {
            cx.propagate();
        }
    }
}

pub(super) fn render(
    block: &Arc<Block>,
    owner: Owner,
    outdated: bool,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement + use<> {
    let Some(component) = &block.component else {
        return Empty.into_any_element();
    };
    let id = block.id as usize;
    let focus = window
        .use_keyed_state(("block-focus", id), cx, |_, cx| {
            cx.focus_handle().tab_stop(true)
        })
        .read(cx)
        .clone();
    let handle = Handle {
        block: block.clone(),
        owner,
        focus: focus.clone(),
    };
    let progress = block.progress();
    let content = match component {
        Component::Stepper(stepper) => stepper::render(stepper, progress, &handle, cx),
        Component::Compare(compare) => compare::render(compare, progress, &handle, cx),
        Component::Explorer(explorer) => explorer::render(explorer, progress, &handle, window, cx),
        Component::Panel(panel) => super::panel::render(panel, progress, &handle, cx),
        Component::Quiz(quiz) => quiz::render(quiz, progress, &handle, cx),
    };
    let has_answer = matches!(component, Component::Quiz(_));
    let source_visible = block.source_visible.load(Ordering::Relaxed);
    let theme = cx.theme();
    let focused = focus.contains_focused(window, cx);
    let border_color = theme.border;
    let (icon, kind) = match component {
        Component::Stepper(_) => (Glyph::ListOrdered, "逐步演示"),
        Component::Explorer(_) => (Glyph::ChartColumn, "参数图解"),
        Component::Compare(_) => (Glyph::Columns2, "对照"),
        Component::Quiz(_) => (Glyph::CircleQuestionMark, "自测"),
        Component::Panel(_) => (Glyph::ListChecks, "清单"),
    };
    let status = content.status.map(|status| {
        div()
            .text_size(px(12.))
            .text_color(theme.muted_foreground)
            .child(status)
    });
    v_flex()
        .id(("block", id))
        .debug_selector(|| component.title().to_owned())
        .key_context(CONTEXT)
        .track_focus(&focus)
        .on_action({
            let handle = handle.clone();
            move |_: &Previous, window, cx| handle.step(-1, window, cx)
        })
        .on_action({
            let handle = handle.clone();
            move |_: &Next, window, cx| handle.step(1, window, cx)
        })
        .on_action({
            let handle = handle.clone();
            move |_: &Submit, window, cx| handle.submit(window, cx)
        })
        // 正文会取走焦点；点击组件任意位置后，按键应操作这个组件。
        .on_click({
            let focus = focus.clone();
            move |_, window, cx| {
                if !focus.contains_focused(window, cx) {
                    window.focus(&focus, cx);
                }
            }
        })
        .relative()
        // 从组件内按下时只操作组件，不改变外部选区。
        .keep_text_selection("block-area")
        .w_full()
        .min_w_0()
        .my_2()
        .p_4()
        .gap_3()
        .rounded(px(8.))
        .border_1()
        .bg(theme.background)
        .border_color(if focused { theme.ring } else { border_color })
        .child(
            h_flex()
                .w_full()
                .items_start()
                .gap(px(8.))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap(px(4.))
                        .child(
                            h_flex()
                                .flex_wrap()
                                .items_center()
                                .gap(px(8.))
                                .child(Icon::new(icon).with_size(px(16.)).text_color(theme.primary))
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(theme.primary)
                                        .child(kind),
                                )
                                .children(status),
                        )
                        .child(
                            div()
                                .text_size(px(16.))
                                .line_height(px(24.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(component.title().to_owned()),
                        ),
                )
                .child(source_menu(block, &handle, has_answer, outdated)),
        )
        .children(content.body)
        .on_prepaint({
            let handle = handle.clone();
            move |bounds, window, cx| handle.set_width(bounds.size.width, window, cx)
        })
        .when(!content.controls.is_empty(), |this| {
            this.child(
                h_flex()
                    .w_full()
                    .pt_2()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .border_t_1()
                    .border_color(border_color.opacity(0.6))
                    .children(content.controls),
            )
        })
        .when(source_visible, |this| {
            this.child(
                div()
                    .id("source-text")
                    .w_full()
                    .max_h(px(320.))
                    .overflow_y_scroll()
                    .p_2()
                    .rounded(theme.radius)
                    .bg(theme.muted)
                    .text_sm()
                    .font_family(theme.mono_font_family.clone())
                    .child(block.markdown.clone()),
            )
        })
        .into_any_element()
}

/// 标题右侧的“更多”菜单，收纳与阅读无关的源码操作。
fn source_menu(
    block: &Arc<Block>,
    handle: &Handle,
    has_answer: bool,
    outdated: bool,
) -> impl IntoElement + use<> {
    let (block, handle) = (block.clone(), handle.clone());
    let suffix = if has_answer { "（含答案）" } else { "" };
    handle
        .button("more")
        .icon(IconName::Ellipsis)
        .tooltip("更多")
        .dropdown_menu(move |menu, _, _| {
            let handle = handle.clone();
            let markdown = block.markdown.clone();
            menu.item(
                PopupMenuItem::new(format!("查看源码{suffix}"))
                    .checked(block.source_visible.load(Ordering::Relaxed))
                    .on_click(move |_, window, cx| {
                        let visible = &handle.block.source_visible;
                        visible.fetch_xor(true, Ordering::Relaxed);
                        handle.remeasure(window, cx);
                    }),
            )
            .item(
                PopupMenuItem::new(format!("复制源码{suffix}"))
                    .disabled(outdated)
                    .on_click(move |_, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(markdown.to_string()));
                    }),
            )
        })
}

/// 共用的说明区，保留正文宽度，避免嵌套卡片。
pub(super) fn note(text: String, cx: &App) -> Div {
    div()
        .w_full()
        .min_w_0()
        .border_l_2()
        .border_color(cx.theme().primary)
        .pl(px(12.))
        .text_size(px(13.))
        .line_height(px(20.))
        .text_color(cx.theme().foreground)
        .child(text)
}
