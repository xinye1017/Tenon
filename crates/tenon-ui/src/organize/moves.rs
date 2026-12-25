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
    BatchRecord, BatchRecovery, Completed, MoveRecord, Plan, Recovery, Settled, Survey,
    moves::{Ledger, unsupported},
    plan::{Item, Problem},
};

use crate::surface::{Tone, badge, section_heading};

use super::{Organizer, OrganizerEvent, action};

/// 最多列出的可撤销的移动。
const MAX_DONE: usize = 20;
/// 展开时最多列出的笔记。
const MAX_ROWS: usize = 500;

/// 等待用户确认的一项；`undoes` 是所撤销的移动。
struct Confirmation {
    item: Item,
    undoes: Option<MoveRecord>,
}

impl Confirmation {
    fn new(item: Item, undoes: Option<MoveRecord>) -> Self {
        Self { item, undoes }
    }
}

/// 等待用户确认的一批；`undoes` 是所撤销的一批。
struct BatchConfirmation {
    plan: Plan,
    undoes: Option<BatchRecord>,
}

#[derive(Default)]
pub(super) struct State {
    ledger: Ledger,
    /// 工作区所在的磁盘不支持移动的原因。
    unsupported: Option<SharedString>,
    confirmation: Option<Confirmation>,
    running: Option<Task<()>>,
    /// 上次操作的结果或失败的原因。
    notice: Option<SharedString>,
    /// 等待用户处理的中断；同时暂停新的移动。
    held: Option<SharedString>,
    /// 刚刚由 Tenon 移动的笔记与所在的文件夹，它们引起的文件事件不再使计划失效。
    own: BTreeSet<PathBuf>,
    batch: Option<BatchConfirmation>,
    /// 整批移动已完成的篇数与总数。
    progress: Option<(usize, usize)>,
    cancelled: Arc<AtomicBool>,
    /// 上一批中没有移动的笔记。
    remaining: Vec<(PathBuf, PathBuf)>,
    /// 展开的一批。
    expanded: Option<String>,
}

impl Drop for State {
    fn drop(&mut self) {
        // 不再开始下一篇；已完成的部分在下次打开时登记。
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

impl State {
    fn confirm(&mut self, confirmation: Confirmation) {
        self.notice = None;
        self.batch = None;
        self.confirmation = Some(confirmation);
    }

    pub(super) fn cancel_confirmation(&mut self) {
        self.confirmation = None;
        self.batch = None;
    }

    pub(super) fn ledger(&self) -> &Ledger {
        &self.ledger
    }

    /// 这批事件是否只来自刚才的移动。只用于保留计划；执行前仍会重新检查。
    pub(super) fn is_own<'a>(&self, mut paths: impl Iterator<Item = &'a Path>) -> bool {
        paths.all(|path| self.own.contains(path))
    }

    fn expect_changes<'a>(&mut self, root: &Path, paths: impl Iterator<Item = &'a PathBuf>) {
        self.own.clear();
        for path in paths {
            let path = root.join(path);
            self.own.extend(
                path.ancestors()
                    .skip(1)
                    .take_while(|folder| *folder != root)
                    .map(Path::to_owned),
            );
            self.own.insert(path);
        }
        self.own.insert(root.to_owned());
    }

    pub(super) fn is_held(&self) -> bool {
        self.held.is_some()
    }
}

