use std::sync::{Arc, atomic::Ordering};

use gpui_kit::{
    base::{ElementExt as _, text::TextViewState},
    component::{
        ActiveTheme as _, Disableable as _, IconName, Selectable as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex, v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use tenon_core::interactive::Stepper;

use super::Block;

actions!(stepper, [PreviousStep, NextStep]);

const CONTEXT: &str = "Stepper";

pub(super) fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("left", PreviousStep, Some(CONTEXT)),
        KeyBinding::new("up", PreviousStep, Some(CONTEXT)),
        KeyBinding::new("right", NextStep, Some(CONTEXT)),
        KeyBinding::new("down", NextStep, Some(CONTEXT)),
    ]);
}

pub(super) fn render(
    block: &Arc<Block>,
    text: &WeakEntity<TextViewState>,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement + use<> {
    let Some(stepper) = &block.stepper else {
        return Empty.into_any_element();
    };
    let id = block.id as usize;
    let focus = window
        .use_keyed_state(("stepper-focus", id), cx, |_, cx| {
            cx.focus_handle().tab_stop(true)
        })
        .read(cx)
        .clone();
    // 块高可能随说明改变；只重新测量，不重新解析。
    let change = {
        let (block, text) = (block.clone(), text.clone());
        move |update: &dyn Fn(&Block), cx: &mut App| {
            update(&block);
            let _ = text.update(cx, |text, cx| text.invalidate_inline_layout(cx));
        }
    };
    let last = stepper.steps.len() - 1;
    let current = block.step().min(last);
    let show = {
        let (change, focus) = (change.clone(), focus.clone());
        move |step: usize, window: &mut Window, cx: &mut App| {
            // 点击按钮后，方向键应继续操作同一个组件。
            window.focus(&focus, cx);
            change(&|block| block.step.store(step, Ordering::Relaxed), cx);
        }
    };
    let (previous, next) = (current.saturating_sub(1), (current + 1).min(last));
    let source_visible = block.source_visible.load(Ordering::Relaxed);
    let theme = cx.theme();
    let button = |name: &'static str| {
        let title = stepper.title.clone();
        Button::new(name)
            .ghost()
            .xsmall()
            .debug_selector(move || format!("{title}/{name}"))
    };
    v_flex()
        .id(("stepper", id))
        .debug_selector(|| stepper.title.clone())
        .key_context(CONTEXT)
        .track_focus(&focus)
        .on_action({
            let show = show.clone();
            move |_: &PreviousStep, window, cx| show(previous, window, cx)
        })
        .on_action({
            let show = show.clone();
            move |_: &NextStep, window, cx| show(next, window, cx)
        })
        .relative()
        // 从组件内按下时只操作组件，不改变外部选区。
        .keep_text_selection("stepper-area")
        .w_full()
        .min_w_0()
        .my_2()
        .p_3()
        .gap_3()
        .rounded(theme.radius)
        .border_1()
        .border_color(if focus.contains_focused(window, cx) {
            theme.ring
        } else {
            theme.border
        })
        .child(
            h_flex()
                .w_full()
                .gap_3()
                .items_start()
                .justify_between()
                .child(
                    div()
                        .min_w_0()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(stepper.title.clone()),
                )
                .child(
                    div()
                        .flex_none()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(format!("第 {} / {} 步", current + 1, last + 1)),
                ),
        )
        .child(render_step(stepper, current, id, cx))
        .child(
            h_flex()
                .w_full()
                .flex_wrap()
                .gap_1()
                .child(
                    button("previous")
                        .icon(IconName::ChevronLeft)
                        .label("上一步")
                        .disabled(current == 0)
                        .on_click({
                            let show = show.clone();
                            move |_, window, cx| show(previous, window, cx)
                        }),
                )
                .child(
                    button("next")
                        .icon(IconName::ChevronRight)
                        .label("下一步")
                        .disabled(current == last)
                        .on_click({
                            let show = show.clone();
                            move |_, window, cx| show(next, window, cx)
                        }),
                )
                .child(
                    button("reset")
                        .label("重置")
                        .disabled(current == 0)
                        .on_click(move |_, window, cx| show(0, window, cx)),
                )
                .child(
                    button("source")
                        .label("查看源码")
                        .selected(source_visible)
                        .on_click(move |_, _, cx| {
                            change(
                                &|block| {
                                    block.source_visible.fetch_xor(true, Ordering::Relaxed);
                                },
                                cx,
                            );
                        }),
                )
                .child(
                    button("copy-source")
                        .icon(IconName::Copy)
                        .label("复制源码")
                        .on_click({
                            let markdown = block.markdown.clone();
                            move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(
                                    markdown.to_string(),
                                ));
                            }
                        }),
                ),
        )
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

fn render_step(stepper: &Stepper, current: usize, id: usize, cx: &App) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let step = &stepper.steps[current];
    let range = if step.range.is_empty() {
        format!("范围 [{}, {})，无高亮项", step.range.start, step.range.end)
    } else {
        format!("范围 [{}, {})", step.range.start, step.range.end)
    };
    v_flex()
        .w_full()
        .min_w_0()
        .gap_3()
        .child(
            div()
                .id(("stepper-items", id))
                .w_full()
                .overflow_x_scroll()
                // 纵向滚动交给正文。
                .restrict_scroll_to_axis()
                .child(h_flex().w(relative(1.)).gap_1().pb_2().children(
                    stepper.items.iter().enumerate().map(|(index, item)| {
                        let active = step.range.contains(&index);
                        v_flex()
                            .flex_none()
                            .items_center()
                            .gap_1()
                            .child(
                                div()
                                    .min_w(px(36.))
                                    .px_2()
                                    .py_1()
                                    .rounded(theme.radius)
                                    .border_1()
                                    .border_color(theme.border)
                                    .text_center()
                                    .whitespace_nowrap()
                                    .font_family(theme.mono_font_family.clone())
                                    .when(active, |this| {
                                        this.border_color(theme.primary)
                                            .bg(theme.primary)
                                            .text_color(theme.primary_foreground)
                                            .font_weight(FontWeight::BOLD)
                                    })
                                    .child(item.clone()),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(index.to_string()),
                            )
                    }),
                )),
        )
        .child(
            h_flex()
                .w_full()
                .flex_wrap()
                .gap_x_4()
                .gap_y_1()
                .text_sm()
                .child(div().text_color(theme.muted_foreground).child(range))
                .children(step.values.iter().map(|(name, value)| {
                    h_flex()
                        .min_w_0()
                        .gap_1()
                        .font_family(theme.mono_font_family.clone())
                        .child(
                            div()
                                .flex_none()
                                .text_color(theme.muted_foreground)
                                .child(format!("{name} =")),
                        )
                        .child(div().min_w_0().child(value.to_string()))
                })),
        )
        .child(div().w_full().min_w_0().child(step.note.clone()))
}
