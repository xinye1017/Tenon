mod collections;
mod learning;
mod model;
mod notes;
mod plan;
mod review;
mod setup;

use std::{
    collections::BTreeMap,
    ops::Range,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use crate::assistant::Assistant;
use gpui_kit::{
    component::{
        ActiveTheme as _, Selectable as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{InputEvent, InputState},
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use tenon_core::{
    organize::{
        Index, Judgments, Outcome, Policy, Progress, Proposal, Records, Review, Round, Scope,
        Store, classify::Candidate,
    },
    watcher::Changes,
    workspace::Workspace,
};

pub enum OrganizerEvent {
    /// 在阅读器中打开笔记，并跳到原文中的位置。
    Open(PathBuf, Option<Range<usize>>),
    Failed(SharedString),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Setup,
    Notes,
    Collections,
    Rules,
    Plan,
}

/// 整理页。只读取用户选择的范围；决定写入应用数据目录，不移动文件。
pub struct Organizer {
    workspace: Workspace,
    store: Store,
    scope: Scope,
    index: Index,
    records: Records,
    policy: Policy,
    judgments: Judgments,
    /// 展开依据的笔记。
    explained: Option<PathBuf>,
    assistant: Entity<Assistant>,
    data_directory: PathBuf,
    /// 等待用户核对后发送的内容。
    request: Option<model::Outgoing>,
    asking: Option<Task<()>>,
    request_error: Option<SharedString>,
    candidates: BTreeMap<PathBuf, Candidate>,
    round: Round,
    prompt: learning::Prompt,
    reason: Entity<InputState>,
    proposal: Option<Proposal>,
    review: Review,
    /// 预览在确认时已经过期，需要重新确认。
    review_updated: bool,
    guidance: Option<review::GuidanceDraft>,
    plan: plan::State,
    drafting: Task<()>,
    page: Page,
    /// 整理数据损坏时只显示原因，不写入。
    broken: Option<SharedString>,
    /// 可以选择的文件夹与笔记，相对工作区根目录。
    choices: Vec<setup::Choice>,
    progress: Option<Progress>,
    cancelled: Arc<AtomicBool>,
    scanning: Task<()>,
    saving: Task<()>,
    name: Entity<InputState>,
    heading: Entity<InputState>,
    collection: Option<usize>,
    /// 已按过一次“清除”，等待再次确认。
    clearing: bool,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<OrganizerEvent> for Organizer {}

impl Drop for Organizer {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

impl Organizer {
    pub fn new(
        workspace: Workspace,
        data_directory: &Path,
        assistant: Entity<Assistant>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let store = Store::new(data_directory, &workspace);
        let mut broken = None;
        let mut loaded = |error: tenon_core::Error| broken = Some(error.to_string().into());
        let scope = store.scope().map_err(&mut loaded).unwrap_or_default();
        let records = store.records().map_err(&mut loaded).unwrap_or_default();
        let policy = store.policy().map_err(&mut loaded).unwrap_or_default();
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("集合名称"));
        let heading = cx.new(|cx| InputState::new(window, cx).placeholder("标题包含（可留空）"));
        let reason = cx.new(|cx| InputState::new(window, cx).placeholder("理由（可留空）"));
        let subscriptions = [&name, &heading]
            .map(|input| {
                cx.subscribe(input, |_, _, event, cx| {
                    if let InputEvent::Change = event {
                        cx.notify();
                    }
                })
            })
            .into();
        let mut this = Self {
            index: store.index(),
            page: if scope.is_ready() {
                Page::Notes
            } else {
                Page::Setup
            },
            workspace,
            store,
            scope,
            records,
            policy,
            judgments: Judgments::default(),
            explained: None,
            assistant,
            data_directory: data_directory.to_owned(),
            request: None,
            asking: None,
            request_error: None,
            candidates: BTreeMap::new(),
            round: Round::default(),
            prompt: learning::Prompt::default(),
            reason,
            proposal: None,
            review: Review::default(),
            review_updated: false,
            guidance: None,
            plan: plan::State::default(),
            drafting: Task::ready(()),
            broken,
            choices: Vec::new(),
            progress: None,
            cancelled: Arc::default(),
            scanning: Task::ready(()),
            saving: Task::ready(()),
            name,
            heading,
            collection: None,
            clearing: false,
            _subscriptions: subscriptions,
        };
        match this.page {
            Page::Setup => this.load_choices(cx),
            _ => this.scan(cx),
        }
        this
    }

    /// 文件的外部变化。只更新授权范围内受影响的笔记。
    pub fn apply_changes(&mut self, changes: &Changes, cx: &mut Context<Self>) {
        if self.broken.is_some() || !self.scope.is_ready() {
            return;
        }
        // 任何文件变化都可能影响链接。
        self.plan.expire();
        let root = self.workspace.root().to_owned();
        let relative = |path: &Path| path.strip_prefix(&root).ok().map(Path::to_owned);
        let mut followed = false;
        for (from, to) in &changes.renames {
            if let (Some(from), Some(to)) = (relative(from), relative(to))
                && self.scope.allows(&from)
                && self.scope.allows(&to)
            {
                followed |= self
                    .records
                    .follow_rename(&self.workspace, &self.index, &from, &to);
            }
        }
        if followed {
            self.save_records(cx);
        }
        // 文件夹变化或事件丢失时，重新枚举授权范围；没有改变的笔记不会重新读取。
        let affected = changes.rescan
            || changes
                .paths
                .iter()
                .filter_map(|path| relative(path))
                .any(|path| {
                    self.scope.allows(&path)
                        || self.scope.sources.iter().any(|source| {
                            path.starts_with(&source.path) || source.path.starts_with(&path)
                        })
                });
        if affected {
            self.scan(cx);
        }
    }

    fn scan(&mut self, cx: &mut Context<Self>) {
        self.cancelled.store(true, Ordering::Relaxed);
        self.cancelled = Arc::default();
        if self.broken.is_some() || !self.scope.is_ready() {
            return;
        }
        self.progress = Some(Progress::default());
        let (workspace, scope) = (self.workspace.clone(), self.scope.clone());
        let (previous, cancelled) = (self.index.clone(), self.cancelled.clone());
        let store = self.store.clone();
        let (rules, mut judgments) = (self.policy.rules.current().clone(), self.judgments.clone());
        let (sender, receiver) = async_channel::bounded(1);
        let scan = cx.background_spawn(async move {
            let index = Index::scan(&workspace, &scope, &previous, &cancelled, |progress| {
                // 界面来不及显示的中间进度可以丢弃。
                let _ = sender.try_send(progress);
            })?;
            // 索引只是缓存，保存失败时下次重新扫描。
            let _ = store.save_index(&index);
            judgments.refresh(&index, &rules, &scope);
            Some((index, judgments))
        });
        self.scanning = cx.spawn(async move |this, cx| {
            while let Ok(progress) = receiver.recv().await {
                let _ = this.update(cx, |this, cx| {
                    this.progress = Some(progress);
                    cx.notify();
                });
            }
            let scanned = scan.await;
            let _ = this.update(cx, |this, cx| {
                this.progress = None;
                if let Some((index, judgments)) = scanned {
                    this.index = index;
                    this.judgments = judgments;
                    this.candidates.retain(|path, candidate| {
                        candidate.is_current(&this.index, &this.scope, path)
                    });
                    this.refresh_question();
                    this.refresh_review();
                }
                cx.notify();
            });
        });
        cx.notify();
    }

    fn cancel_scan(&mut self, cx: &mut Context<Self>) {
        self.cancelled.store(true, Ordering::Relaxed);
        cx.notify();
    }

    fn save_records(&mut self, cx: &mut Context<Self>) {
        let (store, records) = (self.store.clone(), self.records.clone());
        self.save(move || store.save_records(&records), cx);
    }

    fn save_scope(&mut self, cx: &mut Context<Self>) {
        let (store, scope) = (self.store.clone(), self.scope.clone());
        self.save(move || store.save_scope(&scope), cx);
    }

    /// 依次写入，较早的内容不会覆盖较新的内容。
    fn save(
        &mut self,
        write: impl FnOnce() -> tenon_core::Result<()> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        if self.broken.is_some() {
            return;
        }
        self.plan.expire();
        let earlier = std::mem::replace(&mut self.saving, Task::ready(()));
        self.saving = cx.spawn(async move |this, cx| {
            earlier.await;
            if let Err(error) = cx.background_spawn(async move { write() }).await {
                let _ = this.update(cx, |_, cx| {
                    cx.emit(OrganizerEvent::Failed(error.to_string().into()));
                });
            }
        });
        cx.notify();
    }

    fn confirm(&mut self, path: &Path, outcome: Outcome, cx: &mut Context<Self>) {
        if self.records.confirm(&self.index, path, outcome) {
            self.answer_question(path);
            self.refresh_review();
            self.save_records(cx);
        }
    }

    fn clear(&mut self, cx: &mut Context<Self>) {
        if !std::mem::replace(&mut self.clearing, true) {
            return cx.notify();
        }
        self.clearing = false;
        self.cancelled.store(true, Ordering::Relaxed);
        self.scanning = Task::ready(());
        self.progress = None;
        self.scope = Scope::default();
        self.records = Records::default();
        self.index = Index::default();
        self.policy = Policy::default();
        self.judgments = Judgments::default();
        self.candidates.clear();
        self.round = Round::default();
        self.prompt = learning::Prompt::default();
        self.proposal = None;
        self.guidance = None;
        self.plan = plan::State::default();
        self.drafting = Task::ready(());
        self.request = None;
        self.asking = None;
        self.request_error = None;
        self.collection = None;
        self.page = Page::Setup;
        let store = self.store.clone();
        self.save(move || store.clear(), cx);
        self.load_choices(cx);
    }

    fn open(&self, path: &Path, range: Option<Range<usize>>, cx: &mut Context<Self>) {
        cx.emit(OrganizerEvent::Open(
            self.workspace.root().join(path),
            range,
        ));
    }

    /// 决定的文字说明。
    fn outcome_text(&self, outcome: &Outcome) -> String {
        match outcome {
            Outcome::Keep => "保留原处".into(),
            Outcome::Target(id) => match self.scope.target(id) {
                Some(target) => format!("拟归入 {}", target.name),
                None => "目标已不在范围内".into(),
            },
        }
    }

    fn render_header(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let ready = self.scope.is_ready();
        let tab = |name: &'static str, label: &'static str, page: Page| {
            action(name, label)
                .selected(self.page == page)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.page = page;
                    if page == Page::Setup {
                        this.load_choices(cx);
                    }
                    cx.notify();
                }))
        };
        h_flex()
            .w_full()
            .flex_none()
            .flex_wrap()
            .gap_1()
            .px_3()
            .py_1()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(div().font_weight(FontWeight::SEMIBOLD).child("整理"))
            .child(
                div()
                    .px_1()
                    .flex_1()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child("只在本机，不移动文件"),
            )
            .when(ready, |this| {
                this.child(tab("notes", "笔记", Page::Notes))
                    .child(tab("collections", "集合", Page::Collections))
                    .child(tab("rules", "规则", Page::Rules))
                    .child(tab("plan", "计划", Page::Plan))
                    .child(tab("scope", "范围", Page::Setup))
            })
    }

    fn render_progress(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let skipped = self.index.skipped.len();
        let text = match self.progress {
            Some(Progress {
                scanned,
                total: Some(total),
            }) => format!("已扫描 {scanned} / {total}"),
            Some(progress) => format!("已扫描 {}，总数未知", progress.scanned),
            None if skipped > 0 => {
                let first = &self.index.skipped[0];
                format!(
                    "{} 篇；跳过 {skipped} 项，例如 {}：{}",
                    self.index.notes.len(),
                    first.path.display(),
                    first.reason
                )
            }
            None => format!("{} 篇", self.index.notes.len()),
        };
        h_flex()
            .w_full()
            .gap_2()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child(div().min_w_0().child(text))
            .when(self.progress.is_some(), |this| {
                this.child(
                    action("cancel-scan", "取消")
                        .on_click(cx.listener(|this, _, _, cx| this.cancel_scan(cx))),
                )
            })
            .when(self.progress.is_none(), |this| {
                this.child(
                    action("rescan", "重新扫描")
                        .on_click(cx.listener(|this, _, _, cx| this.scan(cx))),
                )
            })
    }
}

impl Render for Organizer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = match (&self.broken, self.page) {
            (Some(error), _) => div().child(error.clone()).into_any_element(),
            (None, Page::Setup) => self.render_setup(cx).into_any_element(),
            (None, Page::Notes) => self.render_notes(cx).into_any_element(),
            (None, Page::Rules) => self.render_rules(cx).into_any_element(),
            (None, Page::Plan) => self.render_plan(cx).into_any_element(),
            (None, Page::Collections) => self.render_collections(cx).into_any_element(),
        };
        v_flex().size_full().child(self.render_header(cx)).child(
            div()
                .id("organizer")
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_y_scroll()
                .p_4()
                .child(div().w_full().max_w(px(820.)).mx_auto().child(body)),
        )
    }
}

fn action(name: &'static str, label: impl Into<SharedString>) -> Button {
    Button::new(name)
        .ghost()
        .small()
        .debug_selector(move || format!("organizer/{name}"))
        .label(label)
}

fn section(title: impl Into<SharedString>) -> Div {
    div()
        .w_full()
        .pt_3()
        .font_weight(FontWeight::SEMIBOLD)
        .child(title.into())
}
