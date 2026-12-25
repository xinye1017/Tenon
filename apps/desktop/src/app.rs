#[cfg(feature = "bench")]
mod bench;

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use crate::themes::{self, Themes, ThemesEvent};
use gpui_kit::{
    component::{
        ActiveTheme as _, Disableable as _, Icon, IconName, Selectable as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        resizable::{ResizableState, h_resizable, resizable_panel},
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use tenon_ai::AgentProvider;
use tenon_core::{
    links::{LinkTarget, resolve_link},
    markdown,
    settings::Settings,
    theme::ThemeStore,
    watcher::{Changes, WorkspaceWatcher},
    workspace::{EntryKind, Workspace, is_markdown},
};
use tenon_ui::{
    assistant::{Assistant, AssistantEvent, Attachment},
    file_tree::{FileTreeEvent, FileTreeView},
    reader::{self, BlockRenderers, Reader, ReaderEvent},
};

actions!(
    tenon,
    [OpenFolder, ToggleTree, ToggleAssistant, GoBack, GoForward]
);

const TREE_RANGE: std::ops::Range<Pixels> = px(180.)..px(520.);
const ASSISTANT_RANGE: std::ops::Range<Pixels> = px(260.)..px(640.);

pub fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("ctrl-o", OpenFolder, None),
        KeyBinding::new("ctrl-b", ToggleTree, None),
        KeyBinding::new("ctrl-j", ToggleAssistant, None),
        KeyBinding::new("alt-left", GoBack, None),
        KeyBinding::new("alt-right", GoForward, None),
    ]);
}

pub struct Tenon {
    data_directory: PathBuf,
    settings: Settings,
    themes: Entity<Themes>,
    assistant: Entity<Assistant>,
    session: Option<Session>,
    notice: Option<SharedString>,
    choices: Option<Choices>,
    focus: FocusHandle,
}

/// 双链有多个匹配时等待用户选择。
struct Choices {
    paths: Vec<PathBuf>,
    fragment: Option<String>,
}

/// 与一个打开的工作区同生命周期；替换时连同监听与文档一起释放。
struct Session {
    workspace: Workspace,
    tree: Entity<FileTreeView>,
    document: Option<Document>,
    history: History,
    _watcher: Option<WorkspaceWatcher>,
    _tasks: Vec<Task<()>>,
    _subscription: Subscription,
}

struct Document {
    path: PathBuf,
    content: Content,
    /// 读取完成后要滚动到的标题。
    fragment: Option<String>,
    _link: Task<()>,
    _load: Task<()>,
}

enum Content {
    Loading,
    Markdown(Entity<Reader>),
    /// 外部删除后保留已显示的内容，并提示用户。
    Missing(Option<Entity<Reader>>),
    Unsupported,
    Failed(SharedString),
}

#[derive(Default)]
struct History {
    paths: Vec<PathBuf>,
    index: usize,
}

impl History {
    fn visit(&mut self, path: PathBuf) {
        if self.paths.get(self.index) == Some(&path) {
            return;
        }
        self.paths.truncate(self.index + 1);
        self.paths.push(path);
        self.index = self.paths.len() - 1;
    }

    fn step(&mut self, offset: isize) -> Option<PathBuf> {
        let index = self.index.checked_add_signed(offset)?;
        let path = self.paths.get(index)?.clone();
        self.index = index;
        Some(path)
    }

    fn can_step(&self, offset: isize) -> bool {
        self.index
            .checked_add_signed(offset)
            .is_some_and(|index| index < self.paths.len())
    }

    fn rename(&mut self, from: &Path, to: &Path) {
        for path in &mut self.paths {
            if let Some(renamed) = rename_path(path, from, to) {
                *path = renamed;
            }
        }
    }
}

fn rename_path(path: &Path, from: &Path, to: &Path) -> Option<PathBuf> {
    let rest = path.strip_prefix(from).ok()?;
    Some(if rest.as_os_str().is_empty() {
        to.to_owned()
    } else {
        to.join(rest)
    })
}

