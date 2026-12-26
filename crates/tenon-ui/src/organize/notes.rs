use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

use gpui_kit::{
    component::{
        ActiveTheme as _, Icon, IconName, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex, v_flex,
    },
    *,
};
use tenon_core::organize::{Evidence, Judgment, Outcome, SuspectedRename, classify::Answer};

use crate::surface::{Tone, badge, section_heading};

use super::{Organizer, action, model::Outgoing};

/// 每组最多显示的行数；筛选请使用集合。
const MAX_ROWS: usize = 200;

impl Organizer {
    pub(super) fn render_notes(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (confirmed, open): (Vec<_>, Vec<_>) = self
            .index
            .notes
            .keys()
            .partition(|path| self.records.outcome(path).is_some());
        let (suggested, waiting): (Vec<_>, Vec<_>) = open
            .into_iter()
            .partition(|path| self.judgments.get(path).target().is_some());
        let suspected = &self.suspected;
        let listed: BTreeSet<_> = suspected.iter().map(|item| item.from.as_path()).collect();
        let lost: Vec<_> = self
            .records
            .lost(&self.index)
            .filter(|path| !listed.contains(path))
            .map(Path::to_owned)
            .collect();
        let mut content = v_flex()
            .w_full()
            .gap_0p5()
            .child(self.render_progress(cx))
            .children(self.render_question(cx));
        // 扫描未完成时，尚未读到的笔记不能算作丢失。
        if self.progress.is_none() {
            if !suspected.is_empty() {
                content = content
                    .child(section_heading(
                        "疑似重命名",
                        Some(suspected.len()),
                        Tone::Warning,
                        cx,
                    ))
                    .children(
                        suspected
                            .iter()
                            .take(MAX_ROWS)
                            .map(|item| self.render_suspected(item, cx)),
                    );
            }
            if !lost.is_empty() {
                content = content
                    .child(section_heading(
                        "来源失效",
                        Some(lost.len()),
                        Tone::Danger,
                        cx,
                    ))
                    .children(
                        lost.into_iter()
                            .take(MAX_ROWS)
                            .map(|path| self.render_lost(path, cx)),
                    );
            }
        }
        let mut model = [
            self.render_model_entry(&waiting, cx),
            matches!(self.request, Some(Outgoing::Classify(_)))
                .then(|| self.render_request(cx))
                .flatten(),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>();
        for (title, tone, paths) in [
            ("有建议", Tone::Primary, suggested),
            ("待判断", Tone::Neutral, waiting),
            ("已确认", Tone::Success, confirmed),
        ] {
            let extra = if title == "待判断" {
                std::mem::take(&mut model)
            } else {
                Vec::new()
            };
            let hidden = paths.len().saturating_sub(MAX_ROWS);
            content = content
                .child(
                    section_heading(title, Some(paths.len()), tone, cx)
                        .pt_2()
                        .pb_0p5(),
                )
                .children(extra)
                .children(
                    paths
                        .into_iter()
                        .take(MAX_ROWS)
                        .map(|path| self.render_note(path, cx)),
                )
                .children((hidden > 0).then(|| {
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .py_1()
                        .child(format!("另有 {hidden} 篇，可用集合筛选"))
                }));
        }
        content
    }

    pub(super) fn render_note(&self, path: &Path, cx: &mut Context<Self>) -> AnyElement {
        let text = path.display().to_string();
        let button = |name: &str, label: String| {
            let selector = format!("organizer/{name}/{text}");
            Button::new(SharedString::from(format!("{name}-{text}")))
                .ghost()
                .xsmall()
                .debug_selector(move || selector.clone())
                .label(label)
        };
        let decide = |name: &str, label: String, outcome: Outcome, cx: &mut Context<Self>| {
            let path = path.to_owned();
            button(name, label).on_click(cx.listener(move |this, _, _, cx| {
                this.confirm(&path, outcome.clone(), cx);
            }))
        };
        let actions: Vec<AnyElement> = match self.records.outcome(path) {
            Some(outcome) => {
                let learned = self.records.is_example(path);
                let tone = match outcome {
                    Outcome::Keep => Tone::Neutral,
                    Outcome::Target(_) => Tone::Success,
                };
                let path = path.to_owned();
                let example = path.clone();
                vec![
                    badge(self.outcome_text(outcome), tone, cx).into_any_element(),
                    button(
                        "learn",
                        if learned {
                            "不再用于学习"
                        } else {
                            "用于学习"
                        }
                        .into(),
                    )
                    .outline()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if learned {
                            this.records.forget_example(&example);
                            this.examples_changed(cx);
                        } else {
                            this.learn(&example, "", cx);
                        }
                    }))
                    .into_any_element(),
                    button("withdraw", "撤回".into())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.records.withdraw(&path);
                            this.examples_changed(cx);
                        }))
                        .into_any_element(),
                ]
            }
            None => {
                let suggested = self.judgments.get(path).target();
                let accept = suggested
                    .and_then(|id| self.scope.target(id))
                    .map(|target| {
                        decide(
                            "accept",
                            format!("确认归入 {}", target.name),
                            Outcome::Target(target.id.clone()),
                            cx,
                        )
                        .primary()
                        .icon(IconName::Check)
                        .into_any_element()
                    });
                let targets = self
                    .scope
                    .targets
                    .iter()
                    .filter(|target| suggested != Some(target.id.as_str()));
                let targets = targets.map(|target| {
                    let outcome = Outcome::Target(target.id.clone());
                    (target.name.as_str(), target.name.clone(), outcome, true)
                });
                let others = targets
                    .chain([("keep", "保留原处".to_owned(), Outcome::Keep, false)])
                    .map(|(name, label, outcome, outline)| {
                        let btn = decide(name, label, outcome, cx);
                        if outline {
                            btn.outline().into_any_element()
                        } else {
                            btn.into_any_element()
                        }
                    });
                accept.into_iter().chain(others).collect()
            }
        };
        let heading = self
            .index
            .notes
            .get(path)
            .and_then(|note| note.headings.first())
            .cloned();
        let target = path.to_owned();
        let range = heading.as_ref().map(|heading| heading.range.clone());
        let reasons = self
            .records
            .outcome(path)
            .is_none()
            .then(|| self.render_reasons(path, cx))
            .flatten();
        let theme = cx.theme();
        let border = theme.border;
        let bg = theme.background;
        let muted = theme.muted_foreground;
        let row = h_flex()
            .w_full()
            .items_center()
            .gap_3()
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1p5()
                            .min_w_0()
                            .child(
                                Icon::new(IconName::FileText)
                                    .xsmall()
                                    .flex_none()
                                    .text_color(muted),
                            )
                            .child(
                                button(
                                    "open",
                                    heading.map_or_else(|| text.clone(), |heading| heading.text),
                                )
                                .font_weight(FontWeight::MEDIUM)
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.open(&target, range.clone(), cx);
                                    },
                                )),
                            ),
                    )
                    .child(
                        div()
                            .pl(px(20.))
                            .text_xs()
                            .truncate()
                            .text_color(muted)
                            .child(format!("当前位置 {text}")),
                    ),
            )
            .child(
                h_flex()
                    .flex_none()
                    .flex_wrap()
                    .items_center()
                    .gap_1p5()
                    .children(actions),
            );
        v_flex()
            .w_full()
            .px_3()
            .py_1p5()
            .mb_1()
            .rounded(px(8.))
            .border_1()
            .border_color(border)
            .bg(bg)
            .gap_1()
            .child(row)
            .children(reasons)
            .into_any_element()
    }

    /// 建议或冲突的依据；默认一行，展开后可以跳到原文。
    fn render_reasons(&self, path: &Path, cx: &mut Context<Self>) -> Option<AnyElement> {
        let evidence = self.judgments.get(path).evidence();
        let candidate = self.candidates.get(path);
        if evidence.is_empty() && candidate.is_none() {
            return None;
        }
        let target_name = |id: &str| {
            self.scope
                .target(id)
                .map_or("未知目标", |target| target.name.as_str())
        };
        let expanded = self.explained.as_deref() == Some(path);
        let theme = cx.theme();
        let box_bg = theme.title_bar.opacity(0.55);
        let box_border = theme.border.opacity(0.6);
        let muted = theme.muted_foreground;
        let mut content = v_flex()
            .w_full()
            .px_2()
            .py_1()
            .rounded(px(6.))
            .bg(box_bg)
            .border_1()
            .border_color(box_border)
            .gap_1()
            .text_xs()
            .text_color(muted);
        if let Some(first) = evidence.first() {
            let summary = match self.judgments.get(path) {
                Judgment::Conflict(_) => "规则指向不同目标，请选择".to_owned(),
                _ => format!("{}“{}”", first.field.name(), first.text),
            };
            let toggled = path.to_owned();
            let selector = format!("organizer/why/{}", path.display());
            content = content.child(
                h_flex()
                    .items_center()
                    .gap_1p5()
                    .child(div().min_w_0().truncate().child(summary))
                    .child(
                        Button::new(SharedString::from(selector.clone()))
                            .ghost()
                            .xsmall()
                            .debug_selector(move || selector.clone())
                            .label(if expanded { "收起" } else { "为什么" })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.explained = (!expanded).then(|| toggled.clone());
                                cx.notify();
                            })),
                    ),
            );
        }
        if expanded {
            for (index, item) in evidence.iter().enumerate() {
                let rule = self
                    .policy
                    .rules
                    .current()
                    .rules
                    .iter()
                    .find(|rule| rule.id == item.rule);
                let text =
                    rule.map_or_else(String::new, |rule| rule.describe(target_name(&rule.target)));
                content = content
                    .child(text)
                    .child(self.render_evidence(path, item, index, cx));
            }
        }
        if let Some(candidate) = candidate {
            let name = "模型";
            content = match &candidate.answer {
                Answer::Suggest { target, evidence } => content
                    .child(
                        h_flex()
                            .items_center()
                            .gap_1p5()
                            .child(badge("模型建议", Tone::Primary, cx))
                            .child(format!(
                                "{name}建议 {}：{}",
                                target_name(target),
                                candidate.reason
                            )),
                    )
                    .children(
                        evidence
                            .iter()
                            .enumerate()
                            .map(|(index, item)| self.render_evidence(path, item, index + 100, cx)),
                    ),
                Answer::Abstain => content.child(format!("{name}无法判断：{}", candidate.reason)),
                Answer::Refused => {
                    content.child(format!("{name}的回答未采用：{}", candidate.reason))
                }
            };
        }
        Some(content.into_any_element())
    }

    fn render_evidence(
        &self,
        path: &Path,
        item: &Evidence,
        index: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let label = format!("{}“{}”", item.field.name(), item.text);
        let Some(range) = item.range.clone() else {
            return div().child(label).into_any_element();
        };
        let target = path.to_owned();
        let selector = format!("organizer/evidence/{}/{index}", path.display());
        h_flex()
            .child(
                Button::new(SharedString::from(selector.clone()))
                    .link()
                    .xsmall()
                    .debug_selector(move || selector.clone())
                    .label(label)
                    .tooltip("在原文中查看")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.open(&target, Some(range.clone()), cx);
                    })),
            )
            .into_any_element()
    }

    fn render_suspected(&self, item: &SuspectedRename, cx: &mut Context<Self>) -> AnyElement {
        let single = item.to.len() == 1;
        let theme = cx.theme();
        let warning = theme.warning;
        let warning_border = warning.opacity(0.45);
        let warning_bg = warning.opacity(0.06);
        let muted = theme.muted_foreground;
        let candidates = item.to.iter().enumerate().map(|(index, to)| {
            let (item, to) = (item.clone(), to.clone());
            h_flex()
                .items_center()
                .gap_2()
                .text_sm()
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .child(format!("→ {}", to.display())),
                )
                .child(
                    Button::new(SharedString::from(format!(
                        "link-{}-{index}",
                        item.from.display()
                    )))
                    .outline()
                    .xsmall()
                    .label("关联")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.records.link(&item, &to);
                        this.save_records(cx);
                    })),
                )
        });
        let separate = item.clone();
        v_flex()
            .w_full()
            .gap_1p5()
            .p_3()
            .mb_1p5()
            .rounded(px(8.))
            .border_1()
            .border_color(warning_border)
            .bg(warning_bg)
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .child(
                        Icon::new(IconName::TriangleAlert)
                            .xsmall()
                            .flex_none()
                            .text_color(warning),
                    )
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .text_sm()
                            .child(format!("{} 已不在原处", item.from.display())),
                    ),
            )
            .children((!single).then(|| {
                div()
                    .text_xs()
                    .text_color(muted)
                    .child("有多份内容相同的笔记，请核对后选择")
            }))
            .children(candidates)
            .child(
                h_flex().child(action("separate", "独立保留").outline().xsmall().on_click(
                    cx.listener(move |this, _, _, cx| {
                        this.records.keep_separate(separate.clone());
                        this.save_records(cx);
                    }),
                )),
            )
            .into_any_element()
    }

    fn render_lost(&self, path: PathBuf, cx: &mut Context<Self>) -> AnyElement {
        let text = path.display().to_string();
        let theme = cx.theme();
        let danger = theme.danger;
        let danger_border = danger.opacity(0.4);
        let danger_bg = danger.opacity(0.06);
        h_flex()
            .w_full()
            .items_center()
            .gap_2()
            .px_3()
            .py_2()
            .mb_1p5()
            .rounded(px(8.))
            .border_1()
            .border_color(danger_border)
            .bg(danger_bg)
            .text_sm()
            .child(
                Icon::new(IconName::TriangleAlert)
                    .xsmall()
                    .flex_none()
                    .text_color(danger),
            )
            .child(div().flex_1().min_w_0().truncate().child(text.clone()))
            .child(
                Button::new(SharedString::from(format!("forget-{text}")))
                    .outline()
                    .xsmall()
                    .label("删除记录")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.records.withdraw(&path);
                        this.save_records(cx);
                    })),
            )
            .into_any_element()
    }
}
