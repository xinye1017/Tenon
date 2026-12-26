mod collections;
mod learning;
mod metrics;
mod model;
mod moves;
mod notes;
mod plan;
mod refresh;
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

use crate::{
    assistant::Assistant,
    surface::{Tone, badge},
};
use gpui_kit::{
    component::{
        ActiveTheme as _, Icon, IconName, Selectable as _, Sizable as _,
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
        InboxRules, InboxSuggestion, Index, Judgments, Outcome, Policy, Progress, Proposal,
        Records, Review, Round, Scope, Store, SuspectedRename, classify::Candidate,
    },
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

/// 整理页。只读取用户选择的范围；决定写入应用数据目录；只移动用户逐篇确认的笔记。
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
    moves: moves::State,
    metrics: metrics::State,
    drafting: Task<()>,
    page: Page,
    /// 整理数据损坏时只显示原因，不写入。
    broken: Option<SharedString>,
    /// 可以选择的文件夹与笔记，相对工作区根目录。
    choices: setup::Choices,
    filter: Entity<InputState>,
    /// 将要新建的目标文件夹。
    folder: Entity<InputState>,
    /// 展开发送给模型的原始内容。
    raw_shown: bool,
    /// 回答归类提问时，同时保存为学习示例。
    learning: bool,
    progress: Option<Progress>,
    /// 等待核对的路径，以及它是否可能被新建、删除或重命名。
    touched: BTreeMap<PathBuf, bool>,
    updating: Option<Task<()>>,
    /// 旧路径已经消失、等待用户确认的重命名。
    suspected: Vec<SuspectedRename>,
    checking_renames: Task<()>,
    cancelled: Arc<AtomicBool>,
    scanning: Task<()>,
    saving: Task<()>,
    saving_index: Task<()>,
    name: Entity<InputState>,
    heading: Entity<InputState>,
    collection: Option<usize>,
    members: collections::Members,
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
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("筛选"));
        let folder =
            cx.new(|cx| InputState::new(window, cx).placeholder("新建文件夹，例如 算法/动态规划"));
        let subscriptions = [&name, &heading, &filter]
            .map(|input| {
                cx.subscribe(input, |_, _, event, cx| {
                    if let InputEvent::Change = event {
                        cx.notify();
                    }
                })
            })
            .into();
        let mut subscriptions: Vec<Subscription> = subscriptions;
        subscriptions.push(cx.subscribe_in(
            &folder,
            window,
            |this, _, event: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { .. } = event {
                    this.add_folder(window, cx);
                }
            },
        ));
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
            moves: moves::State::default(),
            metrics: metrics::State::default(),
            drafting: Task::ready(()),
            broken,
            choices: setup::Choices::default(),
            filter,
            folder,
            raw_shown: false,
            learning: true,
            progress: None,
            touched: BTreeMap::new(),
            updating: None,
            suspected: Vec::new(),
            checking_renames: Task::ready(()),
            cancelled: Arc::default(),
            scanning: Task::ready(()),
            saving: Task::ready(()),
            saving_index: Task::ready(()),
            name,
            heading,
            collection: None,
            members: collections::Members::default(),
            clearing: false,
            _subscriptions: subscriptions,
        };
        this.load_moves(false, cx);
        match this.page {
            Page::Setup => this.load_choices(cx),
            _ => this.scan(cx),
        }
        this
    }

    /// 主页使用尚未落盘的最新范围与规则。损坏的工作区不提供建议。
    pub fn inbox_rules(&self) -> Option<InboxRules> {
        self.broken
            .is_none()
            .then(|| InboxRules::new(&self.scope, &self.policy))
    }

    pub fn accepts_inbox(&self, item: &InboxSuggestion) -> bool {
        self.broken.is_none() && item.current(&self.scope, &self.policy, &self.records)
    }

    pub fn confirm_inbox(&mut self, item: &InboxSuggestion, cx: &mut Context<Self>) -> bool {
        if !self.accepts_inbox(item) {
            return false;
        }
        // 收藏完成可能早于文件监听事件。
        self.index
            .notes
            .insert(item.path.clone(), item.note.clone());
        self.judgments.update(&self.index, &self.scope, &item.path);
        self.confirm(&item.path, Outcome::Target(item.target.id.clone()), cx);
        true
    }

    fn save_records(&mut self, cx: &mut Context<Self>) {
        self.metrics = metrics::State::default();
        self.find_renames(cx);
        let (store, records) = (self.store.clone(), self.records.clone());
        self.save(move || store.save_records(&records), cx);
    }

    fn save_scope(&mut self, cx: &mut Context<Self>) {
        let (store, scope) = (self.store.clone(), self.scope.clone());
        self.save(move || store.save_scope(&scope), cx);
    }

    fn save(
        &mut self,
        write: impl FnOnce() -> tenon_core::Result<()> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        if self.broken.is_some() {
            return;
        }
        self.plan.expire();
        self.write(write, cx);
        cx.notify();
    }

    /// 依次写入，较早的内容不会覆盖较新的内容。
    fn write(
        &mut self,
        write: impl FnOnce() -> tenon_core::Result<()> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let earlier = std::mem::replace(&mut self.saving, Task::ready(()));
        self.saving = cx.spawn(async move |this, cx| {
            earlier.await;
            if let Err(error) = cx.background_spawn(async move { write() }).await {
                let _ = this.update(cx, |_, cx| {
                    cx.emit(OrganizerEvent::Failed(error.to_string().into()));
                });
            }
        });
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
        if self.store.has_pending_move() {
            cx.emit(OrganizerEvent::Failed(
                "有一次移动等待核对，请先在“计划”中处理".into(),
            ));
            return cx.notify();
        }
        self.stop_scanning();
        self.suspected.clear();
        self.checking_renames = Task::ready(());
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
        self.moves = moves::State::default();
        self.metrics = metrics::State::default();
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
        let theme = cx.theme();
        let header_bg = theme.title_bar.opacity(0.45);
        let seg_bg = theme.title_bar;
        let active_bg = theme.background;
        let border = theme.border;
        let fg = theme.foreground;
        let tab = |name: &'static str, label: &'static str, page: Page| {
            let active = self.page == page;
            action(name, label)
                .xsmall()
                .selected(active)
                .when(active, |this| {
                    this.bg(active_bg)
                        .text_color(fg)
                        .font_weight(FontWeight::MEDIUM)
                })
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
            .items_center()
            .justify_between()
            .gap_3()
            .px_4()
            .py_1p5()
            .bg(header_bg)
            .border_b_1()
            .border_color(border)
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .min_w_0()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(fg)
                            .child("整理"),
                    )
                    .child(badge("只保存在本机 · 不自动移动", Tone::Neutral, cx)),
            )
            .when(ready, |this| {
                this.child(
                    h_flex()
                        .flex_none()
                        .items_center()
                        .p(px(3.))
                        .gap_0p5()
                        .rounded(px(8.))
                        .bg(seg_bg)
                        .border_1()
                        .border_color(border)
                        .child(tab("notes", "笔记", Page::Notes))
                        .child(tab("collections", "集合", Page::Collections))
                        .child(tab("rules", "规则", Page::Rules))
                        .child(tab("plan", "计划", Page::Plan))
                        .child(tab("scope", "范围", Page::Setup)),
                )
            })
    }

    fn render_progress(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let scanning = self.progress.is_some();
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
        let theme = cx.theme();
        let strip_bg = theme.title_bar.opacity(0.5);
        let border = theme.border;
        let muted = theme.muted_foreground;
        h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_2()
            .px_3()
            .py_1()
            .rounded(px(8.))
            .bg(strip_bg)
            .border_1()
            .border_color(border)
            .text_sm()
            .text_color(muted)
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap_2()
                    .child(
                        Icon::new(if scanning {
                            IconName::LoaderCircle
                        } else {
                            IconName::Info
                        })
                        .xsmall()
                        .flex_none()
                        .text_color(muted),
                    )
                    .child(div().min_w_0().truncate().child(text)),
            )
            .when(scanning, |this| {
                this.child(
                    action("cancel-scan", "取消")
                        .outline()
                        .xsmall()
                        .on_click(cx.listener(|this, _, _, cx| this.cancel_scan(cx))),
                )
            })
            .when(!scanning, |this| {
                this.child(
                    action("rescan", "重新扫描")
                        .outline()
                        .xsmall()
                        .on_click(cx.listener(|this, _, _, cx| this.scan(cx))),
                )
            })
    }
}

