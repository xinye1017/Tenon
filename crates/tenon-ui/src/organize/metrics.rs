use gpui_kit::{
    component::{ActiveTheme as _, Disableable as _, Sizable as _, h_flex, v_flex},
    prelude::FluentBuilder as _,
    *,
};
use tenon_core::organize::{LocalRules, Metrics, Recall, decide, metrics};

use crate::surface::{Tone, card, count_pill, soft_card};

use super::{Organizer, action};

/// 最近一次回测。规则或范围改变后不再显示。
#[derive(Default)]
pub(super) struct State {
    shown: Option<(u64, Metrics)>,
    running: Option<Task<()>>,
}

impl Organizer {
    /// 只在本机计算，不发送内容。
    fn measure(&mut self, cx: &mut Context<Self>) {
        let samples = metrics::samples(&self.index, &self.records);
        let (scope, records) = (self.scope.clone(), self.records.clone());
        let rules = self.policy.rules.current().clone();
        let measured = cx.background_spawn(async move {
            let recall = Recall::new(&scope, &rules, &records);
            let version = decide::version(&rules);
            let provider = LocalRules::new(&rules);
            let basis = (scope.revision, version.as_str());
            let metrics = metrics::measure(&provider, basis, &recall, &samples, Some(0.));
            (scope.revision, metrics)
        });
        self.metrics.running = Some(cx.spawn(async move |this, cx| {
            let measured = measured.await;
            let _ = this.update(cx, |this, cx| {
                this.metrics.running = None;
                this.metrics.shown = Some(measured);
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(super) fn render_metrics(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let fg = theme.foreground;
        let count = self.records.holdout(&self.index).count();
        let running = self.metrics.running.is_some();
        let version = decide::version(self.policy.rules.current());
        let shown = self
            .metrics
            .shown
            .as_ref()
            .filter(|(scope, metrics)| *scope == self.scope.revision && metrics.rules == version)
            .map(|(_, metrics)| metrics);
        card(cx)
            .debug_selector(|| "organizer/metrics".into())
            .w_full()
            .p_3p5()
            .gap_2p5()
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(fg)
                                    .child("回测"),
                            )
                            .child(count_pill(count, Tone::Neutral, cx)),
                    )
                    .child(
                        action("measure", if running { "正在回测" } else { "回测" })
                            .outline()
                            .small()
                            .disabled(count == 0 || running)
                            .on_click(cx.listener(|this, _, _, cx| this.measure(cx))),
                    ),
            )
            .child(div().text_sm().text_color(muted).child(if count == 0 {
                "没有留出的笔记。归类时取消“同时作为学习示例”，即可留出用于回测。"
            } else {
                "用从未用于学习的笔记检验现行规则。只在本机计算。"
            }))
            .when_some(shown, |this, metrics| {
                let tiles = stat_tiles(metrics);
                let details = detail_lines(metrics);
                this.child(
                    h_flex()
                        .w_full()
                        .flex_wrap()
                        .gap_2()
                        .children(tiles.into_iter().map(|(label, value)| {
                            soft_card(cx)
                                .min_w(px(110.))
                                .flex_1()
                                .px_3()
                                .py_2()
                                .gap_0p5()
                                .child(div().text_xs().text_color(muted).child(label))
                                .child(
                                    div()
                                        .text_base()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(fg)
                                        .child(value),
                                )
                        })),
                )
                .child(
                    v_flex()
                        .w_full()
                        .gap_1()
                        .text_xs()
                        .text_color(muted)
                        .children(details),
                )
                .child(div().text_xs().text_color(muted).child(
                    "启用规则时会避开与已确认归类的冲突，因此误归率偏低，不代表对新笔记的效果。",
                ))
            })
    }
}

fn rate(value: Option<f64>) -> String {
    value.map_or("无数据".to_owned(), |value| {
        format!("{:.0}%", value * 100.)
    })
}

fn stat_tiles(metrics: &Metrics) -> Vec<(&'static str, String)> {
    vec![
        ("留出样本", format!("{} 篇", metrics.total)),
        ("准确率", rate(metrics.accuracy)),
        ("建议正确率", rate(metrics.precision)),
        ("覆盖率", rate(metrics.coverage)),
        ("弃权率", rate(metrics.abstention)),
        ("误归率", rate(metrics.misfiled)),
    ]
}

fn detail_lines(metrics: &Metrics) -> Vec<String> {
    let recall = &metrics.recall;
    vec![
        format!(
            "建议 {} 篇 · 正确 {} · 误归 {} · 需人工判断 {}",
            metrics.suggested, metrics.correct, metrics.wrong, metrics.asked
        ),
        if recall.categories > recall.limit {
            format!(
                "候选召回 {}（{}/{}）",
                rate(recall.rate()),
                recall.found,
                recall.total
            )
        } else {
            format!("只有 {} 个目标，没有筛选候选", recall.categories)
        },
        format!(
            "{} · {} · 规则 {}",
            metrics.provider, metrics.environment, metrics.rules
        ),
        format!(
            "文件名、标题、标签只在本机处理。平均判断耗时 {}，费用 0。无可靠概率。",
            metrics
                .latency_us
                .map_or("无".into(), |v| format!("{v:.1} µs"))
        ),
    ]
}
