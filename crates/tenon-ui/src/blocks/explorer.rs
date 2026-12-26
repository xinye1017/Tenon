use gpui_kit::{
    component::{
        ActiveTheme as _, h_flex,
        slider::{Slider, SliderEvent, SliderState},
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use tenon_core::interactive::Explorer;

use super::{
    Progress,
    frame::{Content, Handle},
    stepper::{render_items, render_range},
};

const CHART_HEIGHT: Pixels = px(96.);
/// 柱顶数值所占的高度。
const VALUE_HEIGHT: Pixels = px(18.);
const BAR_WIDTH: Pixels = px(44.);

/// 滑块与柱形图的界面状态；所选样本只保存在 `Progress` 中。
struct Controls {
    slider: Entity<SliderState>,
    bars: ScrollHandle,
    /// 上次绘制时的样本，改变后让它滚动到可见处。
    shown: usize,
    _subscription: Subscription,
}

pub(super) fn render(
    explorer: &Explorer,
    progress: Progress,
    handle: &Handle,
    window: &mut Window,
    cx: &mut App,
) -> Content {
    let last = explorer.samples.len() - 1;
    let current = progress.index.min(last);
    let sample = &explorer.samples[current];
    let controls = window.use_keyed_state(("explorer", handle.id()), cx, |window, cx| {
        let slider = cx.new(|_| {
            SliderState::new()
                .min(0.)
                .max(last as f32)
                .step(1.)
                .default_value(current as f32)
        });
        let handle = handle.clone();
        let subscription = cx.subscribe_in(
            &slider,
            window,
            move |_, _, event: &SliderEvent, window, cx| {
                // 按下即跟随拖动；松开时的值与最后一次改变相同。
                if let SliderEvent::Change(value) = event {
                    handle.select(value.start().round() as usize, window, cx);
                }
            },
        );
        Controls {
            slider,
            bars: ScrollHandle::new(),
            shown: current,
            _subscription: subscription,
        }
    });
    let (slider, bars) = {
        let controls = controls.read(cx);
        (controls.slider.clone(), controls.bars.clone())
    };
    if slider.read(cx).value().start().round() as usize != current {
        slider.update(cx, |slider, cx| {
            slider.set_value(current as f32, window, cx);
        });
    }
    if controls.read(cx).shown != current {
        controls.update(cx, |controls, _| controls.shown = current);
        bars.scroll_to_item(current);
    }

    let chart = render_chart(explorer, current, handle, &bars, cx).into_any_element();
    let title = explorer.title.clone();
    let mut body = vec![
        h_flex()
            .w_full()
            .flex_wrap()
            .gap_x_4()
            .gap_y_1()
            .child(pair(&explorer.parameter, sample.at.to_string(), cx))
            .child(pair(&explorer.metric, explorer.value_text(sample), cx))
            .into_any_element(),
        chart,
        div()
            .w_full()
            .px_2()
            .debug_selector(move || format!("{title}/slider"))
            .child(Slider::new(&slider).accessibility_label(explorer.parameter.clone()))
            .into_any_element(),
    ];
    if let Some(range) = &sample.range {
        body.push(render_items(&explorer.items, range, cx).into_any_element());
        body.push(
            div()
                .text_sm()
                .child(render_range(range, cx))
                .into_any_element(),
        );
    }
    let theme = cx.theme();
    body.push(
        div()
            .w_full()
            .min_w_0()
            .px_3()
            .py_2()
            .rounded(px(6.))
            .bg(theme.background)
            .border_1()
            .border_color(theme.border.opacity(0.7))
            .text_sm()
            .child(sample.note.clone())
            .into_any_element(),
    );
    Content {
        status: Some(format!("给定样本 {} / {}", current + 1, last + 1).into()),
        body,
        controls: Vec::new(),
    }
}

fn pair(name: &str, value: String, cx: &App) -> impl IntoElement + use<> {
    let theme = cx.theme();
    h_flex()
        .min_w_0()
        .px_2p5()
        .py_1()
        .gap_2()
        .rounded(px(6.))
        .border_1()
        .border_color(theme.border)
        .bg(theme.background)
        .text_sm()
        .child(
            div()
                .text_color(theme.muted_foreground)
                .child(name.to_owned()),
        )
        .child(
            div()
                .min_w_0()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.foreground)
                .child(value),
        )
}

fn render_chart(
    explorer: &Explorer,
    current: usize,
    handle: &Handle,
    scroll: &ScrollHandle,
    cx: &App,
) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let largest = explorer
        .samples
        .iter()
        .fold(0_f64, |largest, sample| largest.max(sample.value));
    h_flex()
        .id("bars")
        .w_full()
        .items_end()
        .gap_2()
        .pb_2()
        .overflow_x_scroll()
        .restrict_scroll_to_axis()
        .track_scroll(scroll)
        .children(explorer.samples.iter().enumerate().map(|(index, sample)| {
            let active = index == current;
            // 先按 f64 求比例；全为零时只留基线。
            let ratio = if largest > 0. {
                (sample.value / largest) as f32
            } else {
                0.
            };
            let (handle, title) = (handle.clone(), explorer.title.clone());
            v_flex()
                .id(("bar", index))
                .debug_selector(move || format!("{title}/bar-{index}"))
                .flex_1()
                .min_w(BAR_WIDTH)
                .gap_1p5()
                .items_center()
                .cursor_pointer()
                .on_click(move |_, window, cx| {
                    handle.update(|progress| progress.index = index, window, cx);
                })
                .child(
                    v_flex()
                        .w_full()
                        .h(CHART_HEIGHT + VALUE_HEIGHT)
                        .justify_end()
                        .border_b_1()
                        .border_color(theme.border)
                        .child(
                            div()
                                .w_full()
                                .pb_0p5()
                                .text_center()
                                .text_xs()
                                .truncate()
                                .when(active, |this| this.font_weight(FontWeight::MEDIUM))
                                .text_color(if active {
                                    theme.foreground
                                } else {
                                    theme.muted_foreground
                                })
                                .child(explorer.value_text(sample)),
                        )
                        .child(
                            div()
                                .w_full()
                                .h(CHART_HEIGHT * ratio)
                                .rounded_t(px(4.))
                                .bg(theme.primary.opacity(if active { 1. } else { 0.22 }))
                                .when(!active, |this| {
                                    this.hover(|style| style.bg(theme.primary.opacity(0.38)))
                                }),
                        ),
                )
                .child(
                    div()
                        .px_1p5()
                        .py(px(1.))
                        .rounded(px(4.))
                        .text_center()
                        .text_xs()
                        .truncate()
                        .map(|this| {
                            if active {
                                this.bg(theme.primary.opacity(0.12))
                                    .text_color(theme.primary)
                                    .font_weight(FontWeight::SEMIBOLD)
                            } else {
                                this.text_color(theme.muted_foreground)
                            }
                        })
                        .child(sample.at.to_string()),
                )
        }))
}