impl Tenon {
    pub fn new(
        data_directory: PathBuf,
        workspace: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (settings, mut notice) = match Settings::load(&data_directory) {
            Ok(settings) => (settings, None),
            Err(error) => (Settings::default(), Some(error.to_string().into())),
        };
        let store = ThemeStore::new(&data_directory);
        let theme = settings.theme.clone();
        let themes = cx.new(|cx| {
            let (themes, error) = Themes::new(store, theme, cx);
            notice = notice.take().or(error);
            themes
        });
        cx.subscribe(&themes, |this, _, event, cx| match event {
            ThemesEvent::Selected(id) => {
                this.notice = None;
                this.settings.theme = id.clone();
                this.save_settings(cx);
                cx.notify();
            }
            ThemesEvent::Reloaded => {
                this.notice = None;
                cx.notify();
            }
            ThemesEvent::Failed(message) => this.show_notice(message.to_string(), cx),
        })
        .detach();
        let assistant = cx.new(|cx| {
            Assistant::new(
                providers(&settings),
                &settings.provider,
                data_directory.clone(),
                window,
                cx,
            )
        });
        cx.subscribe(&assistant, |this, _, event, cx| match event {
            AssistantEvent::ProviderSelected(id) => {
                this.settings.provider = (*id).to_owned();
                this.save_settings(cx);
            }
        })
        .detach();
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let mut this = Self {
            data_directory,
            settings,
            themes,
            assistant,
            session: None,
            notice,
            choices: None,
            focus,
        };
        if let Some(path) = workspace {
            this.open_workspace(&path, window, cx);
        }
        #[cfg(feature = "bench")]
        bench::start(window, cx);
        this
    }

    fn open_workspace(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let workspace = match Workspace::open(path, self.settings.excluded_names.clone()) {
            Ok(workspace) => workspace,
            Err(error) => return self.show_notice(error.to_string(), cx),
        };
        self.notice = None;
        self.assistant.update(cx, |assistant, cx| {
            assistant.set_workspace(workspace.root().to_owned(), cx);
        });
        let tree = cx.new(|cx| FileTreeView::new(workspace.clone(), cx));
        let subscription = cx.subscribe(&tree, |this, _, event, cx| match event {
            FileTreeEvent::Open(entry) if entry.kind == EntryKind::Link => {
                this.show_notice("Tenon 不跟随符号链接或目录联接".into(), cx);
            }
            FileTreeEvent::Open(entry) => this.navigate(entry.path.clone(), None, cx),
            FileTreeEvent::Failed(message) => this.show_notice(message.to_string(), cx),
        });
        let mut tasks = Vec::new();
        let watcher = match WorkspaceWatcher::start(workspace.root()) {
            Ok((watcher, changes)) => {
                tasks.push(cx.spawn(async move |this, cx| {
                    while let Ok(changes) = changes.recv().await {
                        if this
                            .update(cx, |this, cx| this.apply_changes(&changes, cx))
                            .is_err()
                        {
                            return;
                        }
                    }
                }));
                Some(watcher)
            }
            Err(error) => {
                self.notice = Some(format!("{error}；外部修改不会自动刷新").into());
                None
            }
        };
        window.set_window_title(&format!("{} — Tenon", workspace.name()));
        self.settings.add_recent(workspace.root());
        self.session = Some(Session {
            workspace,
            tree,
            document: None,
            history: History::default(),
            _watcher: watcher,
            _tasks: tasks,
            _subscription: subscription,
        });
        self.save_settings(cx);
        cx.notify();
    }

    fn navigate(&mut self, path: PathBuf, fragment: Option<String>, cx: &mut Context<Self>) {
        if let Some(session) = &mut self.session {
            session.history.visit(path.clone());
            self.show_document(path, fragment, cx);
        }
    }

    fn step_history(&mut self, offset: isize, cx: &mut Context<Self>) {
        if let Some(path) = self
            .session
            .as_mut()
            .and_then(|session| session.history.step(offset))
        {
            self.show_document(path, None, cx);
        }
    }