impl Organizer {
    /// 读取许可与可撤销的移动，并核对上次中断的移动。
    pub(super) fn load_moves(&mut self, give_up: bool, cx: &mut Context<Self>) {
        let (store, workspace) = (self.store.clone(), self.workspace.clone());
        let load = cx.background_spawn(async move {
            let unsupported = unsupported(&workspace);
            let recovery = store.recover_move(&workspace);
            let batch = store.recover_batch(&workspace, give_up);
            (store.ledger(), recovery, batch, unsupported)
        });
        self.moves.running = Some(cx.spawn(async move |this, cx| {
            let (ledger, recovery, batch, unsupported) = load.await;
            let _ = this.update(cx, |this, cx| {
                this.moves.running = None;
                this.moves.unsupported = unsupported.map(Into::into);
                match ledger {
                    Ok(ledger) => this.moves.ledger = ledger,
                    Err(error) => cx.emit(OrganizerEvent::Failed(error.to_string().into())),
                }
                this.moves.held = None;
                let held = |paths: Option<(PathBuf, PathBuf)>, reason: String| {
                    let paths = paths.map_or_else(String::new, |(from, to)| {
                        format!("\n{}\n{}", from.display(), to.display())
                    });
                    Some(format!("{reason}{paths}").into())
                };
                match recovery {
                    Ok(Recovery::Nothing) => {}
                    Ok(Recovery::NotMoved) => {
                        this.moves.notice = Some("上次的移动没有执行，笔记仍在原处。".into());
                    }
                    Ok(Recovery::Moved(completed)) => this.register_move(*completed, cx),
                    Ok(Recovery::Hold { paths, reason }) => {
                        this.moves.held = held(paths, reason);
                    }
                    Err(error) => this.moves.held = Some(error.to_string().into()),
                }
                match batch {
                    Ok(BatchRecovery::Nothing) => {}
                    Ok(BatchRecovery::Settled(settled)) => this.register_batch(*settled, cx),
                    Ok(BatchRecovery::Hold { paths, reason }) => {
                        this.moves.held = held(paths, reason);
                    }
                    Err(error) => this.moves.held = Some(error.to_string().into()),
                }
                cx.notify();
            });
        }));
    }

    pub(super) fn can_move(&self) -> bool {
        self.moves.ledger.enabled
            && self.moves.unsupported.is_none()
            && self.moves.held.is_none()
            && self.broken.is_none()
    }

    pub(super) fn is_moving(&self) -> bool {
        self.moves.running.is_some()
    }

    fn allow_moves(&mut self, enabled: bool, cx: &mut Context<Self>) {
        match self.store.allow_moves(enabled) {
            Ok(ledger) => {
                self.moves.ledger = ledger;
                self.moves.cancel_confirmation();
                if self.moves.is_held() {
                    self.load_moves(false, cx);
                }
            }
            Err(error) => cx.emit(OrganizerEvent::Failed(error.to_string().into())),
        }
        cx.notify();
    }

    fn survey(&self) -> impl FnOnce() -> Option<Survey> + Send + use<> {
        let (workspace, scope) = (self.workspace.clone(), self.scope.clone());
        let whole = self.plan.whole_workspace;
        let cancelled: Arc<AtomicBool> = Arc::default();
        move || Survey::scan(&workspace, |path| whole || scope.allows(path), &cancelled)
    }

