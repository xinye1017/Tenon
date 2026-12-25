use std::ops::Range;

use gpui_kit::{
    component::{ActiveTheme as _, Disableable as _, IconName, h_flex, v_flex},
    prelude::FluentBuilder as _,
    *,
};
use tenon_core::interactive::Stepper;

use super::{
    Progress,
    frame::{Content, Handle},
};

pub(super) fn render(stepper: &Stepper, progress: Progress, handle: &Handle, cx: &App) -> Content {
    let last = stepper.steps.len() - 1;
    let current = progress.index.min(last);
    let step = &stepper.steps[current];
    let button = |name: &'static str, label: &'static str, target: usize| {
        let handle = handle.clone();
        handle
            .button(name)
            .label(label)
            .disabled(target == current)
            .on_click(move |_, window, cx| {
                handle.update(|progress| progress.index = target, window, cx);
            })
    };
    let theme = cx.theme();
    Content {
        status: Some(format!("第 {} / {} 步", current + 1, last + 1).into()),
        body: vec![
            render_items(&stepper.items, &step.range, cx).into_any_element(),
            h_flex()
                .w_full()
                .flex_wrap()
                .gap_x_4()
                .gap_y_1()
                .text_sm()
                .child(render_range(&step.range, cx))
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
                }))
                .into_any_element(),
            div()
                .w_full()
                .min_w_0()
                .child(step.note.clone())
                .into_any_element(),
        ],
        controls: vec![
            button("previous", "上一步", current.saturating_sub(1))
                .icon(IconName::ChevronLeft)
                .into_any_element(),
            button("next", "下一步", (current + 1).min(last))
                .icon(IconName::ChevronRight)
                .into_any_element(),
            button("reset", "重置", 0).into_any_element(),
        ],
    }
}

/// 范围的文字说明，与高亮同时提供。
pub(super) fn render_range(range: &Range<usize>, cx: &App) -> impl IntoElement + use<> {
    let empty = if range.is_empty() {
        "，无高亮项"
    } else {
        ""
    };
    div()
        .text_color(cx.theme().muted_foreground)
        .child(format!("范围 [{}, {}){empty}", range.start, range.end))
}

/// 序列与下标，高亮 `range` 中的项。
pub(super) fn render_items(
    items: &[String],
    range: &Range<usize>,
    cx: &App,
) -> impl IntoElement + use<> {
    let theme = cx.theme();

    div()
        .id("items")
        .w_full()
        .overflow_x_scroll()
        // 纵向滚动交给正文。
        .restrict_scroll_to_axis()
        .child(
            h_flex()
                .w(relative(1.))
                .gap_1()
                .pb_2()
                .children(items.iter().enumerate().map(|(index, item)| {
                    let active = range.contains(&index);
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
                })),
        )
}
