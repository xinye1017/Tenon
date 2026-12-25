use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use gpui_kit::{
    component::{
        ActiveTheme as _, Disableable as _, Sizable as _,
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

use super::{Organizer, action, moves, section};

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
}

impl State {
    pub(super) fn expire(&mut self) {
        self.expired = true;
    }
}

impl Drop for State {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

impl Organizer {
    pub(super) fn make_plan(&mut self, cx: &mut Context<Self>) {
        self.plan.cancelled = Arc::default();
        self.plan.expired = false;
        self.plan.plan = None;
        let (workspace, scope) = (self.workspace.clone(), self.scope.clone());
        let (index, records) = (self.index.clone(), self.records.clone());
        let (cancelled, whole) = (self.plan.cancelled.clone(), self.plan.whole_workspace);
        let plan = cx.background_spawn(async move {
            let permitted = |path: &Path| whole || scope.allows(path);
            let survey = Survey::scan(&workspace, permitted, &cancelled)?;
            Some(Plan::new(&workspace, &index, &records, &scope, &survey))
        });
        self.plan.running = Some(cx.spawn(async move |this, cx| {
            let plan = plan.await;
            let _ = this.update(cx, |this, cx| {
                this.plan.running = None;
                this.plan.plan = plan;
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// 当前计划中可以移动的笔记；没有有效计划时返回 `None`。
    pub fn movable_notes(&self) -> Option<Vec<PathBuf>> {
        let plan = self.plan.plan.as_ref().filter(|_| !self.plan.expired)?;
        let movable = plan.items.iter().filter(|item| item.is_movable());
        Some(movable.map(|item| item.from.clone()).collect())
    }

    pub(super) fn render_plan(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let muted = cx.theme().muted_foreground;
        let whole = self.plan.whole_workspace;
        let running = self.plan.running.is_some();
        v_flex()
            .w_full()
            .gap_2()
            .child(section("整理计划"))
            .child(div().text_sm().text_color(muted).child(
                "列出已确认去向的笔记能否移动。生成计划只检查链接；不能移动的笔记仍可在集合中使用。",
            ))
            .child(self.render_move_permission(cx))
            .children(self.render_held(cx))
            .child(
                div().debug_selector(|| "organizer/plan-whole".into()).child(
                    Checkbox::new("plan-whole")
                        .label("允许读取整个工作区的笔记，只检查链接，不用于分类")
                        .checked(whole)
                        .on_click(cx.listener(|this, checked, _, cx| {
                            this.plan.whole_workspace = *checked;
                            this.plan.expire();
                            cx.notify();
                        })),
                ),
            )
            .child(h_flex().gap_2().map(|this| {
                if running {
                    this.child(div().text_sm().child("正在检查链接"))
                        .child(action("cancel-plan", "取消").on_click(cx.listener(
                            |this, _, _, cx| {
                                this.plan.cancelled.store(true, Ordering::Relaxed);
                                cx.notify();
                            },
                        )))
                } else {
                    this.child(
                        action("make-plan", "生成计划")
                            .outline()
                            .on_click(cx.listener(|this, _, _, cx| this.make_plan(cx))),
                    )
                }
            }))
            .children(self.render_move_notice())
            .children(self.plan.plan.as_ref().map(|plan| {
                if self.plan.expired {
                    div()
                        .debug_selector(|| "organizer/plan-expired".into())
                        .text_sm()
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
        let group = |title: &str, items: Vec<&Item>, cx: &mut Context<Self>| {
            let hidden = items.len().saturating_sub(MAX_ROWS);
            let count = items.len();
            let rows: Vec<_> = items
                .into_iter()
                .take(MAX_ROWS)
                .map(|item| self.render_plan_item(item, cx))
                .collect();
            v_flex()
                .w_full()
                .child(section(format!("{title} {count}")))
                .children(rows)
                .children((hidden > 0).then(|| format!("另有 {hidden} 篇")))
        };
        v_flex()
            .debug_selector(|| "organizer/plan-items".into())
            .w_full()
            .gap_1()
            .child(div().text_sm().text_color(muted).child(coverage))
            .when(plan.items.is_empty(), |this| {
                this.child("没有需要移动的笔记。先在“笔记”中确认归类。")
            })
            .child(group("可以移动", movable, cx))
            .child(group("保留在原处", kept, cx))
            .into_any_element()
    }

    fn render_plan_item(&self, item: &Item, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let text = item.from.display().to_string();
        let expanded = self.plan.expanded.as_ref() == Some(&item.from);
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
            .py_1()
            .border_b_1()
            .border_color(cx.theme().border)
            .text_sm()
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(format!("{text} → {}", item.to.display()))
                            .child(div().text_color(muted).child(summary)),
                    )
                    .children(self.can_move().then(|| {
                        let item = item.clone();
                        button("move", "移动…")
                            .disabled(!item.is_movable())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.moves
                                    .confirm(moves::Confirmation::new(item.clone(), None));
                                cx.notify();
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
                                if let Some(plan) = &mut this.plan.plan {
                                    plan.items.retain(|item| item.from != omitted);
                                    cx.notify();
                                }
                            })),
                    ),
            )
            .children(self.render_confirmation(&item.from, None, cx))
            .when(expanded, |this| {
                this.children(
                    item.problems.iter().enumerate().map(|(index, problem)| {
                        self.render_problem(&item.from, index, problem, cx)
                    }),
                )
                .child(div().text_color(muted).child(format!(
                    "依据：人工确认；修订 {revision}；规则第 {} 版",
                    self.policy.rules.revision()
                )))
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