    fn show_document(&mut self, path: PathBuf, fragment: Option<String>, cx: &mut Context<Self>) {
        self.notice = None;
        self.choices = None;
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned().into());
        self.assistant
            .update(cx, |assistant, cx| assistant.set_document(name, cx));
        let Some(session) = &mut self.session else {
            return;
        };
        session
            .tree
            .update(cx, |tree, cx| tree.select(Some(&path), cx));
        let (content, load) = if is_markdown(&path) {
            (
                Content::Loading,
                load_document(session.workspace.clone(), path.clone(), cx),
            )
        } else {
            (Content::Unsupported, Task::ready(()))
        };
        session.document = Some(Document {
            path,
            content,
            fragment,
            _link: Task::ready(()),
            _load: load,
        });
        cx.notify();
    }

    fn finish_loading(
        &mut self,
        path: &Path,
        result: tenon_core::Result<markdown::Document>,
        cx: &mut Context<Self>,
    ) {
        let Some(document) = self
            .session
            .as_mut()
            .and_then(|session| session.document.as_mut())
            .filter(|document| document.path == path)
        else {
            return;
        };
        let shown = match &document.content {
            Content::Markdown(reader) | Content::Missing(Some(reader)) => Some(reader.clone()),
            _ => None,
        };
        document.content = match result {
            Ok(loaded) => {
                let reader = match shown {
                    Some(reader) => {
                        reader.update(cx, |reader, cx| reader.set_document(loaded, cx));
                        reader
                    }
                    None => {
                        let reader =
                            cx.new(|cx| Reader::new(loaded, &BlockRenderers::default(), cx));
                        cx.subscribe(&reader, |this, _, event, cx| match event {
                            ReaderEvent::OpenLink(url) => this.open_link(url.clone(), cx),
                            ReaderEvent::AskAi { selection } => this.ask_ai(selection.clone(), cx),
                        })
                        .detach();
                        reader
                    }
                };
                if let Some(fragment) = document.fragment.take()
                    && !reader.update(cx, |reader, cx| reader.go_to_heading(&fragment, cx))
                {
                    self.notice = Some(format!("找不到标题“{fragment}”").into());
                }
                Content::Markdown(reader)
            }
            Err(_) if !path.exists() => Content::Missing(shown),
            Err(error) => Content::Failed(error.to_string().into()),
        };
        cx.notify();
    }

    fn open_link(&mut self, url: SharedString, cx: &mut Context<Self>) {
        let Some(session) = &mut self.session else {
            return;
        };
        let Some(document) = &mut session.document else {
            return;
        };
        let (workspace, path) = (session.workspace.clone(), document.path.clone());
        document._link = cx.spawn(async move |this, cx| {
            let target = cx
                .background_spawn(async move { resolve_link(&workspace, &path, &url) })
                .await;
            let _ = this.update(cx, |this, cx| this.follow(target, cx));
        });
    }

    fn follow(&mut self, target: LinkTarget, cx: &mut Context<Self>) {
        match target {
            LinkTarget::External(url) => cx.open_url(&url),
            LinkTarget::Document { path, fragment } => {
                if fragment.is_some() && self.is_showing(&path) {
                    self.follow(LinkTarget::Heading(fragment.unwrap_or_default()), cx);
                } else {
                    self.navigate(path, fragment, cx);
                }
            }
            LinkTarget::Heading(fragment) => {
                let found = self.reader().is_some_and(|reader| {
                    reader.update(cx, |reader, cx| reader.go_to_heading(&fragment, cx))
                });
                if !found {
                    self.show_notice(format!("找不到标题“{fragment}”"), cx);
                }
            }
            LinkTarget::File(path) => self.navigate(path, None, cx),
            LinkTarget::Ambiguous { paths, fragment } => {
                self.choices = Some(Choices { paths, fragment });
                cx.notify();
            }
            LinkTarget::Missing(name) => self.show_notice(format!("找不到“{name}”"), cx),
            LinkTarget::Blocked(url) => {
                self.show_notice(format!("已阻止不安全或位于工作区之外的链接：{url}"), cx);
            }
        }
    }

    fn is_showing(&self, path: &Path) -> bool {
        self.session
            .as_ref()
            .and_then(|session| session.document.as_ref())
            .is_some_and(|document| document.path == path)
    }

    fn reader(&self) -> Option<Entity<Reader>> {
        match &self.session.as_ref()?.document.as_ref()?.content {
            Content::Markdown(reader) | Content::Missing(Some(reader)) => Some(reader.clone()),
            _ => None,
        }
    }

    fn apply_changes(&mut self, changes: &Changes, cx: &mut Context<Self>) {
        let Some(session) = &mut self.session else {
            return;
        };
        session
            .tree
            .update(cx, |tree, cx| tree.apply_changes(changes, cx));
        for (from, to) in &changes.renames {
            session.history.rename(from, to);
        }
        let Some(document) = &mut session.document else {
            return;
        };
        for (from, to) in &changes.renames {
            // 原子保存会把临时文件重命名为当前文件，此时路径不变。
            if let Some(renamed) = rename_path(&document.path, from, to) {
                document.path = renamed;
            }
        }
        let affected = changes.rescan
            || changes
                .paths
                .iter()
                .any(|path| document.path.starts_with(path));
        if affected && is_markdown(&document.path) {
            document._load = load_document(session.workspace.clone(), document.path.clone(), cx);
        }
        cx.notify();
    }

    fn show_notice(&mut self, message: String, cx: &mut Context<Self>) {
        self.notice = Some(message.into());
        cx.notify();
    }

    fn save_settings(&mut self, cx: &mut Context<Self>) {
        if let Err(error) = self.settings.save(&self.data_directory) {
            self.show_notice(error.to_string(), cx);
        }
    }

    fn save_panel_sizes(&mut self, state: &Entity<ResizableState>, cx: &mut Context<Self>) {
        let sizes = state.read(cx).sizes().clone();
        if self.settings.tree_visible
            && let Some(width) = sizes.first()
        {
            self.settings.tree_width = f32::from(*width);
        }
        if self.settings.assistant_visible
            && let Some(width) = sizes.last()
        {
            self.settings.assistant_width = f32::from(*width);
        }
        self.save_settings(cx);
    }

    fn prompt_for_folder(&mut self, _: &OpenFolder, window: &mut Window, cx: &mut Context<Self>) {
        let selection = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(result) = selection.await else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok(Some(paths)) => {
                    if let Some(path) = paths.first() {
                        this.open_workspace(path, window, cx);
                    }
                }
                Ok(None) => {}
                Err(error) => this.show_notice(format!("无法打开文件夹选择框：{error}"), cx),
            });
        })
        .detach();
    }

    fn toggle_tree(&mut self, _: &ToggleTree, window: &mut Window, cx: &mut Context<Self>) {
        self.settings.tree_visible = !self.settings.tree_visible;
        // 焦点随文件树一起隐藏后，快捷键会失效。
        if !self.settings.tree_visible
            && self
                .session
                .as_ref()
                .is_some_and(|session| session.tree.focus_handle(cx).contains_focused(window, cx))
        {
            window.focus(&self.focus, cx);
        }
        self.save_settings(cx);
        cx.notify();
    }

    fn toggle_assistant(
        &mut self,
        _: &ToggleAssistant,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.settings.assistant_visible = !self.settings.assistant_visible;
        if self.settings.assistant_visible {
            self.assistant
                .update(cx, |assistant, cx| assistant.focus_input(window, cx));
        } else if self.assistant.focus_handle(cx).contains_focused(window, cx) {
            window.focus(&self.focus, cx);
        }
        self.save_settings(cx);
        cx.notify();
    }

    fn ask_ai(&mut self, selection: Option<String>, cx: &mut Context<Self>) {
        let (Some(reader), Some(session)) = (self.reader(), &self.session) else {
            return;
        };
        let Some(document) = &session.document else {
            return;
        };
        let path = document
            .path
            .strip_prefix(session.workspace.root())
            .unwrap_or(&document.path)
            .display()
            .to_string();
        let attachment = Attachment::new(path, selection, reader.read(cx).document().clone());
        self.assistant
            .update(cx, |assistant, cx| assistant.attach(attachment, cx));
        self.settings.assistant_visible = true;
        self.save_settings(cx);
        cx.notify();
    }

    fn render_toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let can_step = |offset| {
            self.session
                .as_ref()
                .is_some_and(|session| session.history.can_step(offset))
        };
        h_flex()
            .w_full()
            .h(px(44.))
            .flex_none()
            .px_2()
            .gap_1()
            .bg(theme.title_bar)
            .border_b_1()
            .border_color(theme.border)
            .child(
                Button::new("toggle-tree")
                    .ghost()
                    .icon(IconName::PanelLeft)
                    .tooltip("文件树（Ctrl+B）")
                    .selected(self.settings.tree_visible)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.toggle_tree(&ToggleTree, window, cx);
                    })),
            )
            .child(
                Button::new("back")
                    .ghost()
                    .icon(IconName::ArrowLeft)
                    .tooltip("后退（Alt+←）")
                    .disabled(!can_step(-1))
                    .on_click(cx.listener(|this, _, _, cx| this.step_history(-1, cx))),
            )
            .child(
                Button::new("forward")
                    .ghost()
                    .icon(IconName::ArrowRight)
                    .tooltip("前进（Alt+→）")
                    .disabled(!can_step(1))
                    .on_click(cx.listener(|this, _, _, cx| this.step_history(1, cx))),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .px_2()
                    .truncate()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(self.breadcrumb()),
            )
            .children(
                self.reader()
                    .map(|reader| reader::outline_button(&reader, cx)),
            )
            .child(themes::menu_button(&self.themes))
            .child(
                Button::new("open-folder")
                    .ghost()
                    .icon(IconName::FolderOpen)
                    .label("打开文件夹")
                    .tooltip("Ctrl+O")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.prompt_for_folder(&OpenFolder, window, cx);
                    })),
            )
            .child(
                Button::new("toggle-assistant")
                    .ghost()
                    .icon(IconName::PanelRight)
                    .tooltip("AI 侧栏（Ctrl+J）")
                    .selected(self.settings.assistant_visible)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.toggle_assistant(&ToggleAssistant, window, cx);
                    })),
            )
    }

    fn breadcrumb(&self) -> SharedString {
        let Some(session) = &self.session else {
            return "未打开工作区".into();
        };
        let mut parts = vec![session.workspace.name()];
        if let Some(relative) = session
            .document
            .as_ref()
            .and_then(|document| document.path.strip_prefix(session.workspace.root()).ok())
        {
            parts.extend(
                relative
                    .iter()
                    .map(|part| part.to_string_lossy().into_owned()),
            );
        }
        parts.join("  ›  ").into()
    }

    fn render_welcome(&self, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .gap_4()
            .child(
                div()
                    .text_2xl()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Tenon 榫"),
            )
            .child(
                div()
                    .text_color(cx.theme().muted_foreground)
                    .child("打开一个本地文件夹开始阅读。Tenon 不会修改其中的文件。"),
            )
            .child(
                Button::new("welcome-open")
                    .primary()
                    .label("打开文件夹")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.prompt_for_folder(&OpenFolder, window, cx);
                    })),
            )
            .when(!self.settings.recent_workspaces.is_empty(), |this| {
                this.child(
                    v_flex()
                        .mt_4()
                        .gap_1()
                        .max_w(px(560.))
                        .child(
                            div()
                                .text_sm()
                                .text_color(cx.theme().muted_foreground)
                                .child("最近打开"),
                        )
                        .children(self.settings.recent_workspaces.iter().enumerate().map(
                            |(index, path)| {
                                let target = path.clone();
                                Button::new(("recent", index))
                                    .ghost()
                                    .label(path.display().to_string())
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.open_workspace(&target, window, cx);
                                    }))
                            },
                        )),
                )
            })
    }

    fn render_document(&self, session: &Session, cx: &mut Context<Self>) -> AnyElement {
        let Some(document) = &session.document else {
            return message("从左侧选择一个 Markdown 文件", cx).into_any_element();
        };
        match &document.content {
            Content::Loading => message("正在读取…", cx).into_any_element(),
            Content::Failed(error) => message(error.clone(), cx).into_any_element(),
            Content::Unsupported => {
                let path = document.path.clone();
                v_flex()
                    .size_full()
                    .items_center()
                    .justify_center()
                    .gap_3()
                    .child("暂不支持预览此类文件")
                    .child(
                        Button::new("reveal")
                            .label("在资源管理器中显示")
                            .on_click(move |_, _, cx| cx.reveal_path(&path)),
                    )
                    .into_any_element()
            }
            Content::Missing(None) => {
                message("文件已被删除或移动，请重新选择", cx).into_any_element()
            }
            Content::Missing(Some(reader)) => v_flex()
                .size_full()
                .child(banner(
                    "文件已被删除或移动，下面是最后读取的内容".into(),
                    cx,
                ))
                .child(div().flex_1().min_h_0().child(reader.clone()))
                .into_any_element(),
            Content::Markdown(reader) => reader.clone().into_any_element(),
        }
    }

    fn render_choices(&self, choices: &Choices, cx: &mut Context<Self>) -> impl IntoElement {
        let root = self
            .session
            .as_ref()
            .map(|session| session.workspace.root().to_owned())
            .unwrap_or_default();
        v_flex()
            .w_full()
            .flex_none()
            .px_4()
            .py_2()
            .gap_1()
            .text_sm()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                h_flex()
                    .justify_between()
                    .child("有多个同名文件，请选择要打开的一个")
                    .child(
                        Button::new("close-choices")
                            .ghost()
                            .xsmall()
                            .icon(IconName::Close)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.choices = None;
                                cx.notify();
                            })),
                    ),
            )
            .child(
                v_flex()
                    .id("choices")
                    .max_h(px(160.))
                    .overflow_y_scroll()
                    .items_start()
                    .children(choices.paths.iter().enumerate().map(|(index, path)| {
                        let label = path.strip_prefix(&root).unwrap_or(path);
                        let (path, fragment) = (path.clone(), choices.fragment.clone());
                        Button::new(("choice", index))
                            .ghost()
                            .small()
                            .label(label.display().to_string())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.navigate(path.clone(), fragment.clone(), cx);
                            }))
                    })),
            )
    }

    fn with_reader(
        &mut self,
        cx: &mut Context<Self>,
        update: impl FnOnce(&mut Reader, &mut Context<Reader>),
    ) {
        if let Some(reader) = self.reader() {
            reader.update(cx, update);
        }
    }
}

