use std::{path::Path, sync::Arc, sync::atomic::AtomicBool};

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
    Completed, MoveRecord, Recovery, Survey,
    moves::{Ledger, unsupported},
    plan::{Item, Problem},
};

use super::{Organizer, OrganizerEvent, action, section};

/// 最多列出的可撤销的移动。
const MAX_DONE: usize = 20;

/// 等待用户确认的一项；`undoes` 是所撤销的移动。
pub(super) struct Confirmation {
    item: Item,
    undoes: Option<MoveRecord>,
}

impl Confirmation {
    pub(super) fn new(item: Item, undoes: Option<MoveRecord>) -> Self {
        Self { item, undoes }
    }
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
    /// 刚刚由 Tenon 完成的移动，它引起的文件事件不再使计划失效。
    own: Option<[std::path::PathBuf; 2]>,
}

impl State {
    pub(super) fn confirm(&mut self, confirmation: Confirmation) {
        self.notice = None;
        self.confirmation = Some(confirmation);
    }

    /// 这批事件是否只来自刚才的移动。只用于保留计划；执行前仍会重新检查。
    pub(super) fn is_own<'a>(&mut self, mut paths: impl Iterator<Item = &'a Path>) -> bool {
        let Some(own) = &self.own else {
            return false;
        };
        paths.all(|path| {
            own.iter()
                .any(|moved| path == moved || moved.parent() == Some(path))
        })
    }

    pub(super) fn is_held(&self) -> bool {
        self.held.is_some()
    }
}

impl Organizer {
    /// 读取许可与可撤销的移动，并核对上次中断的移动。
    pub(super) fn load_moves(&mut self, cx: &mut Context<Self>) {
        let (store, workspace) = (self.store.clone(), self.workspace.clone());
        let load = cx.background_spawn(async move {
            let unsupported = unsupported(&workspace);
            let recovery = store.recover_move(&workspace);
            (store.ledger(), recovery, unsupported)
        });
        self.moves.running = Some(cx.spawn(async move |this, cx| {
            let (ledger, recovery, unsupported) = load.await;
            let _ = this.update(cx, |this, cx| {
                this.moves.running = None;
                this.moves.unsupported = unsupported.map(Into::into);
                match ledger {
                    Ok(ledger) => this.moves.ledger = ledger,
                    Err(error) => cx.emit(OrganizerEvent::Failed(error.to_string().into())),
                }
                this.moves.held = None;
                match recovery {
                    Ok(Recovery::Nothing) => {}
                    Ok(Recovery::NotMoved) => {
                        this.moves.notice = Some("上次的移动没有执行，笔记仍在原处。".into());
                    }
                    Ok(Recovery::Moved(completed)) => this.register_move(*completed, cx),
                    Ok(Recovery::Hold { paths, reason }) => {
                        let paths = paths
                            .map(|(from, to)| format!("\n{}\n{}", from.display(), to.display()));
                        this.moves.held =
                            Some(format!("{reason}{}", paths.unwrap_or_default()).into());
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

    fn allow_moves(&mut self, enabled: bool, cx: &mut Context<Self>) {
        match self.store.allow_moves(enabled) {
            Ok(ledger) => {
                self.moves.ledger = ledger;
                self.moves.confirmation = None;
                if self.moves.is_held() {
                    self.load_moves(cx);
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
                            this.load_moves(cx);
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
        self.moves.own =
            Some([&record.from, &record.to].map(|path| self.workspace.root().join(path)));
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

    /// 检查能否撤销，再由用户确认。
    fn prepare_undo(&mut self, record: MoveRecord, cx: &mut Context<Self>) {
        self.moves.confirmation = None;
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
            .gap_1()
            .child(
                div().debug_selector(|| "organizer/allow-moves".into()).child(
                    Checkbox::new("allow-moves")
                        .label("允许在这个工作区移动笔记")
                        .checked(self.moves.ledger.enabled)
                        .disabled(self.moves.unsupported.is_some() || self.moves.running.is_some())
                        .on_click(cx.listener(|this, enabled: &bool, _, cx| {
                            this.allow_moves(*enabled, cx);
                        })),
                ),
            )
            .child(div().text_sm().text_color(muted).child(
                self.moves.unsupported.clone().unwrap_or_else(|| {
                    "每篇都要由你确认。只移到已有的文件夹，不修改内容、不改名、不覆盖，可以撤销。".into()
                }),
            ))
    }

    pub(super) fn render_move_notice(&self) -> Option<impl IntoElement + use<>> {
        self.moves.notice.clone().map(|notice| {
            div()
                .debug_selector(|| "organizer/move-notice".into())
                .text_sm()
                .child(notice)
        })
    }

    /// 上次的移动没有结束，且不能自动判断。
    pub(super) fn render_held(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let held = self.moves.held.clone()?;
        let theme = cx.theme();
        Some(
            v_flex()
                .debug_selector(|| "organizer/move-held".into())
                .w_full()
                .gap_1()
                .p_2()
                .rounded(theme.radius)
                .border_1()
                .border_color(theme.warning)
                .text_sm()
                .child("上次的移动需要你核对，在此之前不能移动其他笔记。Tenon 没有改动这些文件。")
                .child(held)
                .child(
                    h_flex()
                        .gap_1()
                        .child(
                            action("recheck-move", "重新核对")
                                .outline()
                                .on_click(cx.listener(|this, _, _, cx| this.load_moves(cx))),
                        )
                        .child(
                            action("forget-move", "已自行处理，删除这条记录")
                                .tooltip("只删除 Tenon 的记录，不改变笔记")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    match this.store.forget_pending_move() {
                                        Ok(()) => this.moves.held = None,
                                        Err(error) => cx
                                            .emit(OrganizerEvent::Failed(error.to_string().into())),
                                    }
                                    cx.notify();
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
                .gap_1()
                .p_2()
                .rounded(theme.radius)
                .bg(theme.muted)
                .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                .child(format!("从 {}", root.join(&item.from).display()))
                .child(format!("到 {}", root.join(&item.to).display()))
                .children(item.problems.iter().map(problem_text))
                .when(movable, |this| {
                    this.child(
                        div()
                            .text_color(theme.muted_foreground)
                            .child("内容不变。移动前会重新检查；目标已有同名文件时不会移动。"),
                    )
                })
                .child(
                    h_flex()
                        .gap_1()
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
                        .child(action("cancel-move", "取消").on_click(cx.listener(
                            |this, _, _, cx| {
                                this.moves.confirmation = None;
                                cx.notify();
                            },
                        ))),
                ),
        )
    }

    pub(super) fn render_done(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let done = &self.moves.ledger.done;
        let rows: Vec<_> = done
            .iter()
            .rev()
            .take(MAX_DONE)
            .map(|record| {
                let selector = format!("organizer/undo/{}", record.to.display());
                let undone = record.clone();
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
                            .child(div().flex_1().min_w_0().child(format!(
                                "{} → {}",
                                record.from.display(),
                                record.to.display()
                            )))
                            .child(
                                Button::new(SharedString::from(selector.clone()))
                                    .ghost()
                                    .xsmall()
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
        v_flex().w_full().when(!rows.is_empty(), |this| {
            this.child(section(format!("移动过的笔记 {}", done.len())))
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
    match broken.first() {
        None => done,
        Some(first) => format!(
            "{done}但同时有链接发生变化，共 {} 处：{}",
            broken.len(),
            problem_text(first)
        ),
    }
}
