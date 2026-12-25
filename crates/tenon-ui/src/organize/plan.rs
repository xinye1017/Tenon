use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use gpui_kit::{
    component::{
        ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        h_flex, v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use tenon_core::organize::{
    Plan, Survey,
    plan::{Item, Problem},
};

use crate::surface::{Tone, badge, card, section_heading, soft_card};

use super::{Organizer, action};

/// 每组最多显示的行数。
const MAX_ROWS: usize = 200;

#[derive(Default)]
pub(super) struct State {
    plan: Option<Plan>,
    /// 生成之后，文件、归类、规则或范围有变化。
    expired: bool,
    running: Option<Task<()>>,
    cancelled: Arc<AtomicBool>,
    /// 用户允许为检查链接读取整个工作区的笔记。只在本次有效。
    pub(super) whole_workspace: bool,
    expanded: Option<PathBuf>,
    /// 用户从计划中去掉的笔记。
    omitted: BTreeSet<PathBuf>,
    /// 生成计划时读到的链接；计划过期后不再使用。
    survey: Option<Arc<Survey>>,
    /// 显示全部行，而不只是前 `MAX_ROWS` 行。
    all_rows: bool,
}

impl State {
    pub(super) fn expire(&mut self) {
        self.expired = true;
        self.survey = None;
    }
}

impl Drop for State {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

impl Organizer {
    /// 重新检查全部链接并生成计划。
    pub(super) fn make_plan(&mut self, cx: &mut Context<Self>) {
        self.plan.survey = None;
        self.build_plan(cx);
    }

    /// 去掉或重新列入一篇之后，其余的结果也可能改变；链接没有变化时不再读取文件。
    fn omit(&mut self, path: &Path, omitted: bool, cx: &mut Context<Self>) {
        if omitted {
            self.plan.omitted.insert(path.to_owned());
        } else {
            self.plan.omitted.remove(path);
        }
        self.moves.cancel_confirmation();
        self.build_plan(cx);
    }

    fn build_plan(&mut self, cx: &mut Context<Self>) {
        self.plan.cancelled = Arc::default();
        self.plan.expired = false;
        self.plan.plan = None;
        let (workspace, scope) = (self.workspace.clone(), self.scope.clone());
        let (index, records) = (self.index.clone(), self.records.clone());
        let (cancelled, whole) = (self.plan.cancelled.clone(), self.plan.whole_workspace);
        let (survey, omitted) = (self.plan.survey.clone(), self.plan.omitted.clone());
        let ledger = self.moves.ledger().clone();
        let plan = cx.background_spawn(async move {
            let permitted = |path: &Path| whole || scope.allows(path);
            let survey = match survey {
                Some(survey) => survey,
                None => Arc::new(Survey::scan(&workspace, permitted, &cancelled)?),
            };
            let plan = Plan::new(
                &workspace, &index, &records, &scope, &survey, &omitted, &ledger,
            );
            Some((plan, survey))
        });
        self.plan.running = Some(cx.spawn(async move |this, cx| {
            let plan = plan.await;
            let _ = this.update(cx, |this, cx| {
                this.plan.running = None;
                (this.plan.plan, this.plan.survey) = plan.unzip();
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(super) fn current_plan(&self) -> Option<&Plan> {
        self.plan.plan.as_ref().filter(|_| !self.plan.expired)
    }

    /// 当前计划中可以移动的笔记；没有有效计划时返回 `None`。
    pub fn movable_notes(&self) -> Option<Vec<PathBuf>> {
        let movable = self.current_plan()?.movable();
        Some(movable.map(|item| item.from.clone()).collect())
    }

    pub(super) fn render_plan(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let warning_border = theme.warning.opacity(0.4);
        let warning_bg = theme.warning.opacity(0.08);
        let whole = self.plan.whole_workspace;
        let running = self.plan.running.is_some();
        v_flex()
            .w_full()
            .gap_2p5()
            .child(
                card(cx)
                    .w_full()
                    .p_3()
                    .gap_2()
                    .child(
                        div()
                            .text_sm()
                            .text_color(muted)
                            .child("列出已确认去向的笔记能否移动。生成计划只检查链接；不能移动的笔记仍可在集合中使用。"),
                    )
                    .child(self.render_move_permission(cx))
                    .child(
                        div().debug_selector(|| "organizer/plan-whole".into()).child(
                            Checkbox::new("plan-whole")
                                .small()
                                .label("允许读取整个工作区的笔记，只检查链接，不用于分类")
                                .checked(whole)
                                .on_click(cx.listener(|this, checked, _, cx| {
                                    this.plan.whole_workspace = *checked;
                                    this.plan.expire();
                                    cx.notify();
                                })),
                        ),
                    )
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .pt_1()
                            .map(|this| {
                                if running {
                                    this.child(
                                        h_flex()
                                            .items_center()
                                            .gap_1p5()
                                            .text_sm()
                                            .text_color(muted)
                                            .child(Icon::new(IconName::LoaderCircle).xsmall())
                                            .child("正在检查链接"),
                                    )
                                    .child(action("cancel-plan", "取消").outline().on_click(
                                        cx.listener(|this, _, _, cx| {
                                            this.plan.cancelled.store(true, Ordering::Relaxed);
                                            cx.notify();
                                        }),
                                    ))
                                } else {
                                    this.child(
                                        action("make-plan", "生成计划")
                                            .primary()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.make_plan(cx)
                                            })),
                                    )
                                }
                            }),
                    ),
            )
            .children(self.render_held(cx))
            .child(self.render_move_notice(cx))
            .children(self.plan.plan.as_ref().map(|plan| {
                if self.plan.expired {
                    h_flex()
                        .debug_selector(|| "organizer/plan-expired".into())
                        .w_full()
                        .items_center()
                        .gap_2()
                        .px_3()
                        .py_2()
                        .rounded(px(8.))
                        .border_1()
                        .border_color(warning_border)
                        .bg(warning_bg)
                        .text_sm()
                        .child(badge("已过期", Tone::Warning, cx))
                        .child("文件、归类或范围已改变，请重新生成计划。")
                        .into_any_element()
                } else {
                    self.render_items(plan, cx)
                }
            }))
            .child(self.render_done(cx))
    }

    fn render_items(&self, plan: &Plan, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let mut coverage = format!("已检查 {} 篇笔记的链接", plan.checked);
        if plan.unread > 0 {
            coverage += &format!("，{} 篇未获允许，没有读取", plan.unread);
        }
        if let Some(first) = plan.skipped.first() {
            coverage += &format!(
                "，{} 项无法检查，例如 {}：{}",
                plan.skipped.len(),
                first.path.display(),
                first.reason
            );
        }
        coverage += "。不含隐藏和已排除的文件夹，也不含工作区以外的引用。";
        let (movable, kept): (Vec<_>, Vec<_>) =
            plan.items.iter().partition(|item| item.is_movable());
        let group = |title: &str, tone: Tone, items: Vec<&Item>, cx: &mut Context<Self>| {
            let shown = if self.plan.all_rows {
                usize::MAX
            } else {
                MAX_ROWS
            };
            let hidden = items.len().saturating_sub(shown);
            let count = items.len();
            let rows: Vec<_> = items
                .into_iter()
                .take(shown)
                .map(|item| self.render_plan_item(item, cx))
                .collect();
            v_flex()
                .w_full()
                .child(section_heading(title.to_owned(), Some(count), tone, cx))
                .children(rows)
                .children((hidden > 0).then(|| {
                    h_flex().child(
                        Button::new(SharedString::from(format!("all-{title}")))
                            .ghost()
                            .small()
                            .label(format!("另有 {hidden} 篇，全部显示"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.plan.all_rows = true;
                                cx.notify();
                            })),
                    )
                }))
        };
        v_flex()
            .debug_selector(|| "organizer/plan-items".into())
            .w_full()
            .gap_1p5()
            .child(
                soft_card(cx)
                    .w_full()
                    .px_3()
                    .py_2()
                    .text_xs()
                    .text_color(muted)
                    .child(coverage),
            )
            .when(plan.items.is_empty(), |this| {
                this.child(
                    div()
                        .text_sm()
                        .text_color(muted)
                        .py_2()
                        .child("没有需要移动的笔记。先在“笔记”中确认归类。"),
                )
            })
            .children(self.render_batch_entry(plan, cx))
            .child(group("可以移动", Tone::Success, movable, cx))
            .child(group("保留在原处", Tone::Neutral, kept, cx))
            .children(self.render_omitted(cx))
            .into_any_element()
    }

    fn render_omitted(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let omitted = &self.plan.omitted;
        let border = cx.theme().border;
        let bg = cx.theme().background;
        let rows: Vec<_> = omitted
            .iter()
            .take(MAX_ROWS)
            .map(|path| {
                let selector = format!("organizer/plan-restore/{}", path.display());
                let restored = path.clone();
                h_flex()
                    .w_full()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .mb_1()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(border)
                    .bg(bg)
                    .text_sm()
                    .child(div().flex_1().min_w_0().child(path.display().to_string()))
                    .child(
                        Button::new(SharedString::from(selector.clone()))
                            .outline()
                            .xsmall()
                            .debug_selector(move || selector.clone())
                            .label("重新列入")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.omit(&restored, false, cx);
                            })),
                    )
            })
            .collect();
        (!omitted.is_empty()).then(|| {
            v_flex()
                .w_full()
                .child(section_heading(
                    "已去掉",
                    Some(omitted.len()),
                    Tone::Neutral,
                    cx,
                ))
                .children(rows)
        })
    }

    fn render_plan_item(&self, item: &Item, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let border = theme.border;
        let bg = theme.background;
        let detail_bg = theme.title_bar.opacity(0.55);
        let detail_border = theme.border.opacity(0.6);
        let text = item.from.display().to_string();
        let expanded = self.plan.expanded.as_ref() == Some(&item.from);
        let movable = item.is_movable();
        let summary = match item.problems.as_slice() {
            [] => "没有受影响的链接".to_owned(),
            [first] => first.message.clone(),
            [first, rest @ ..] => format!("{}，另有 {} 项", first.message, rest.len()),
        };
        let button = |name: &str, label: &'static str| {
            let selector = format!("organizer/{name}/{text}");
            Button::new(SharedString::from(selector.clone()))
                .ghost()
                .xsmall()
                .debug_selector(move || selector.clone())
                .label(label)
        };
        let (detail, omitted) = (item.from.clone(), item.from.clone());
        let revision: String = String::from(item.revision).chars().take(12).collect();
        v_flex()
            .w_full()
            .px_3()
            .py_2()
            .mb_1p5()
            .rounded(px(8.))
            .border_1()
            .border_color(border)
            .bg(bg)
            .gap_1p5()
            .text_sm()
            .child(
                h_flex()
                    .w_full()
                    .items_center()
                    .gap_2()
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
                                        div()
                                            .min_w_0()
                                            .truncate()
                                            .font_weight(FontWeight::MEDIUM)
                                            .child(format!("{text} → {}", item.to.display())),
                                    )
                                    .child(if movable {
                                        badge("可移动", Tone::Success, cx)
                                    } else {
                                        badge("保留原处", Tone::Neutral, cx)
                                    }),
                            )
                            .child(div().pl(px(20.)).text_xs().text_color(muted).child(summary)),
                    )
                    .children(self.can_move().then(|| {
                        let item = item.clone();
                        button("move", "移动…")
                            .outline()
                            .disabled(!movable || self.is_moving())
                            .tooltip("只移动这一篇")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.prepare_move(item.clone(), cx);
                            }))
                    }))
                    .child(
                        button("plan-detail", if expanded { "收起" } else { "详情" }).on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.plan.expanded = (!expanded).then(|| detail.clone());
                                cx.notify();
                            }),
                        ),
                    )
                    .child(
                        button("plan-omit", "不列入")
                            .tooltip("只从这份计划中去掉，归类保持不变")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.omit(&omitted, true, cx);
                            })),
                    ),
            )
            .children(self.render_confirmation(&item.from, None, cx))
            .when(expanded, |this| {
                this.child(
                    v_flex()
                        .w_full()
                        .px_2p5()
                        .py_1p5()
                        .gap_1()
                        .rounded(px(6.))
                        .bg(detail_bg)
                        .border_1()
                        .border_color(detail_border)
                        .text_xs()
                        .children(item.problems.iter().enumerate().map(|(index, problem)| {
                            self.render_problem(&item.from, index, problem, cx)
                        }))
                        .child(div().text_color(muted).child(format!(
                            "依据：人工确认；修订 {revision}；规则第 {} 版",
                            self.policy.rules.revision()
                        ))),
                )
            })
            .into_any_element()
    }

    fn render_problem(
        &self,
        item: &Path,
        index: usize,
        problem: &Problem,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let place = problem.place.clone().map(|(path, range)| {
            let selector = format!("organizer/problem/{}/{index}", item.display());
            Button::new(SharedString::from(selector.clone()))
                .link()
                .xsmall()
                .debug_selector(move || selector.clone())
                .label(path.display().to_string())
                .tooltip("在原文中查看")
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.open(&path, Some(range.clone()), cx);
                }))
        });
        h_flex()
            .gap_2()
            .children(place)
            .child(problem.message.clone())
            .into_any_element()
    }
}