    /// 执行用户刚刚确认的一项。移动前重新检查全部链接。
    fn run_move(&mut self, cx: &mut Context<Self>) {
        let Some(Confirmation { item, undoes }) = self.moves.confirmation.take() else {
            return;
        };
        if self.moves.running.is_some() || !self.can_move() {
            return;
        }
        let (store, workspace) = (self.store.clone(), self.workspace.clone());
        let (records, survey) = (self.records.clone(), self.survey());
        self.moves.notice = Some("正在重新检查并移动".into());
        let run = cx.background_spawn(async move {
            let survey = survey().ok_or_else(|| "已取消".to_owned())?;
            store
                .move_note(&workspace, &item, undoes.as_ref(), &records, &survey)
                .map_err(|error| error.to_string())
        });
        self.moves.running = Some(cx.spawn(async move |this, cx| {
            let result = run.await;
            let _ = this.update(cx, |this, cx| {
                this.moves.running = None;
                match result {
                    Ok(completed) => this.register_move(completed, cx),
                    Err(message) => {
                        this.moves.notice = Some(message.into());
                        this.plan.expire();
                        if this.store.has_pending_move() {
                            this.load_moves(false, cx);
                        }
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// 文件已经移动：更新本地记录，写下撤销凭据，最后清除待核对的记录。
    fn register_move(&mut self, completed: Completed, cx: &mut Context<Self>) {
        let record = completed.record.clone();
        self.moves.expect_changes(
            self.workspace.root(),
            [&record.from, &record.to].into_iter(),
        );
        self.records.follow_move(&record);
        self.refresh_review();
        let (store, records) = (self.store.clone(), self.records.clone());
        let (workspace, survey) = (self.workspace.clone(), self.survey());
        let earlier = std::mem::replace(&mut self.saving, Task::ready(()));
        self.moves.running = Some(cx.spawn(async move |this, cx| {
            earlier.await;
            let moved = record.clone();
            let saved = cx
                .background_spawn(async move {
                    store.save_records(&records)?;
                    let ledger = store.finish_move(completed)?;
                    let broken = survey().map(|survey| record.broken_links(&workspace, &survey));
                    Ok::<_, tenon_core::Error>((ledger, broken.unwrap_or_default()))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.moves.running = None;
                match saved {
                    Ok((ledger, broken)) => {
                        this.moves.ledger = ledger;
                        this.moves.notice = Some(finished(&moved, &broken).into());
                        this.make_plan(cx);
                    }
                    Err(error) => {
                        this.moves.held =
                            Some(format!("笔记已移动，但没有完成登记：{error}").into());
                    }
                }
                cx.notify();
            });
        }));
    }

    /// 单独检查这一篇，再由用户确认；整份计划中的结果以其他笔记一起移动为前提。
    pub(super) fn prepare_move(&mut self, item: Item, cx: &mut Context<Self>) {
        self.moves.cancel_confirmation();
        self.moves.notice = Some("正在检查链接".into());
        let (workspace, survey) = (self.workspace.clone(), self.survey());
        self.check(
            cx,
            move || {
                let item = item.again(&workspace, &survey()?);
                Some(Confirmation::new(item, None))
            },
            |this, confirmation, _| match confirmation {
                Some(confirmation) => this.moves.confirm(confirmation),
                None => this.moves.notice = None,
            },
        );
    }

    /// 在后台检查，再回到界面。
    fn check<T: Send + 'static>(
        &mut self,
        cx: &mut Context<Self>,
        check: impl FnOnce() -> T + Send + 'static,
        done: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
    ) {
        let check = cx.background_spawn(async move { check() });
        self.moves.running = Some(cx.spawn(async move |this, cx| {
            let result = check.await;
            let _ = this.update(cx, |this, cx| {
                this.moves.running = None;
                done(this, result, cx);
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// 检查一批能否撤销，再由用户确认。
    fn prepare_batch_undo(&mut self, batch: BatchRecord, cx: &mut Context<Self>) {
        self.moves.cancel_confirmation();
        if !self.plan.whole_workspace {
            self.moves.notice = Some("撤销前要检查全部链接，请先允许读取整个工作区的笔记。".into());
            return cx.notify();
        }
        self.moves.notice = Some("正在检查能否撤销".into());
        let (workspace, survey) = (self.workspace.clone(), self.survey());
        self.check(
            cx,
            move || {
                Some(BatchConfirmation {
                    plan: batch.undo_plan(&workspace, &survey()?),
                    undoes: Some(batch),
                })
            },
            |this, confirmation, _| {
                this.moves.notice = None;
                this.moves.batch = confirmation;
            },
        );
    }

    /// 执行用户刚刚确认的整份计划。
    fn run_batch(&mut self, cx: &mut Context<Self>) {
        let Some(BatchConfirmation { plan, undoes }) = self.moves.batch.take() else {
            return;
        };
        if self.is_moving() || !self.can_move() {
            return;
        }
        let total = plan.movable().count();
        let (store, workspace) = (self.store.clone(), self.workspace.clone());
        let (records, survey) = (self.records.clone(), self.survey());
        self.moves.cancelled = Arc::default();
        self.moves.progress = Some((0, total));
        self.moves.notice = None;
        self.moves.remaining.clear();
        let cancelled = self.moves.cancelled.clone();
        let (sender, receiver) = async_channel::bounded(1);
        let run = cx.background_spawn(async move {
            let survey = survey().ok_or_else(|| "已取消".to_owned())?;
            store
                .move_batch(
                    &workspace,
                    &plan,
                    undoes.as_ref(),
                    &records,
                    &survey,
                    &cancelled,
                    |done| {
                        // 界面来不及显示的中间进度可以丢弃。
                        let _ = sender.try_send(done);
                    },
                )
                .map_err(|error| error.to_string())
        });
        self.moves.running = Some(cx.spawn(async move |this, cx| {
            while let Ok(done) = receiver.recv().await {
                let _ = this.update(cx, |this, cx| {
                    this.moves.progress = Some((done, total));
                    cx.notify();
                });
            }
            let result = run.await;
            let _ = this.update(cx, |this, cx| {
                this.moves.running = None;
                this.moves.progress = None;
                match result {
                    Ok(settled) => this.register_batch(settled, cx),
                    Err(message) => {
                        this.moves.notice = Some(message.into());
                        this.plan.expire();
                        if this.store.has_pending_move() {
                            this.load_moves(false, cx);
                        }
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// 一批移动已经结束或停下：登记实际完成的部分。
    fn register_batch(&mut self, settled: Settled, cx: &mut Context<Self>) {
        let record = settled.record.clone();
        let folders = record.folders.iter().map(|(path, _)| path);
        let paths = record
            .moves
            .iter()
            .flat_map(|moved| [&moved.from, &moved.to])
            .chain(folders)
            .chain(&settled.removed);
        self.moves.expect_changes(self.workspace.root(), paths);
        for moved in &record.moves {
            self.records.follow_move(moved);
        }
        self.refresh_review();
        self.moves.remaining.clone_from(&settled.remaining);
        let summary = batch_summary(&settled);
        let (store, records) = (self.store.clone(), self.records.clone());
        let (workspace, survey) = (self.workspace.clone(), self.survey());
        let earlier = std::mem::replace(&mut self.saving, Task::ready(()));
        self.moves.running = Some(cx.spawn(async move |this, cx| {
            earlier.await;
            let saved = cx
                .background_spawn(async move {
                    store.save_records(&records)?;
                    let ledger = store.finish_batch(settled)?;
                    let broken = survey().map(|survey| record.broken_links(&workspace, &survey));
                    Ok::<_, tenon_core::Error>((ledger, broken.unwrap_or_default()))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.moves.running = None;
                match saved {
                    Ok((ledger, broken)) => {
                        this.moves.ledger = ledger;
                        this.moves.notice = Some(with_broken(summary, &broken).into());
                        this.make_plan(cx);
                    }
                    Err(error) => {
                        this.moves.held = Some(format!("{summary}但没有完成登记：{error}").into());
                    }
                }
                cx.notify();
            });
        }));
    }

    /// 检查能否撤销，再由用户确认。
    fn prepare_undo(&mut self, record: MoveRecord, cx: &mut Context<Self>) {
        self.moves.cancel_confirmation();
        if !self.plan.whole_workspace {
            self.moves.notice = Some("撤销前要检查全部链接，请先允许读取整个工作区的笔记。".into());
            return cx.notify();
        }
        let (workspace, survey) = (self.workspace.clone(), self.survey());
        self.moves.notice = Some("正在检查能否撤销".into());
        let check = cx.background_spawn(async move {
            let survey = survey().ok_or_else(|| "已取消".to_owned())?;
            record
                .undo_item(&workspace, &survey)
                .map(|item| Confirmation::new(item, Some(record)))
                .map_err(|error| error.to_string())
        });
        self.moves.running = Some(cx.spawn(async move |this, cx| {
            let result = check.await;
            let _ = this.update(cx, |this, cx| {
                this.moves.running = None;
                match result {
                    Ok(confirmation) => this.moves.confirm(confirmation),
                    Err(message) => this.moves.notice = Some(message.into()),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(super) fn render_move_permission(
        &self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let muted = cx.theme().muted_foreground;
        v_flex()
            .w_full()
            .gap_0p5()
            .child(
                div()
                    .debug_selector(|| "organizer/allow-moves".into())
                    .child(
                        Checkbox::new("allow-moves")
                            .small()
                            .label("允许在这个工作区移动笔记")
                            .checked(self.moves.ledger.enabled)
                            .disabled(
                                self.moves.unsupported.is_some() || self.moves.running.is_some(),
                            )
                            .on_click(cx.listener(|this, enabled: &bool, _, cx| {
                                this.allow_moves(*enabled, cx);
                            })),
                    ),
            )
            .child(div().pl(px(22.)).text_xs().text_color(muted).child(
                self.moves.unsupported.clone().unwrap_or_else(|| {
                    "移动前由你确认。不修改内容、不改名、不覆盖，可以撤销。".into()
                }),
            ))
    }

    /// 进度、上次操作的结果，以及没有移动的笔记。
    pub(super) fn render_move_notice(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let remaining = &self.moves.remaining;
        let theme = cx.theme();
        let border = theme.border;
        let bg = theme.title_bar.opacity(0.5);
        v_flex()
            .w_full()
            .gap_1p5()
            .text_sm()
            .children(self.moves.progress.map(|(done, total)| {
                h_flex()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(border)
                    .bg(bg)
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(Icon::new(IconName::LoaderCircle).xsmall())
                            .child(format!("已移动 {done} / {total} 篇")),
                    )
                    .child(
                        action("stop-moving", "停止")
                            .outline()
                            .xsmall()
                            .tooltip("完成正在移动的一篇后停下，其余留在原处")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.moves.cancelled.store(true, Ordering::Relaxed);
                                cx.notify();
                            })),
                    )
            }))
            .children(self.moves.notice.clone().map(|notice| {
                h_flex()
                    .debug_selector(|| "organizer/move-notice".into())
                    .w_full()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .py_2()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(border)
                    .bg(bg)
                    .child(Icon::new(IconName::Info).xsmall().flex_none())
                    .child(div().min_w_0().child(notice))
            }))
            .when(!remaining.is_empty(), |this| {
                this.child(rows(
                    "remaining",
                    remaining
                        .iter()
                        .map(|(from, to)| format!("未移动：{} → {}", from.display(), to.display())),
                    cx,
                ))
            })
    }

    /// 整份计划的概要与确认。
    pub(super) fn render_batch_entry(
        &self,
        plan: &Plan,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let count = plan.movable().count();
        if count == 0 || !self.can_move() {
            return None;
        }
        if let Some(batch) = &self.moves.batch
            && batch.undoes.is_none()
        {
            return Some(self.render_batch_confirmation(batch, cx));
        }
        let folders = plan.folders.len();
        let folders = if folders == 0 {
            String::new()
        } else {
            format!("，新建 {folders} 个文件夹")
        };
        Some(
            h_flex()
                .pt_1()
                .child(
                    action("move-all", format!("移动这 {count} 篇{folders}…"))
                        .primary()
                        .disabled(self.is_moving())
                        .on_click(cx.listener(|this, _, _, cx| {
                            let Some(plan) = this.current_plan().cloned() else {
                                return;
                            };
                            this.moves.cancel_confirmation();
                            this.moves.notice = None;
                            this.moves.batch = Some(BatchConfirmation { plan, undoes: None });
                            cx.notify();
                        })),
                )
                .into_any_element(),
        )
    }

    fn render_batch_confirmation(
        &self,
        batch: &BatchConfirmation,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let plan = &batch.plan;
        let count = plan.movable().count();
        let undo = batch.undoes.as_ref();
        let removable = undo.map_or(0, |batch| batch.folders.len());
        let ready = count > 0 || removable > 0;
        let title = match (undo.is_some(), ready) {
            (false, _) => format!("移动这 {count} 篇笔记？"),
            (true, true) => format!("把 {count} 篇笔记移回原处？"),
            (true, false) => "现在不能撤销，笔记保持原状".into(),
        };
        let muted = theme.muted_foreground;
        let card_border = theme.primary.opacity(0.35);
        let card_bg = theme.primary.opacity(0.05);
        v_flex()
            .debug_selector(|| "organizer/confirm-batch".into())
            .w_full()
            .gap_2()
            .p_3()
            .rounded(px(8.))
            .border_1()
            .border_color(card_border)
            .bg(card_bg)
            .text_sm()
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .child(badge(
                        if undo.is_some() {
                            "撤销确认"
                        } else {
                            "安全确认"
                        },
                        Tone::Primary,
                        cx,
                    ))
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(title)),
            )
            .children(
                plan.folders
                    .iter()
                    .map(|folder| format!("新建文件夹 {}", folder.display())),
            )
            .when(undo.is_some(), |this| {
                let (back, kept): (Vec<_>, Vec<_>) =
                    plan.items.iter().partition(|item| item.is_movable());
                let folders = undo.into_iter().flat_map(|batch| &batch.folders);
                this.child(rows("returning",
                    back.iter()
                        .map(|item| format!("{} → {}", item.from.display(), item.to.display())),
                    cx,
                ))
                .children(folders.map(|(folder, _)| {
                    format!("删除本批新建的文件夹 {}（仍为空时）", folder.display())
                }))
                .when(!kept.is_empty(), |this| {
                    this.child(format!("保持原状 {} 篇：", kept.len())).child(rows("staying",
                        kept.iter().map(|item| {
                            let reason = item.problems.first().map(problem_text);
                            format!("{}：{}", item.from.display(), reason.unwrap_or_default())
                        }),
                        cx,
                    ))
                })
            })
            .when(ready, |this| {
                this.child(div().text_xs().text_color(muted).child(
                    "逐篇移动，内容不变，不覆盖同名文件。中途出错会停下，已移动的不会自动搬回，由你决定继续或撤销。",
                ))
            })
            .child(
                h_flex()
                    .gap_2()
                    .when(ready, |this| {
                        this.child(
                            action(
                                "run-batch",
                                if undo.is_some() {
                                    "确认撤销"
                                } else {
                                    "确认移动"
                                },
                            )
                            .primary()
                            .on_click(cx.listener(|this, _, _, cx| this.run_batch(cx))),
                        )
                    })
                    .child(
                        action("cancel-batch", "取消")
                            .outline()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.moves.cancel_confirmation();
                                cx.notify();
                            })),
                    ),
            )
            .into_any_element()
    }

    fn render_batch(&self, batch: &BatchRecord, cx: &mut Context<Self>) -> AnyElement {
        let id = batch.id.clone();
        let expanded = self.moves.expanded.as_ref() == Some(&id);
        let undone = batch.clone();
        let place = batch.moves.first().map_or_else(String::new, |record| {
            format!("，例如 {}", record.to.display())
        });
        let folders = match batch.folders.len() {
            0 => String::new(),
            count => format!("，新建 {count} 个文件夹"),
        };
        let confirming = self
            .moves
            .batch
            .as_ref()
            .filter(|open| open.undoes.as_ref().is_some_and(|undone| undone.id == id));
        let theme = cx.theme();
        let border = theme.border;
        let bg = theme.background;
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
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(format!("一批 {} 篇{place}{folders}", batch.moves.len())),
                    )
                    .child(
                        Button::new(SharedString::from(format!("batch-detail-{id}")))
                            .ghost()
                            .xsmall()
                            .label(if expanded { "收起" } else { "详情" })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.moves.expanded = (!expanded).then(|| id.clone());
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new(SharedString::from(format!("undo-batch-{}", batch.id)))
                            .outline()
                            .xsmall()
                            .icon(IconName::Undo2)
                            .debug_selector(|| "organizer/undo-batch".into())
                            .label("撤销整批…")
                            .disabled(!self.can_move() || self.is_moving())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.prepare_batch_undo(undone.clone(), cx);
                            })),
                    ),
            )
            .when(expanded, |this| {
                this.child(rows(
                    "moved",
                    batch.moves.iter().map(|record| {
                        format!("{} → {}", record.from.display(), record.to.display())
                    }),
                    cx,
                ))
            })
            .children(confirming.map(|batch| self.render_batch_confirmation(batch, cx)))
            .into_any_element()
    }

    /// 上次的移动没有结束，且不能自动判断。
    pub(super) fn render_held(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let held = self.moves.held.clone()?;
        let theme = cx.theme();
        let warning = theme.warning;
        let warning_border = warning.opacity(0.45);
        let warning_bg = warning.opacity(0.08);
        Some(
            v_flex()
                .debug_selector(|| "organizer/move-held".into())
                .w_full()
                .gap_2()
                .p_3()
                .rounded(px(8.))
                .border_1()
                .border_color(warning_border)
                .bg(warning_bg)
                .text_sm()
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
                                .child("上次的移动需要你核对，在此之前不能移动其他笔记。Tenon 没有改动这些文件。"),
                        ),
                )
                .child(div().text_xs().child(held))
                .child(
                    h_flex()
                        .gap_2()
                        .child(
                            action("recheck-move", "重新核对")
                                .outline()
                                .on_click(cx.listener(|this, _, _, cx| this.load_moves(false, cx))),
                        )
                        .child(
                            action("forget-move", "已自行处理，不再核对这一篇")
                                .outline()
                                .tooltip("只删除 Tenon 的记录，不改变笔记")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if let Err(error) = this.store.forget_pending_move() {
                                        cx.emit(OrganizerEvent::Failed(error.to_string().into()));
                                    }
                                    this.load_moves(true, cx);
                                })),
                        ),
                ),
        )
    }

    /// `undoes` 是正在撤销的移动的 `plan_id`；移动时为 `None`。
    pub(super) fn render_confirmation(
        &self,
        from: &Path,
        undoes: Option<&str>,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let confirmation = self.moves.confirmation.as_ref()?;
        let item = &confirmation.item;
        let undone = confirmation.undoes.as_ref();
        if item.from != from || undone.map(|record| record.plan_id.as_str()) != undoes {
            return None;
        }
        let theme = cx.theme();
        let card_border = theme.primary.opacity(0.35);
        let card_bg = theme.primary.opacity(0.05);
        let movable = item.is_movable();
        let root = self.workspace.root();
        let title = match (undone.is_some(), movable) {
            (true, false) => "现在不能撤销，笔记保持原状",
            (true, true) => "把这篇笔记移回原处？",
            (false, _) => "移动这篇笔记？",
        };
        Some(
            v_flex()
                .debug_selector(|| "organizer/confirm-move".into())
                .w_full()
                .gap_1p5()
                .p_3()
                .rounded(px(8.))
                .border_1()
                .border_color(card_border)
                .bg(card_bg)
                .child(
                    h_flex()
                        .items_center()
                        .gap_2()
                        .child(badge(
                            if undone.is_some() {
                                "撤销确认"
                            } else {
                                "安全确认"
                            },
                            Tone::Primary,
                            cx,
                        ))
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(title)),
                )
                .child(
                    div()
                        .text_xs()
                        .child(format!("从 {}", root.join(&item.from).display())),
                )
                .child(
                    div()
                        .text_xs()
                        .child(format!("到 {}", root.join(&item.to).display())),
                )
                .children(item.problems.iter().map(problem_text))
                .when(movable, |this| {
                    this.child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child("内容不变。移动前会重新检查；目标已有同名文件时不会移动。"),
                    )
                })
                .child(
                    h_flex()
                        .pt_1()
                        .gap_2()
                        .when(movable, |this| {
                            this.child(
                                action(
                                    "run-move",
                                    if undone.is_some() {
                                        "确认撤销"
                                    } else {
                                        "确认移动"
                                    },
                                )
                                .primary()
                                .on_click(cx.listener(|this, _, _, cx| this.run_move(cx))),
                            )
                        })
                        .child(
                            action("cancel-move", "取消")
                                .outline()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.moves.confirmation = None;
                                    cx.notify();
                                })),
                        ),
                ),
        )
    }

    pub(super) fn render_done(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let done = &self.moves.ledger.done;
        let batches = &self.moves.ledger.batches;
        let count = done.len() + batches.iter().map(|batch| batch.moves.len()).sum::<usize>();
        let batches: Vec<_> = batches
            .iter()
            .rev()
            .map(|batch| self.render_batch(batch, cx))
            .collect();
        let theme = cx.theme();
        let border = theme.border;
        let bg = theme.background;
        let rows: Vec<_> = done
            .iter()
            .rev()
            .take(MAX_DONE)
            .map(|record| {
                let selector = format!("organizer/undo/{}", record.to.display());
                let undone = record.clone();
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
                            .child(div().flex_1().min_w_0().child(format!(
                                "{} → {}",
                                record.from.display(),
                                record.to.display()
                            )))
                            .child(
                                Button::new(SharedString::from(selector.clone()))
                                    .outline()
                                    .xsmall()
                                    .icon(IconName::Undo2)
                                    .debug_selector(move || selector.clone())
                                    .label("撤销…")
                                    .disabled(!self.can_move() || self.moves.running.is_some())
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.prepare_undo(undone.clone(), cx);
                                    })),
                            ),
                    )
                    .children(self.render_confirmation(&record.to, Some(&record.plan_id), cx))
            })
            .collect();
        v_flex()
            .w_full()
            .when(!rows.is_empty() || !batches.is_empty(), |this| {
                this.child(section_heading(
                    "移动过的笔记",
                    Some(count),
                    Tone::Neutral,
                    cx,
                ))
                .children(batches)
                .children(rows)
            })
    }
}

