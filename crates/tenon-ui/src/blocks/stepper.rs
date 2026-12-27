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
    // 长序列采用滑动窗口，保留足够的点击宽度。
    let visible = if handle.is_narrower_than(px(440.)) {
        5
    } else {
        10
    };
    let start = current
        .saturating_sub(visible / 2)
        .min((last + 1).saturating_sub(visible));
    let timeline =
        h_flex()
            .w_full()
            .gap(px(4.))
            .children((start..(start + visible).min(last + 1)).map(|index| {
                let target = handle.clone();
                div()
                    .id(("step", index))
                    .flex_1()
                    .min_w_0()
                    .h(px(28.))
                    .rounded(px(4.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .text_size(px(12.))
                    .bg(if index == current {
                        theme.primary
                    } else if index < current {
                        theme.selection
                    } else {
                        theme.title_bar
                    })
                    .text_color(if index == current {
                        theme.primary_foreground
                    } else {
                        theme.foreground
                    })
                    .hover(|s| s.bg(theme.list_hover).text_color(theme.foreground))
                    .child((index + 1).to_string())
                    .on_click(move |_, window, cx| target.update(|p| p.index = index, window, cx))
            }));
    Content {
        status: Some(format!("第 {} / {} 步", current + 1, last + 1).into()),
        body: vec![
            timeline.into_any_element(),
            render_items(&stepper.items, &step.range, cx).into_any_element(),
            h_flex()
                .w_full()
                .flex_wrap()
                .items_center()
                .gap_2()
                .text_sm()
                .child(render_range(&step.range, cx))
                .children(step.values.iter().map(|(name, value)| {
                    h_flex()
                        .min_w_0()
                        .px_2()
                        .py_0p5()
                        .gap_1()
                        .rounded(px(4.))
                        .bg(theme.background)
                        .border_1()
                        .border_color(theme.border)
                        .font_family(theme.mono_font_family.clone())
                        .text_xs()
                        .child(
                            div()
                                .flex_none()
                                .text_color(theme.muted_foreground)
                                .child(format!("{name} =")),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .font_weight(FontWeight::MEDIUM)
                                .child(value.to_string()),
                        )
                }))
                .into_any_element(),
            super::frame::note(step.note.clone(), cx).into_any_element(),
        ],
        controls: vec![
            button("previous", "上一步", current.saturating_sub(1))
                .outline()
                .icon(IconName::ChevronLeft)
                .into_any_element(),
            button("next", "下一步", (current + 1).min(last))
                .outline()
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
        .text_xs()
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
                .gap_1p5()
                .pb_2()
                .children(items.iter().enumerate().map(|(index, item)| {
                    let active = range.contains(&index);
                    v_flex()
                        .flex_none()
                        .items_center()
                        .gap_1()
                        .child(
                            div()
                                .min_w(px(40.))
                                .px_2p5()
                                .py_1p5()
                                .rounded(px(4.))
                                .border_1()
                                .border_color(theme.border)
                                .bg(theme.background)
                                .text_center()
                                .whitespace_nowrap()
                                .font_family(theme.mono_font_family.clone())
                                .when(active, |this| {
                                    this.border_color(theme.primary)
                                        .bg(theme.selection)
                                        .text_color(theme.primary)
                                        .font_weight(FontWeight::BOLD)
                                })
                                .child(item.clone()),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(if active {
                                    theme.primary
                                } else {
                                    theme.muted_foreground
                                })
                                .child(index.to_string()),
                        )
                })),
        )
}