fn providers(settings: &Settings) -> Vec<Arc<dyn AgentProvider>> {
    #[cfg(feature = "bench")]
    if let Some(provider) = bench::provider() {
        return vec![provider];
    }
    tenon_ai::providers::all(&settings.executables)
}

fn load_document(workspace: Workspace, path: PathBuf, cx: &mut Context<Tenon>) -> Task<()> {
    cx.spawn(async move |this, cx| {
        let target = path.clone();
        let result = cx
            .background_spawn(async move { markdown::Document::load(&workspace, &target) })
            .await;
        let _ = this.update(cx, |this, cx| this.finish_loading(&path, result, cx));
    })
}

fn message(text: impl Into<SharedString>, cx: &App) -> impl IntoElement {
    div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .p_6()
        .text_color(cx.theme().muted_foreground)
        .child(text.into())
}

fn banner(text: SharedString, cx: &App) -> impl IntoElement {
    let theme = cx.theme();
    h_flex()
        .w_full()
        .flex_none()
        .px_4()
        .py_2()
        .gap_2()
        .text_sm()
        .bg(theme.warning.opacity(0.15))
        .border_b_1()
        .border_color(theme.border)
        .child(Icon::new(IconName::TriangleAlert).small().flex_none())
        .child(div().min_w_0().child(text))
}

