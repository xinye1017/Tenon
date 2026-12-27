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

const CHART_HEIGHT: Pixels = px(136.);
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

    let reference = progress.reference.filter(|&i| i < explorer.samples.len());
    let chart = render_chart(explorer, current, reference, handle, &bars, cx).into_any_element();
    let title = explorer.title.clone();
    let mut body = vec![
        h_flex()
            .w_full()
            .flex_wrap()
            .gap_x(px(24.))
            .gap_y_1()
            .child(pair(&explorer.parameter, sample.at.to_string(), cx))
            .child(pair(&explorer.metric, explorer.value_text(sample), cx))
            .children(comparison(explorer, current, reference).map(|line| {
                let (label, value) = line.rsplit_once(" · ").unwrap_or(("", &line));
                pair(label, value.to_owned(), cx)
            }))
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
    body.push(super::frame::note(sample.note.clone(), cx).into_any_element());
    let pin = handle.clone();
    let mut actions = vec![
        handle
            .button("reference")
            .label(if reference.is_some() {
                "取消对照"
            } else {
                "固定当前样本"
            })
            .on_click(move |_, window, cx| {
                pin.update(
                    |p| {
                        p.reference = if p.reference.is_some() {
                            None
                        } else {
                            Some(current)
                        };
                    },
                    window,
                    cx,
                )
            })
            .into_any_element(),
    ];
    if let Some(index) = reference {
        let target = handle.clone();
        actions.push(
            handle
                .button("go-reference")
                .label("回到对照样本")
                .on_click(move |_, window, cx| target.update(|p| p.index = index, window, cx))
                .into_any_element(),
        );
    }
    Content {
        status: Some(format!("样本 {} / {}", current + 1, last + 1).into()),
        body,
        controls: actions,
    }
}

/// 用原始精度计算绝对差值。百分比指标以百分点表示，零基线也可比较。
pub(super) fn comparison(
    data: &Explorer,
    current: usize,
    reference: Option<usize>,
) -> Option<String> {
    let base = data.samples.get(reference?)?;
    let now = data.samples.get(current)?;
    let delta = now.value - base.value;
    let unit = match data.unit.as_deref() {
        Some("%") => " 个百分点".to_owned(),
        Some(unit) => format!(" {unit}"),
        None => String::new(),
    };
    let change = if delta == 0. {
        "相同".to_owned()
    } else {
        let sign = if delta > 0. { "+" } else { "−" };
        let value = delta.abs();
        let number = if (0.01..1e9).contains(&value) {
            format!("{value:.2}")
                .trim_end_matches('0')
                .trim_end_matches('.')
                .to_owned()
        } else {
            format!("{value:.3e}")
        };
        format!("{sign}{number}{unit}")
    };
    Some(format!(
        "对照 {} = {}（{}） · {change}",
        data.parameter,
        base.at,
        data.value_text(base)
    ))
}

fn pair(name: &str, value: String, cx: &App) -> impl IntoElement + use<> {
    let theme = cx.theme();
    v_flex()
        .min_w_0()
        .gap(px(4.))
        .child(
            div()
                .text_size(px(12.))
                .text_color(theme.muted_foreground)
                .child(name.to_owned()),
        )
        .child(
            div()
                .text_size(px(22.))
                .line_height(px(28.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.foreground)
                .child(value),
        )
}

fn render_chart(
    explorer: &Explorer,
    current: usize,
    reference: Option<usize>,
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
                .gap(px(4.))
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
                                .w(relative(0.72))
                                .max_w(px(84.))
                                .mx_auto()
                                .h(CHART_HEIGHT * ratio)
                                .rounded_t(px(4.))
                                .bg(if active {
                                    theme.primary
                                } else if reference == Some(index) {
                                    theme.warning
                                } else {
                                    theme.primary.opacity(0.46)
                                })
                                .when(!active && reference != Some(index), |this| {
                                    this.hover(|style| style.bg(theme.primary.opacity(0.6)))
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

#[cfg(test)]
mod tests {
    use super::comparison;
    use tenon_core::interactive::{Component, parse};

    #[test]
    fn reference_changes_are_absolute_and_safe_at_zero() {
        let Component::Explorer(data) = parse(r#"{
            "type":"explorer","version":1,"title":"测试","metric":"比例","unit":"%","parameter":"轮次",
            "samples":[{"at":1,"value":0,"note":"起点"},{"at":2,"value":7.2,"note":"变化"}]
        }"#).unwrap() else { panic!("expected explorer") };
        assert!(comparison(&data, 0, None).is_none());
        assert!(comparison(&data, 1, Some(2)).is_none());
        assert!(
            comparison(&data, 1, Some(0))
                .unwrap()
                .ends_with("+7.2 个百分点")
        );
        assert!(
            comparison(&data, 0, Some(1))
                .unwrap()
                .ends_with("−7.2 个百分点")
        );
        assert!(comparison(&data, 0, Some(0)).unwrap().ends_with("相同"));
    }
}