fn problem_text(problem: &Problem) -> String {
    match &problem.place {
        Some((path, _)) => format!("{}：{}", path.display(), problem.message),
        None => problem.message.clone(),
    }
}

fn finished(record: &MoveRecord, broken: &[Problem]) -> String {
    let done = if record.is_undo() {
        format!("已移回 {}。", record.to.display())
    } else {
        format!("已移到 {}。", record.to.display())
    };
    with_broken(done, broken)
}

fn batch_summary(settled: &Settled) -> String {
    let verb = if settled.is_undo() {
        "移回"
    } else {
        "移动"
    };
    let mut text = format!("已{verb} {} 篇", settled.record.moves.len());
    match &settled.stopped {
        None => text += "。",
        Some(reason) => {
            text += &format!(
                "，还有 {} 篇没有{verb}：{reason}。",
                settled.remaining.len()
            );
            text += if settled.is_undo() {
                "可以再次撤销其余的。"
            } else {
                "可以重新确认计划继续，或撤销已移动的。"
            };
        }
    }
    if !settled.removed.is_empty() {
        text += &format!("已删除 {} 个空文件夹。", settled.removed.len());
    }
    text
}

/// 较长时在自己的区域内滚动，不把后面的操作挤出屏幕。
fn rows(id: &'static str, lines: impl Iterator<Item = String>, cx: &App) -> Stateful<Div> {
    let mut lines: Vec<_> = lines.collect();
    let hidden = lines.len().saturating_sub(MAX_ROWS);
    lines.truncate(MAX_ROWS);
    div()
        .id(id)
        .w_full()
        .max_h(px(200.))
        .overflow_y_scroll()
        .text_color(cx.theme().muted_foreground)
        .child(
            v_flex()
                .children(lines)
                .children((hidden > 0).then(|| format!("另有 {hidden} 篇"))),
        )
}

fn with_broken(done: String, broken: &[Problem]) -> String {
    match broken.first() {
        None => done,
        Some(first) => format!(
            "{done}但同时有链接发生变化，共 {} 处：{}",
            broken.len(),
            problem_text(first)
        ),
    }
}