impl Render for Tenon {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // 切换文档会销毁持有焦点的阅读器；没有焦点时快捷键全部失效。
        if window.focused(cx).is_none() {
            window.focus(&self.focus, cx);
        }
        let body = match &self.session {
            None => self.render_welcome(cx).into_any_element(),
            Some(session) => {
                let view = cx.weak_entity();
                h_resizable("shell")
                    .on_resize(move |state, _, cx| {
                        let _ = view.update(cx, |this, cx| this.save_panel_sizes(state, cx));
                    })
                    .child(
                        resizable_panel()
                            .size(px(self.settings.tree_width))
                            .size_range(TREE_RANGE)
                            .fixed()
                            .visible(self.settings.tree_visible)
                            .child(
                                div()
                                    .size_full()
                                    .py_2()
                                    .bg(cx.theme().title_bar)
                                    .child(session.tree.clone()),
                            ),
                    )
                    .child(resizable_panel().child(self.render_document(session, cx)))
                    .child(
                        resizable_panel()
                            .size(px(self.settings.assistant_width))
                            .size_range(ASSISTANT_RANGE)
                            .fixed()
                            .visible(self.settings.assistant_visible)
                            .child(self.assistant.clone()),
                    )
                    .into_any_element()
            }
        };
        let root = v_flex()
            .size_full()
            .track_focus(&self.focus)
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .on_action(cx.listener(Self::prompt_for_folder))
            .on_action(cx.listener(Self::toggle_tree))
            .on_action(cx.listener(Self::toggle_assistant))
            .on_action(cx.listener(|this, _: &GoBack, _, cx| this.step_history(-1, cx)))
            .on_action(cx.listener(|this, _: &GoForward, _, cx| this.step_history(1, cx)))
            .on_action(cx.listener(|this, _: &reader::Find, window, cx| {
                this.with_reader(cx, |reader, cx| reader.open_find(window, cx));
            }))
            .on_action(cx.listener(|this, _: &reader::FindNext, _, cx| {
                this.with_reader(cx, |reader, cx| reader.step_match(1, cx));
            }))
            .on_action(cx.listener(|this, _: &reader::FindPrevious, _, cx| {
                this.with_reader(cx, |reader, cx| reader.step_match(-1, cx));
            }))
            .on_action(cx.listener(|this, _: &reader::ToggleOutline, _, cx| {
                this.with_reader(cx, Reader::toggle_outline);
            }))
            .on_action(cx.listener(|this, _: &reader::CopyMarkdown, _, cx| {
                this.with_reader(cx, Reader::copy_markdown);
            }))
            .on_action(cx.listener(|this, _: &reader::AskAi, _, cx| {
                this.with_reader(cx, Reader::ask_ai);
            }))
            .child(self.render_toolbar(cx))
            .when_some(self.notice.clone(), |this, notice| {
                this.child(banner(notice, cx))
            })
            .when_some(self.choices.as_ref(), |this, choices| {
                this.child(self.render_choices(choices, cx))
            })
            .child(div().flex_1().min_h_0().w_full().child(body));
        #[cfg(feature = "bench")]
        let root = root.child(bench::paint_probe());
        root
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::{History, rename_path};

    #[test]
    fn history_discards_the_forward_branch() {
        let mut history = History::default();
        for name in ["a", "b", "c"] {
            history.visit(name.into());
        }
        assert_eq!(history.step(-1), Some("b".into()));
        history.visit("d".into());
        assert!(!history.can_step(1));
        assert_eq!(history.step(-1), Some("b".into()));
        assert_eq!(history.step(-1), Some("a".into()));
        assert_eq!(history.step(-1), None);
        assert_eq!(history.step(1), Some("b".into()));
    }

    #[test]
    fn renames_files_and_parent_directories() {
        let renamed = |from: &str, to: &str| {
            rename_path(Path::new("v/a/n.md"), Path::new(from), Path::new(to))
        };
        assert_eq!(renamed("v/a/n.md", "v/m.md"), Some(PathBuf::from("v/m.md")));
        assert_eq!(renamed("v/a", "v/b"), Some(PathBuf::from("v/b/n.md")));
        assert_eq!(renamed("v/other", "v/b"), None);
    }
}