impl Render for Organizer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = match (&self.broken, self.page) {
            (Some(error), _) => div()
                .p_4()
                .rounded(px(8.))
                .border_1()
                .border_color(cx.theme().danger.opacity(0.4))
                .bg(cx.theme().danger.opacity(0.08))
                .text_color(cx.theme().danger)
                .child(error.clone())
                .into_any_element(),
            (None, Page::Setup) => {
                return v_flex()
                    .size_full()
                    .child(self.render_header(cx))
                    .child(scrolled(self.render_setup(cx)))
                    .child(self.render_setup_footer(cx));
            }
            (None, Page::Notes) => self.render_notes(cx).into_any_element(),
            (None, Page::Rules) => self.render_rules(cx).into_any_element(),
            (None, Page::Plan) => self.render_plan(cx).into_any_element(),
            (None, Page::Collections) => {
                let list = self.render_collections(cx);
                return v_flex()
                    .size_full()
                    .child(self.render_header(cx))
                    .child(div().flex_1().min_h_0().w_full().child(list));
            }
        };
        v_flex()
            .size_full()
            .child(self.render_header(cx))
            .child(scrolled(body))
    }
}

fn scrolled(body: impl IntoElement) -> impl IntoElement {
    div()
        .id("organizer")
        .flex_1()
        .min_h_0()
        .w_full()
        .overflow_y_scroll()
        .px_4()
        .py_2p5()
        .child(page(body))
}

fn page(content: impl IntoElement) -> Div {
    div().w_full().max_w(px(820.)).mx_auto().child(content)
}

fn action(name: &'static str, label: impl Into<SharedString>) -> Button {
    Button::new(name)
        .ghost()
        .small()
        .debug_selector(move || format!("organizer/{name}"))
        .label(label)
}
