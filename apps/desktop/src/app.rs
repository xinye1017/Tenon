#[cfg(windows)]
mod background;
#[cfg(feature = "bench")]
mod bench;
mod captures;
mod home;
mod jump;
mod tabs;

use std::{
    ops::Range,
    path::{Path, PathBuf},
    sync::Arc,
};

use crate::{
    assets,
    layout::{ASSISTANT_RANGE, Arrangement, Display, Layout, Panel, READING_MIN, TREE_RANGE, View},
    themes::{self, Themes, ThemesEvent},
};
use gpui_kit::{
    assets::IconName as LucideName,
    base::FocusTrapElement as _,
    component::{
        ActiveTheme as _, Disableable as _, Icon, IconName, Selectable as _, Sizable as _,
        TitleBar,
        button::{Button, ButtonVariants as _},
        h_flex,
        menu::{DropdownMenu as _, PopupMenuItem},
        resizable::{ResizableState, h_resizable, resizable_panel},
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use tenon_ai::AgentProvider;
use tenon_core::{
    anchor::TextAnchor,
    finder::File,
    links::{LinkTarget, check_image, is_image, resolve_link},
    markdown,
    settings::Settings,
    theme::ThemeStore,
    watcher::{Changes, WorkspaceWatcher},
    workspace::{EntryKind, Workspace, is_markdown, is_text},
};
use tenon_ui::{
    assistant::{Assistant, AssistantEvent},
    blocks::{self, BlockRenderers},
    file_tree::{FileTreeEvent, FileTreeView},
    organize::{Organizer, OrganizerEvent},
    playground::{Playground, PlaygroundEvent},
    quote::Quote,
    reader::{self, Place, Reader, ReaderEvent},
    surface,
};

actions!(
    tenon,
    [
        OpenFolder,
        ToggleTree,
        ToggleAssistant,
        ToggleFocusedReading,
        Dismiss,
        GoBack,
        GoForward
    ]
);

/// 单行顶栏，兼作窗口标题栏。
const TOOLBAR_HEIGHT: Pixels = px(36.);
/// 覆盖面板至少让出的正文宽度，提示用户正文仍在下面。
const COVER_MARGIN: Pixels = px(48.);

pub fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("ctrl-o", OpenFolder, None),
        KeyBinding::new("ctrl-p", jump::JumpToFile, None),
        KeyBinding::new("ctrl-k", jump::RunCommand, None),
        KeyBinding::new("ctrl-w", tabs::CloseTab, None),
        KeyBinding::new("ctrl-tab", tabs::NextTab, None),
        KeyBinding::new("ctrl-shift-tab", tabs::PreviousTab, None),
        KeyBinding::new("ctrl-b", ToggleTree, None),
        KeyBinding::new("ctrl-j", ToggleAssistant, None),
        KeyBinding::new("f11", ToggleFocusedReading, None),
        KeyBinding::new("escape", Dismiss, None),
        KeyBinding::new("ctrl-v", captures::CaptureClipboard, Some("Home")),
        KeyBinding::new("alt-left", GoBack, None),
        KeyBinding::new("alt-right", GoForward, None),
    ]);
}

pub struct Tenon {
    data_directory: PathBuf,
    settings: Settings,
    themes: Entity<Themes>,
    assistant: Entity<Assistant>,
    playground: Option<Entity<Playground>>,
    playground_visible: bool,
    organizing: bool,
    home: home::Home,
    captures: captures::Captures,
    jump: jump::Jump,
    #[cfg(windows)]
    background: background::Background,
    session: Option<Session>,
    notice: Option<SharedString>,
    /// 与 `notice` 分开：打开文档等操作会清除提示，但主题在修好之前仍然无效。
    theme_error: Option<SharedString>,
    theme_error_expanded: bool,
    /// 提示是否展开了首行之后的详情。
    notice_expanded: bool,
    choices: Option<Choices>,
    focus: FocusHandle,
    layout: Layout,
    /// 上次布局时的窗口宽度。
    width: Pixels,
    cover_focus: FocusHandle,
    /// 打开覆盖面板之前的焦点。
    return_focus: Option<FocusHandle>,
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
    /// 用户首次打开整理页时才创建。
    organizer: Option<Entity<Organizer>>,
    document: Option<Document>,
    tabs: tabs::Tabs,
    /// 上次列出的全部文件，供快速跳转使用。
    files: Option<Arc<Vec<File>>>,
    _watcher: Option<WorkspaceWatcher>,
    _tasks: Vec<Task<()>>,
    _subscription: Subscription,
}

struct Document {
    path: PathBuf,
    content: Content,
    /// 读取完成后要滚动到的标题。
    fragment: Option<String>,
    /// 读取完成后要恢复的阅读位置。
    place: Option<Place>,
    /// 读取完成后要回跳到的引用。
    reference: Option<TextAnchor>,
    /// 读取完成后要显示的原文位置。
    source_offset: Option<usize>,
    _link: Task<()>,
    _load: Task<()>,
}

enum Content {
    Loading,
    Markdown(Entity<Reader>),
    /// 外部删除后保留已显示的内容，并提示用户。
    Missing(Option<Entity<Reader>>),
    Image,
    Unsupported,
    Failed(SharedString),
}

#[derive(Default)]
struct History {
    entries: Vec<Visit>,
    index: usize,
}

struct Visit {
    path: PathBuf,
    /// 离开时的阅读位置。
    place: Option<Place>,
}

impl History {
    fn visit(&mut self, path: PathBuf) {
        if self.current().is_none_or(|visit| visit.path != path) {
            self.push(path);
        }
    }

    fn push(&mut self, path: PathBuf) {
        self.entries.truncate(self.index + 1);
        self.entries.push(Visit { path, place: None });
        self.index = self.entries.len() - 1;
    }

    fn current(&self) -> Option<&Visit> {
        self.entries.get(self.index)
    }

    fn leave(&mut self, place: Option<Place>) {
        if let Some(visit) = self.entries.get_mut(self.index)
            && place.is_some()
        {
            visit.place = place;
        }
    }

    fn step(&mut self, offset: isize) -> Option<&Visit> {
        let index = self.index.checked_add_signed(offset)?;
        self.entries.get(index)?;
        self.index = index;
        self.current()
    }

    fn can_step(&self, offset: isize) -> bool {
        self.index
            .checked_add_signed(offset)
            .is_some_and(|index| index < self.entries.len())
    }

    fn rename(&mut self, from: &Path, to: &Path, root: &Path) {
        for visit in &mut self.entries {
            if let Some(renamed) = rename_path(&visit.path, from, to) {
                if let Some(place) = &mut visit.place {
                    place.rename(renamed.strip_prefix(root).unwrap_or(&renamed));
                }
                visit.path = renamed;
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
        let mut theme_error = None;
        let (settings, notice) = match Settings::load(&data_directory) {
            Ok(settings) => (settings, None),
            Err(error) => (Settings::default(), Some(error.to_string().into())),
        };
        let store = ThemeStore::new(&data_directory);
        let theme = settings.theme.clone();
        let themes = cx.new(|cx| {
            let (themes, error) = Themes::new(store, theme, cx);
            theme_error = error;
            themes
        });
        cx.subscribe(&themes, |this, _, event, cx| match event {
            ThemesEvent::Selected(id) => {
                this.theme_error = None;
                this.settings.theme = id.clone();
                this.save_settings(cx);
                cx.notify();
            }
            ThemesEvent::Reloaded => {
                this.theme_error = None;
                cx.notify();
            }
            ThemesEvent::Failed(message) => {
                this.theme_error = Some(message.clone());
                this.theme_error_expanded = false;
                cx.notify();
            }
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
        assistant.update(cx, |assistant, cx| {
            assistant.set_interactive_blocks(settings.interactive_blocks, cx);
        });
        cx.subscribe_in(
            &assistant,
            window,
            |this, _, event, window, cx| match event {
                AssistantEvent::ProviderSelected(id) => {
                    this.settings.provider = (*id).to_owned();
                    this.save_settings(cx);
                }
                AssistantEvent::ExecutableChosen(id, path) => {
                    this.settings
                        .executables
                        .insert((*id).to_owned(), path.clone());
                    this.save_settings(cx);
                    let providers = providers(&this.settings);
                    this.assistant
                        .update(cx, |assistant, cx| assistant.set_providers(providers, cx));
                }
                AssistantEvent::OpenReference(anchor) => {
                    this.open_reference((**anchor).clone(), window, cx);
                }
                AssistantEvent::OpenPlayground(source) => {
                    this.open_playground(Some(source.clone()), window, cx);
                }
            },
        )
        .detach();
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let this = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            this.update(cx, |this, cx| this.close_window(window, cx))
                .unwrap_or(true)
        });
        cx.observe_window_appearance(window, |this, _, cx| {
            this.themes
                .update(cx, |themes, cx| themes.appearance_changed(cx));
        })
        .detach();
        cx.observe_window_bounds(window, |this, window, cx| this.resize(window, cx))
            .detach();
        let mut this = Self {
            data_directory,
            settings,
            themes,
            assistant,
            playground: None,
            playground_visible: false,
            organizing: false,
            home: home::Home::default(),
            captures: captures::Captures::default(),
            jump: jump::Jump::default(),
            #[cfg(windows)]
            background: background::Background::new(window),
            session: None,
            notice,
            notice_expanded: false,
            theme_error,
            theme_error_expanded: false,
            choices: None,
            focus,
            layout: Layout::default(),
            width: window.viewport_size().width,
            cover_focus: cx.focus_handle(),
            return_focus: None,
        };
        if let Some(path) = workspace {
            this.open_workspace(&path, window, cx);
        }
        this.check_home(cx);
        this.accept_drops(window, cx);
        this.resume_jobs(cx);
        #[cfg(windows)]
        this.apply_background(cx);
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
        self.home.visible = false;
        self.playground_visible = false;
        self.organizing = false;
        self.assistant.update(cx, |assistant, cx| {
            assistant.set_workspace(workspace.root().to_owned(), cx);
        });
        let tree = cx.new(|cx| FileTreeView::new(workspace.clone(), cx));
        let subscription =
            cx.subscribe_in(&tree, window, |this, _, event, window, cx| match event {
                FileTreeEvent::Open(entry) if entry.kind == EntryKind::Link => {
                    this.show_notice("Tenon 不跟随符号链接或目录联接".into(), cx);
                }
                FileTreeEvent::Open(entry) => {
                    if window.modifiers().control {
                        this.add_tab(cx);
                    }
                    this.navigate(entry.path.clone(), None, cx);
                    // 原来的阅读器已被替换。
                    this.return_focus = None;
                    this.close_cover(window, cx);
                }
                FileTreeEvent::Failed(message) => this.show_notice(message.to_string(), cx),
            });
        let mut tasks = Vec::new();
        let watcher = match crate::watch(workspace.root()) {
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
                watcher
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
            organizer: None,
            document: None,
            tabs: tabs::Tabs::default(),
            files: None,
            _watcher: watcher,
            _tasks: tasks,
            _subscription: subscription,
        });
        self.save_settings(cx);
        self.scan_files(cx);
        cx.notify();
    }

    fn navigate(&mut self, path: PathBuf, fragment: Option<String>, cx: &mut Context<Self>) {
        self.leave_place(cx);
        if let Some(session) = &mut self.session {
            session.tabs.history_mut().visit(path.clone());
            self.show_document(path, fragment, None, cx);
        }
    }

    fn leave_place(&mut self, cx: &App) {
        let place = self.reader().and_then(|reader| reader.read(cx).place(cx));
        if let Some(session) = &mut self.session {
            session.tabs.history_mut().leave(place);
        }
    }

    fn record_jump(&mut self, from: Place) {
        if let Some(session) = &mut self.session
            && let Some(document) = &session.document
        {
            let history = session.tabs.history_mut();
            history.leave(Some(from));
            history.push(document.path.clone());
        }
    }

    fn step_history(&mut self, offset: isize, cx: &mut Context<Self>) {
        if self.on_home() {
            return;
        }
        self.leave_place(cx);
        let Some((path, place)) = self
            .session
            .as_mut()
            .and_then(|session| session.tabs.history_mut().step(offset))
            .map(|visit| (visit.path.clone(), visit.place.clone()))
        else {
            return;
        };
        match (self.reader(), place) {
            (Some(reader), Some(place)) if self.is_showing(&path) => {
                reader.update(cx, |reader, cx| reader.restore(place, cx));
                cx.notify();
            }
            (_, place) => self.show_document(path, None, place, cx),
        }
    }

    fn show_document(
        &mut self,
        path: PathBuf,
        fragment: Option<String>,
        place: Option<Place>,
        cx: &mut Context<Self>,
    ) {
        self.notice = None;
        self.choices = None;
        self.playground_visible = false;
        self.organizing = false;
        self.home.visible = false;
        self.name_document(&path, cx);
        let Some(session) = &mut self.session else {
            return;
        };
        session
            .tree
            .update(cx, |tree, cx| tree.select(Some(&path), cx));
        let readable = is_markdown(&path) || is_text(&path);
        let opened = path.clone();
        let (content, load) = if readable {
            (
                Content::Loading,
                load_document(session.workspace.clone(), path.clone(), cx),
            )
        } else if is_image(&path) {
            let workspace = session.workspace.clone();
            (Content::Loading, load_image(workspace, path.clone(), cx))
        } else {
            (Content::Unsupported, Task::ready(()))
        };
        session.document = Some(Document {
            path,
            content,
            fragment,
            place,
            reference: None,
            source_offset: None,
            _link: Task::ready(()),
            _load: load,
        });
        if readable {
            self.record_reading(&opened, cx);
        }
        cx.notify();
    }

    fn name_document(&self, path: &Path, cx: &mut Context<Self>) {
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned().into());
        self.assistant
            .update(cx, |assistant, cx| assistant.set_document(name, cx));
    }

    fn finish_loading(
        &mut self,
        path: &Path,
        result: tenon_core::Result<markdown::Document>,
        cx: &mut Context<Self>,
    ) {
        let interactive = self.settings.interactive_blocks;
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
                            cx.new(|cx| Reader::new(loaded, BlockRenderers::new(interactive), cx));
                        cx.subscribe(&reader, |this, _, event, cx| match event {
                            ReaderEvent::OpenLink { url, new_tab } => {
                                this.open_link(url.clone(), *new_tab, cx);
                            }
                            ReaderEvent::AskAi(quote) => {
                                this.ask_ai(quote.as_deref().cloned(), cx);
                            }
                            ReaderEvent::Jumped(from) => {
                                this.record_jump((**from).clone());
                                cx.notify();
                            }
                        })
                        .detach();
                        reader
                    }
                };
                if let Some(fragment) = document.fragment.take()
                    && !reader.update(cx, |reader, cx| reader.go_to_heading(&fragment, cx))
                {
                    self.notice = Some(missing_heading(&reader, &fragment, cx).into());
                }
                if let Some(place) = document.place.take() {
                    reader.update(cx, |reader, cx| reader.restore(place, cx));
                }
                if let Some(offset) = document.source_offset.take() {
                    reader.update(cx, |reader, cx| {
                        let anchor = TextAnchor::line(reader.document(), offset);
                        if let Some(anchor) = anchor {
                            reader.reveal_reference(anchor, false, cx);
                        }
                    });
                }
                if let Some(anchor) = document.reference.take() {
                    reader.update(cx, |reader, cx| reader.reveal_reference(anchor, false, cx));
                }
                let current = reader.read(cx).document().clone();
                self.assistant
                    .update(cx, |assistant, cx| assistant.document_changed(&current, cx));
                Content::Markdown(reader)
            }
            Err(_) if !path.exists() => Content::Missing(shown),
            Err(error) => Content::Failed(error.to_string().into()),
        };
        cx.notify();
    }

    fn open_link(&mut self, url: SharedString, new_tab: bool, cx: &mut Context<Self>) {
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
            let _ = this.update(cx, |this, cx| {
                if new_tab && matches!(target, LinkTarget::Document { .. } | LinkTarget::File(_)) {
                    this.add_tab(cx);
                }
                this.follow(target, cx);
            });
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
                if let Some(reader) = self.reader()
                    && !reader.update(cx, |reader, cx| reader.jump_to_heading(&fragment, cx))
                {
                    self.show_notice(missing_heading(&reader, &fragment, cx), cx);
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

    /// 正在显示的阅读器：试验区打开时为它的预览。
    fn active_reader(&self, cx: &App) -> Option<Entity<Reader>> {
        if self.on_home() {
            return None;
        }
        match self.shown_playground() {
            Some(playground) => playground.read(cx).preview().cloned(),
            None => self.reader(),
        }
    }

    fn shown_playground(&self) -> Option<&Entity<Playground>> {
        self.playground.as_ref().filter(|_| self.playground_visible)
    }

    /// 打开试验区。`source` 为 `None` 时保留已有的草稿。
    fn open_playground(
        &mut self,
        source: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let interactive = self.settings.interactive_blocks;
        let playground = self.playground.get_or_insert_with(|| {
            let playground =
                cx.new(|cx| Playground::new(interactive, self.data_directory.clone(), window, cx));
            cx.subscribe_in(&playground, window, |this, _, event, window, cx| {
                match event {
                    PlaygroundEvent::Closed => {
                        this.playground = None;
                        this.hide_playground(window, cx);
                    }
                    PlaygroundEvent::Quit => this.quit(cx),
                    PlaygroundEvent::AskAi(quote) => this.ask_about_draft((**quote).clone(), cx),
                    PlaygroundEvent::OpenLink(url) => {
                        // 草稿没有所在位置，只能打开网页。
                        if url.starts_with("https://") || url.starts_with("http://") {
                            cx.open_url(url);
                        } else {
                            this.show_notice("试验区只能打开网页链接".into(), cx);
                        }
                    }
                }
            })
            .detach();
            cx.observe(&playground, |_, _, cx| cx.notify()).detach();
            playground
        });
        let provider = self.assistant.read(cx).provider().cloned();
        playground.update(cx, |playground, cx| {
            playground.writer_provider(provider);
            if let Some(source) = source {
                playground.open(source, window, cx);
            }
            playground.focus_input(window, cx);
        });
        self.playground_visible = true;
        self.organizing = false;
        self.return_focus = None;
        self.layout.focused_reading = false;
        self.close_cover(window, cx);
        cx.notify();
    }

    fn edit_current(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(reader) = self.reader() else { return };
        let document = reader.read(cx).document().clone();
        let path = document.id.workspace.join(&document.id.path);
        cx.spawn_in(window, async move |this, cx| {
            let loaded = cx
                .background_spawn(async move { tenon_core::editor::Target::open(path) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| match loaded {
                Ok((file, source)) if source == document.source => {
                    if this
                        .reader()
                        .is_none_or(|reader| reader.read(cx).document().id != document.id)
                    {
                        return;
                    }
                    this.open_playground(None, window, cx);
                    if let Some(editor) = &this.playground {
                        editor.update(cx, |editor, cx| {
                            editor.open_target(source, Some(file), window, cx)
                        });
                    }
                }
                Ok(_) => this.show_notice("文件已变化，请重新打开后再编辑".into(), cx),
                Err(e) => this.show_notice(e, cx),
            });
        })
        .detach();
    }

    fn toggle_playground(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.playground_visible {
            self.hide_playground(window, cx);
        } else {
            self.open_playground(None, window, cx);
        }
    }

    fn toggle_organizer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let data_directory = self.data_directory.clone();
        let Some(session) = &mut self.session else {
            return;
        };
        self.organizing = !self.organizing;
        self.playground_visible = false;
        if self.organizing && session.organizer.is_none() {
            let workspace = session.workspace.clone();
            let assistant = self.assistant.clone();
            let organizer =
                cx.new(|cx| Organizer::new(workspace, &data_directory, assistant, window, cx));
            cx.subscribe(&organizer, |this, _, event, cx| match event {
                OrganizerEvent::Open(path, range) => this.open_note(path, range.clone(), cx),
                OrganizerEvent::Failed(message) => this.show_notice(message.to_string(), cx),
            })
            .detach();
            session.organizer = Some(organizer);
        }
        window.focus(&self.reading_focus(cx), cx);
        cx.notify();
    }

    /// 打开整理页中的笔记，并跳到标题或标签。
    fn open_note(&mut self, path: &Path, range: Option<Range<usize>>, cx: &mut Context<Self>) {
        self.navigate(path.to_owned(), None, cx);
        if let Some(document) = self
            .session
            .as_mut()
            .and_then(|session| session.document.as_mut())
        {
            document.source_offset = range.map(|range| range.start);
        }
    }

    /// 试验区有未保留的改动时，先让用户决定。
    #[cfg(not(windows))]
    fn close_window(&mut self, _: &Window, cx: &mut Context<Self>) -> bool {
        self.can_quit(cx)
    }

    fn quit(&mut self, cx: &mut Context<Self>) {
        #[cfg(windows)]
        self.background.remove_tray();
        cx.quit();
    }

    fn can_quit(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(playground) = &self.playground else {
            return true;
        };
        if !playground.read(cx).is_changed(cx) && !playground.read(cx).is_saving() {
            return true;
        }
        playground.update(cx, |playground, cx| playground.request_close(true, cx));
        self.playground_visible = true;
        cx.notify();
        false
    }

    /// 回到正文；草稿仍保留在内存中。
    fn hide_playground(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.playground_visible = false;
        window.focus(&self.reading_focus(cx), cx);
        cx.notify();
    }

    fn ask_about_draft(&mut self, quote: Quote, cx: &mut Context<Self>) {
        if self.session.is_none() {
            return self.show_notice("打开文件夹后才能询问 AI".into(), cx);
        }
        let mut document = markdown::Document::prepare(quote.text().to_owned(), |_| Err("图片"));
        document.id.path = "试验区（临时草稿）".into();
        self.attach(Arc::new(document), Some(quote), cx);
    }

    fn reader(&self) -> Option<Entity<Reader>> {
        match &self.session.as_ref()?.document.as_ref()?.content {
            Content::Markdown(reader) | Content::Missing(Some(reader)) => Some(reader.clone()),
            _ => None,
        }
    }

    fn apply_changes(&mut self, changes: &Changes, cx: &mut Context<Self>) {
        if let Some(organizer) = self
            .session
            .as_ref()
            .and_then(|session| session.organizer.clone())
        {
            organizer.update(cx, |organizer, cx| organizer.apply_changes(changes, cx));
        }
        if self.on_home()
            && self.settings.inbox.as_ref().is_some_and(|inbox| {
                changes.rescan || changes.paths.iter().any(|path| path.starts_with(inbox))
            })
        {
            self.refresh_inbox_suggestions(cx);
        }
        self.refresh_attached(changes, cx);
        let Some(session) = &mut self.session else {
            return;
        };
        session
            .tree
            .update(cx, |tree, cx| tree.apply_changes(changes, cx));
        for (from, to) in &changes.renames {
            session.tabs.rename(from, to, session.workspace.root());
        }
        let refresh_files = session.files.as_ref().is_some_and(|files| {
            changes.rescan
                || !changes.renames.is_empty()
                || changes
                    .paths
                    .iter()
                    .any(|path| !path.exists() || !files.iter().any(|file| file.path == *path))
        });
        let Some(document) = &mut session.document else {
            if refresh_files {
                self.scan_files(cx);
            }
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
        let path = document.path.clone();
        self.name_document(&path, cx);
        if refresh_files {
            self.scan_files(cx);
        }
        cx.notify();
    }

    fn show_notice(&mut self, message: String, cx: &mut Context<Self>) {
        self.notice = Some(message.into());
        self.notice_expanded = false;
        cx.notify();
    }

    fn save_settings(&mut self, cx: &mut Context<Self>) {
        if let Err(error) = self.settings.save(&self.data_directory) {
            self.show_notice(error.to_string(), cx);
        }
    }

    fn save_panel_sizes(&mut self, state: &Entity<ResizableState>, cx: &mut Context<Self>) {
        let sizes = state.read(cx).sizes().clone();
        let shown = self.layout.arrange(self.width, &self.settings);
        if shown.tree == Display::Docked
            && let Some(width) = sizes.first()
        {
            self.settings.tree_width = f32::from(*width);
        }
        if shown.assistant == Display::Docked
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
        self.toggle_panel(Panel::Tree, window, cx);
    }

    fn toggle_assistant(
        &mut self,
        _: &ToggleAssistant,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_panel(Panel::Assistant, window, cx);
    }

    fn toggle_panel(&mut self, panel: Panel, window: &mut Window, cx: &mut Context<Self>) {
        if self.on_home() {
            return;
        }
        let before = self.layout.arrange(self.width, &self.settings);
        let changed = self.layout.toggle(panel, self.width, &mut self.settings);
        self.panels_changed(before, changed, window, cx);
        if panel == Panel::Assistant
            && self.layout.arrange(self.width, &self.settings).assistant != Display::Hidden
        {
            self.assistant
                .update(cx, |assistant, cx| assistant.focus_input(window, cx));
        }
    }

    /// 保存偏好，并让焦点进入覆盖面板或回到触发位置。
    fn panels_changed(
        &mut self,
        before: Arrangement,
        preference_changed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if preference_changed {
            self.save_settings(cx);
        }
        let cover = self.layout.arrange(self.width, &self.settings).covering();
        match (before.covering(), cover) {
            (previous, Some(panel)) if previous != cover => {
                if previous.is_none() {
                    self.return_focus = window.focused(cx);
                }
                self.focus_panel(panel, window, cx);
            }
            (Some(_), None) => {
                let focus = self.return_focus.take().unwrap_or(self.focus.clone());
                window.focus(&focus, cx);
            }
            _ => {}
        }
        self.release_hidden_focus(before, window, cx);
        cx.notify();
    }

    /// 面板收起后不再参与按键分发，焦点留在其中会让快捷键失效。
    fn release_hidden_focus(
        &self,
        before: Arrangement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let after = self.layout.arrange(self.width, &self.settings);
        let hidden = [Panel::Tree, Panel::Assistant].into_iter().any(|panel| {
            before.get(panel) != Display::Hidden
                && after.get(panel) == Display::Hidden
                && self.in_use(panel, window, cx)
        });
        if hidden {
            window.focus(&self.reading_focus(cx), cx);
        }
    }

    fn in_use(&self, panel: Panel, window: &Window, cx: &App) -> bool {
        match (panel, &self.session) {
            (Panel::Tree, Some(session)) => {
                session.tree.focus_handle(cx).contains_focused(window, cx)
            }
            (Panel::Tree, None) => false,
            (Panel::Assistant, _) => self.assistant.focus_handle(cx).contains_focused(window, cx),
        }
    }

    fn focus_panel(&self, panel: Panel, window: &mut Window, cx: &mut Context<Self>) {
        match (panel, &self.session) {
            (Panel::Tree, Some(session)) => {
                window.focus(&session.tree.focus_handle(cx), cx);
            }
            (Panel::Assistant, _) => self
                .assistant
                .update(cx, |assistant, cx| assistant.focus_input(window, cx)),
            _ => {}
        }
    }

    fn close_cover(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let before = self.layout.arrange(self.width, &self.settings);
        self.layout.close_cover();
        self.panels_changed(before, false, window, cx);
    }

    fn resize(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let width = window.viewport_size().width;
        if width == self.width {
            return;
        }
        let before = self.layout.arrange(self.width, &self.settings);
        let [tree, assistant] =
            [Panel::Tree, Panel::Assistant].map(|panel| self.in_use(panel, window, cx));
        self.layout
            .resize(self.width, width, &self.settings, |panel| match panel {
                Panel::Tree => tree,
                Panel::Assistant => assistant,
            });
        self.width = width;
        let cover = self.layout.arrange(width, &self.settings).covering();
        if before.covering().is_none() && cover.is_some() {
            // 焦点本来就在面板内，关闭后回到正文。
            self.return_focus = Some(self.reading_focus(cx));
        }
        self.release_hidden_focus(before, window, cx);
        cx.notify();
    }

    fn reading_focus(&self, cx: &App) -> FocusHandle {
        self.reader()
            .map_or(self.focus.clone(), |reader| reader.focus_handle(cx))
    }

    fn toggle_focused_reading(
        &mut self,
        _: &ToggleFocusedReading,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.on_home() {
            return;
        }
        if !self.layout.focused_reading && (self.reader().is_none() || self.playground_visible) {
            return;
        }
        self.layout.focused_reading = !self.layout.focused_reading;
        self.layout.close_cover();
        self.return_focus = None;
        window.focus(&self.reading_focus(cx), cx);
        cx.notify();
    }

    /// 每次只关闭最上层的界面。
    fn dismiss(&mut self, _: &Dismiss, window: &mut Window, cx: &mut Context<Self>) {
        let shown = self.layout.arrange(self.width, &self.settings);
        if self.close_jump(window, cx) {
        } else if shown.covering().is_some() {
            self.close_cover(window, cx);
        } else if self.choices.take().is_some() {
            cx.notify();
        } else if self.on_home() && self.session.is_some() {
            self.leave_home(window, cx);
        } else if self
            .active_reader(cx)
            .is_some_and(|reader| reader.update(cx, |reader, cx| reader.dismiss(window, cx)))
        {
        } else if self.shown_playground().is_some() {
            self.hide_playground(window, cx);
        } else if self.layout.focused_reading {
            self.toggle_focused_reading(&ToggleFocusedReading, window, cx);
        } else {
            cx.propagate();
        }
    }

    fn ask_ai(&mut self, quote: Option<Quote>, cx: &mut Context<Self>) {
        let Some(reader) = self.reader() else { return };
        let document = reader.read(cx).document().clone();
        self.attach(document, quote, cx);
    }

    fn attach(
        &mut self,
        document: Arc<markdown::Document>,
        quote: Option<Quote>,
        cx: &mut Context<Self>,
    ) {
        self.assistant
            .update(cx, |assistant, cx| assistant.attach(document, quote, cx));
        if self
            .layout
            .show(Panel::Assistant, self.width, &mut self.settings)
        {
            self.save_settings(cx);
        }
        self.return_focus = Some(self.reading_focus(cx));
        cx.notify();
    }

    /// 回到引用的原文。来源必须是当前工作区中的文件。
    fn open_reference(&mut self, anchor: TextAnchor, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = &self.session else { return };
        let root = session.workspace.root();
        let path = root.join(&anchor.document.path);
        if anchor.document.workspace != root || session.workspace.ensure_inside(&path).is_err() {
            return self.show_notice("引用的文件不在当前工作区中".into(), cx);
        }
        self.playground_visible = false;
        self.organizing = false;
        match self.reader() {
            Some(reader) if self.is_showing(&path) => {
                reader.update(cx, |reader, cx| reader.reveal_reference(anchor, true, cx));
            }
            _ => {
                self.navigate(path, None, cx);
                let document = self
                    .session
                    .as_mut()
                    .and_then(|session| session.document.as_mut());
                if let Some(document) = document {
                    document.reference = Some(anchor);
                }
            }
        }
        self.return_focus = None;
        self.close_cover(window, cx);
        window.focus(&self.reading_focus(cx), cx);
    }

    /// 重新读取草稿引用、但没有打开的文件，以便提示引用已过时。
    fn refresh_attached(&mut self, changes: &Changes, cx: &mut Context<Self>) {
        let Some(session) = &self.session else { return };
        let root = session.workspace.root().to_owned();
        for (from, to) in &changes.renames {
            if let (Ok(from), Ok(to)) = (from.strip_prefix(&root), to.strip_prefix(&root)) {
                self.assistant
                    .update(cx, |assistant, cx| assistant.document_renamed(from, to, cx));
            }
        }
        let paths: Vec<_> = self
            .assistant
            .read(cx)
            .attached_documents()
            .map(|id| root.join(&id.path))
            .filter(|path| !self.is_showing(path))
            .filter(|path| {
                changes.rescan
                    || changes
                        .paths
                        .iter()
                        .any(|changed| path.starts_with(changed))
            })
            .collect();
        for path in paths {
            let workspace = session.workspace.clone();
            cx.spawn(async move |this, cx| {
                let loaded = cx
                    .background_spawn(async move { markdown::Document::load(&workspace, &path) })
                    .await;
                // 文件被删除时，草稿仍可发送用户确认过的内容。
                if let Ok(document) = loaded {
                    let document = Arc::new(document);
                    let _ = this.update(cx, |this, cx| {
                        this.assistant.update(cx, |assistant, cx| {
                            assistant.document_changed(&document, cx)
                        });
                    });
                }
            })
            .detach();
        }
    }

    fn render_toolbar(&self, shown: Arrangement, cx: &mut Context<Self>) -> impl IntoElement {
        let reading = self.layout.focused_reading;
        let (title_bar, border, foreground) = {
            let theme = cx.theme();
            (theme.title_bar, theme.border, theme.foreground)
        };
        let can_step = |offset| {
            self.session
                .as_ref()
                .is_some_and(|session| session.tabs.history().can_step(offset))
        };
        let home = self.on_home();
        let open = self.session.is_some() && !home;
        let has_reader_actions = !home && self.reader().is_some() && !self.playground_visible
            || self.active_reader(cx).is_some();
        let bar = h_flex()
            .size_full()
            .min_w_0()
            .gap_1()
            // 按钮已处理的按下不能再交给系统：标题栏的移动循环会吞掉松开，按钮就点不动。
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                if window.default_prevented() {
                    cx.stop_propagation();
                }
            })
            .child(
                div()
                    .pl_1()
                    .pr_1p5()
                    .flex_none()
                    .child(assets::brand_mark(px(16.), foreground)),
            )
            .child(
                Button::new("home-button")
                    .debug_selector(|| "home-button".into())
                    .ghost()
                    .with_size(px(28.))
                    .icon(LucideName::House)
                    .tooltip("主页")
                    .selected(home)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if !home {
                            this.show_home(window, cx);
                        } else if this.session.is_some() {
                            this.leave_home(window, cx);
                        }
                    })),
            )
            .when(!reading && open, |this| {
                this.child(
                    Button::new("toggle-tree")
                        .ghost()
                        .size(px(28.))
                        .icon(IconName::PanelLeft)
                        .tooltip("文件树（Ctrl+B）")
                        .selected(shown.tree != Display::Hidden)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.toggle_tree(&ToggleTree, window, cx);
                        })),
                )
            })
            .when(open, |this| {
                this.child(surface::hairline_v(cx))
                    .child(
                        Button::new("back")
                            .ghost()
                            .size(px(28.))
                            .icon(IconName::ArrowLeft)
                            .tooltip("后退（Alt+←）")
                            .disabled(!can_step(-1))
                            .on_click(cx.listener(|this, _, _, cx| this.step_history(-1, cx))),
                    )
                    .child(
                        Button::new("forward")
                            .ghost()
                            .size(px(28.))
                            .icon(IconName::ArrowRight)
                            .tooltip("前进（Alt+→）")
                            .disabled(!can_step(1))
                            .on_click(cx.listener(|this, _, _, cx| this.step_history(1, cx))),
                    )
            })
            .child(self.render_breadcrumb(cx))
            .when(self.inline_tabs(), |bar| bar.children(self.render_tabs(cx)))
            .children(
                self.active_reader(cx)
                    .map(|reader| reader::outline_button(&reader, cx)),
            )
            .when(
                !home && self.reader().is_some() && !self.playground_visible,
                |this| {
                    this.child(
                        Button::new("edit-current")
                            .ghost()
                            .h(px(28.))
                            .px(px(8.))
                            .label("编辑")
                            .debug_selector(|| "edit-current".into())
                            .on_click(
                                cx.listener(|this, _, window, cx| this.edit_current(window, cx)),
                            ),
                    )
                    .child(
                        Button::new("focused-reading")
                            .ghost()
                            .size(px(28.))
                            .icon(if reading {
                                IconName::Minimize
                            } else {
                                IconName::Maximize
                            })
                            .tooltip(if reading {
                                "退出专注阅读（Esc）"
                            } else {
                                "专注阅读（F11）"
                            })
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.toggle_focused_reading(&ToggleFocusedReading, window, cx);
                            })),
                    )
                },
            )
            .when(!reading && open, |this| {
                this.child(
                    Button::new("quick-jump")
                        .ghost()
                        .size(px(28.))
                        .icon(IconName::Search)
                        .tooltip("快速跳转（Ctrl+P）")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_jump(false, window, cx);
                        })),
                )
            })
            .when(!reading, |this| {
                this.when(open || has_reader_actions, |this| {
                    this.child(surface::hairline_v(cx))
                })
                .when(!home, |bar| {
                    bar.child(
                        Button::new("toggle-playground")
                            .ghost()
                            .h(px(28.))
                            .px(px(8.))
                            .debug_selector(|| "toggle-playground".into())
                            .label("试验区")
                            .tooltip("编辑和预览 Markdown，手动保存")
                            .selected(self.playground_visible)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.toggle_playground(window, cx);
                            })),
                    )
                })
                .when(open, |this| {
                    this.child(
                        Button::new("toggle-organizer")
                            .ghost()
                            .h(px(28.))
                            .px(px(8.))
                            .debug_selector(|| "toggle-organizer".into())
                            .label("整理")
                            .tooltip("为笔记确认归类，不移动文件")
                            .selected(self.organizing)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.toggle_organizer(window, cx);
                            })),
                    )
                })
                .when(!home, |bar| bar.child(surface::hairline_v(cx)))
                .child(themes::menu_button(&self.themes))
                .when(!home, |bar| {
                    bar.child(
                        Button::new("open-folder")
                            .ghost()
                            .h(px(28.))
                            .when(self.width < px(1080.), |b| b.w(px(28.)))
                            .icon(IconName::FolderOpen)
                            .when(self.width >= px(1080.), |this| this.label("打开文件夹"))
                            .tooltip("打开文件夹（Ctrl+O）")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.prompt_for_folder(&OpenFolder, window, cx);
                            })),
                    )
                })
                .when(open, |this| {
                    this.child(
                        Button::new("toggle-assistant")
                            .ghost()
                            .size(px(28.))
                            .icon(IconName::PanelRight)
                            .tooltip("AI 侧栏（Ctrl+J）")
                            .selected(shown.assistant != Display::Hidden)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.toggle_assistant(&ToggleAssistant, window, cx);
                            })),
                    )
                })
            });
        // 其余空白处用于拖动窗口与双击最大化。
        TitleBar::new()
            .h(TOOLBAR_HEIGHT)
            .pl_2()
            .bg(title_bar)
            .border_color(border)
            .child(bar)
    }

    fn render_cover(&self, panel: Panel, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (title_bar, border, muted) = {
            let theme = cx.theme();
            (theme.title_bar, theme.border, theme.muted_foreground)
        };
        let (title, content) = match panel {
            Panel::Tree => (
                "文件",
                self.session
                    .as_ref()
                    .map(|session| self.render_tree_panel(session, cx).into_any_element()),
            ),
            Panel::Assistant => ("AI 对话", Some(self.assistant.clone().into_any_element())),
        };
        let width = panel.width(&self.settings).min(self.width - COVER_MARGIN);
        v_flex()
            .absolute()
            .top_0()
            .bottom_0()
            .map(|this| match panel {
                Panel::Tree => this.left_0().border_r_1(),
                Panel::Assistant => this.right_0().border_l_1(),
            })
            .w(width)
            .occlude()
            .bg(title_bar)
            .border_color(border)
            .child(
                h_flex()
                    .w_full()
                    .flex_none()
                    .justify_between()
                    .pl_4()
                    .pr_2()
                    .py_1()
                    .border_b_1()
                    .border_color(border)
                    .text_sm()
                    .text_color(muted)
                    .child(title)
                    .child(
                        Button::new("close-cover")
                            .ghost()
                            .small()
                            .icon(IconName::Close)
                            .tooltip("返回正文（Esc）")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.close_cover(window, cx);
                            })),
                    ),
            )
            .child(div().flex_1().min_h_0().w_full().children(content))
            .focus_trap("cover", &self.cover_focus)
    }

    #[cfg(test)]
    fn breadcrumb(&self) -> SharedString {
        if self.on_home() {
            return "主页".into();
        }
        let Some(session) = &self.session else {
            return "Tenon".into();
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

    /// 渲染顶栏面包屑：文件夹节点点击后弹出同目录可读文件列表（仅读取后台缓存，不触发磁盘 I/O）。
    fn render_breadcrumb(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let container = h_flex()
            .flex_1()
            .min_w_0()
            .px_2()
            .gap_0p5()
            .items_center()
            .overflow_hidden()
            .text_sm();
        if self.on_home() {
            return container.child(div().text_color(theme.muted_foreground).child("主页"));
        }
        let Some(session) = &self.session else {
            return container.child(div().text_color(theme.muted_foreground).child("Tenon"));
        };
        let root = session.workspace.root().to_owned();
        let files = session.files.clone();
        let mut folders: Vec<(String, PathBuf)> = vec![(session.workspace.name(), root.clone())];
        let mut current_file: Option<String> = None;
        if let Some(relative) = session
            .document
            .as_ref()
            .and_then(|document| document.path.strip_prefix(&root).ok())
        {
            let parts: Vec<_> = relative
                .iter()
                .map(|part| part.to_string_lossy().into_owned())
                .collect();
            if let Some((last, parents)) = parts.split_last() {
                let mut acc = root.clone();
                for part in parents {
                    acc = acc.join(part);
                    folders.push((part.clone(), acc.clone()));
                }
                current_file = Some(last.clone());
            }
        }
        let chevron_color = theme.muted_foreground.opacity(0.6);
        let view = cx.weak_entity();
        let mut row = container;
        let folder_count = folders.len();
        for (index, (label, folder_path)) in folders.into_iter().enumerate() {
            if index > 0 {
                row = row.child(
                    Icon::new(IconName::ChevronRight)
                        .xsmall()
                        .flex_none()
                        .text_color(chevron_color),
                );
            }
            let is_leaf = current_file.is_none() && index + 1 == folder_count;
            let siblings = sibling_files(files.as_deref().map(Vec::as_slice), &folder_path);
            let view = view.clone();
            let active_path = session.document.as_ref().map(|doc| doc.path.clone());
            let button = Button::new(("crumb", index))
                .ghost()
                .xsmall()
                .max_w(px(180.))
                .when(is_leaf, |this| this.text_color(theme.foreground))
                .when(!is_leaf, |this| this.text_color(theme.muted_foreground))
                .label(label)
                .disabled(siblings.is_empty())
                .dropdown_menu(move |mut menu, _, _| {
                    for (name, path) in &siblings {
                        let view = view.clone();
                        let path = path.clone();
                        let checked = active_path.as_ref() == Some(&path);
                        menu =
                            menu.item(PopupMenuItem::new(name.clone()).checked(checked).on_click(
                                move |_, _, cx| {
                                    let _ = view.update(cx, |this, cx| {
                                        this.navigate(path.clone(), None, cx);
                                    });
                                },
                            ));
                    }
                    menu
                });
            row = row.child(button);
        }
        if let Some(file_name) = current_file {
            row = row
                .child(
                    Icon::new(IconName::ChevronRight)
                        .xsmall()
                        .flex_none()
                        .text_color(chevron_color),
                )
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .px_1()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.foreground)
                        .child(file_name),
                );
        }
        row
    }

    fn render_document(&self, session: &Session, cx: &mut Context<Self>) -> AnyElement {
        let Some(document) = &session.document else {
            return message(
                IconName::BookOpen,
                "从左侧选择一个 Markdown 文件",
                "或按 Ctrl+P 快速跳转到任意笔记",
                cx,
            )
            .into_any_element();
        };
        match &document.content {
            Content::Loading => {
                message(IconName::LoaderCircle, "正在读取…", "", cx).into_any_element()
            }
            Content::Image => div()
                .size_full()
                .p_6()
                .child(
                    img(document.path.clone())
                        .size_full()
                        .object_fit(ObjectFit::ScaleDown),
                )
                .into_any_element(),
            Content::Failed(error) => {
                message(IconName::TriangleAlert, error.clone(), "", cx).into_any_element()
            }
            Content::Unsupported => {
                let path = document.path.clone();
                v_flex()
                    .size_full()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .child(surface::empty_state(
                        IconName::File,
                        "暂不支持预览此类文件",
                        "可在系统资源管理器中查看或打开",
                        cx,
                    ))
                    .child(
                        Button::new("reveal")
                            .outline()
                            .small()
                            .icon(IconName::ExternalLink)
                            .label("在资源管理器中显示")
                            .on_click(move |_, _, cx| cx.reveal_path(&path)),
                    )
                    .into_any_element()
            }
            Content::Missing(None) => {
                message(IconName::File, "文件已被删除或移动，请重新选择", "", cx).into_any_element()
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

    /// 多行的解析错误只显示首末两行，源码片段在详情中用等宽字体对齐。
    fn render_notice(
        &self,
        id: &'static str,
        notice: &str,
        expanded: bool,
        slot: fn(&mut Self) -> (&mut Option<SharedString>, &mut bool),
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let (summary, details) = split_notice(notice);
        let theme = cx.theme();
        let warning = theme.warning;
        let notice_bg = warning.opacity(0.10);
        let notice_border = warning.opacity(0.35);
        let detail_bg = theme.background.opacity(0.8);
        let border = theme.border;
        let mono = theme.mono_font_family.clone();
        v_flex()
            .id(id)
            .debug_selector(|| id.into())
            .w_full()
            .flex_none()
            .bg(notice_bg)
            .border_b_1()
            .border_color(notice_border)
            .child(
                notice_row(warning)
                    .child(div().flex_1().min_w_0().child(summary))
                    .when(details.is_some(), |this| {
                        this.child(
                            Button::new("notice-details")
                                .ghost()
                                .small()
                                .label(if expanded { "收起" } else { "详情" })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let (_, expanded) = slot(this);
                                    *expanded = !*expanded;
                                    cx.notify();
                                })),
                        )
                    })
                    .child(
                        Button::new("close-notice")
                            .ghost()
                            .small()
                            .icon(IconName::Close)
                            .tooltip("关闭提示")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let (notice, expanded) = slot(this);
                                *notice = None;
                                *expanded = false;
                                cx.notify();
                            })),
                    ),
            )
            .when_some(details.filter(|_| expanded), |this, details| {
                this.child(
                    div()
                        .id("notice-text")
                        .mx_4()
                        .mb_2p5()
                        .p_2p5()
                        .max_h(px(200.))
                        .overflow_scroll()
                        .rounded(px(6.))
                        .border_1()
                        .border_color(border)
                        .bg(detail_bg)
                        .font_family(mono)
                        .text_sm()
                        .children(
                            details
                                .lines()
                                .map(|line| div().whitespace_nowrap().child(line.to_owned())),
                        ),
                )
            })
    }

    fn render_choices(&self, choices: &Choices, cx: &mut Context<Self>) -> impl IntoElement {
        let root = self
            .session
            .as_ref()
            .map(|session| session.workspace.root().to_owned())
            .unwrap_or_default();
        let theme = cx.theme();
        let bar_bg = theme.title_bar;
        let border = theme.border;
        let muted = theme.muted_foreground;
        v_flex()
            .w_full()
            .flex_none()
            .px_4()
            .py_2p5()
            .gap_2()
            .bg(bar_bg)
            .text_sm()
            .border_b_1()
            .border_color(border)
            .child(
                h_flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(
                                Icon::new(IconName::Info)
                                    .small()
                                    .flex_none()
                                    .text_color(muted),
                            )
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("有多个同名文件，请选择要打开的一个"),
                            ),
                    )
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
                    .gap_0p5()
                    .children(choices.paths.iter().enumerate().map(|(index, path)| {
                        let label = path.strip_prefix(&root).unwrap_or(path);
                        let (path, fragment) = (path.clone(), choices.fragment.clone());
                        Button::new(("choice", index))
                            .ghost()
                            .small()
                            .icon(IconName::FileText)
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
        if let Some(reader) = self.active_reader(cx) {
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

fn missing_heading(reader: &Entity<Reader>, fragment: &str, cx: &App) -> String {
    if reader.read(cx).document().plain {
        format!("文档以纯文本显示，不能跳到标题“{fragment}”")
    } else {
        format!("找不到标题“{fragment}”")
    }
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

fn load_image(workspace: Workspace, path: PathBuf, cx: &mut Context<Tenon>) -> Task<()> {
    cx.spawn(async move |this, cx| {
        let target = path.clone();
        let result = cx
            .background_spawn(async move {
                workspace
                    .ensure_inside(&target)
                    .map_err(|error| error.to_string())?;
                check_image(&target).map_err(str::to_owned)
            })
            .await;
        let _ = this.update(cx, |this, cx| {
            let session = this.session.as_mut();
            if let Some(document) = session.and_then(|session| session.document.as_mut())
                && document.path == path
            {
                document.content = match result {
                    Ok(()) => Content::Image,
                    Err(error) => Content::Failed(error.into()),
                };
                cx.notify();
            }
        });
    })
}

/// 从已缓存的文件列表中取出某个文件夹的直属可读文件，最多 30 项。
pub(super) fn sibling_files(files: Option<&[File]>, folder: &Path) -> Vec<(String, PathBuf)> {
    let Some(files) = files else {
        return Vec::new();
    };
    let mut found: Vec<_> = files
        .iter()
        .filter(|file| {
            file.path.parent() == Some(folder) && (is_markdown(&file.path) || is_text(&file.path))
        })
        .filter_map(|file| {
            let name = file.path.file_name()?.to_string_lossy().into_owned();
            Some((name, file.path.clone()))
        })
        .collect();
    found.sort_by_key(|a| a.0.to_lowercase());
    found.truncate(30);
    found
}

impl Tenon {
    fn render_tree_panel(
        &self,
        session: &Session,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let links = self
            .reader()
            .filter(|_| !self.organizing && !self.playground_visible)
            .map(|reader| reader.read(cx).document().clone())
            .filter(|doc| !doc.outgoing.is_empty());
        let theme = cx.theme();
        v_flex()
            .size_full()
            .bg(theme.title_bar)
            .child(
                h_flex()
                    .w_full()
                    .h(px(36.))
                    .flex_none()
                    .px_3()
                    .gap_2()
                    .items_center()
                    .justify_between()
                    .child(
                        Icon::new(IconName::FolderOpen)
                            .with_size(px(16.))
                            .text_color(theme.muted_foreground),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.foreground)
                            .child(session.workspace.name()),
                    )
                    .child(
                        Button::new("tree-quick-jump")
                            .ghost()
                            .xsmall()
                            .icon(IconName::Search)
                            .tooltip("快速跳转文件（Ctrl+P）")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_jump(false, window, cx);
                            })),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .py(px(4.))
                    .child(session.tree.clone()),
            )
            .when_some(links, |tree, doc| {
                tree.child(
                    v_flex()
                        .flex_none()
                        .border_t_1()
                        .border_color(theme.border)
                        .p_2()
                        .gap_1()
                        .child(
                            div()
                                .px_1()
                                .text_size(px(12.))
                                .text_color(theme.muted_foreground)
                                .child("本文链接"),
                        )
                        .child(
                            v_flex()
                                .id("outgoing")
                                .max_h(px(112.))
                                .overflow_y_scroll()
                                .children(doc.outgoing.iter().enumerate().map(
                                    |(i, (name, url))| {
                                        let target: SharedString = url.clone().into();
                                        h_flex()
                                            .id(("outgoing", i))
                                            .h(px(28.))
                                            .flex_none()
                                            .w_full()
                                            .gap(px(8.))
                                            .px_1()
                                            .rounded(px(4.))
                                            .cursor_pointer()
                                            .debug_selector(move || format!("outgoing-{i}"))
                                            .focusable()
                                            .tab_stop(true)
                                            .border_1()
                                            .border_color(transparent_black())
                                            .focus_visible(|s| s.border_color(theme.ring))
                                            .hover(|s| s.bg(theme.list_hover))
                                            .active(|s| s.bg(theme.secondary_active))
                                            .child(
                                                Icon::new(LucideName::Link)
                                                    .small()
                                                    .text_color(theme.primary),
                                            )
                                            .child(
                                                div()
                                                    .min_w_0()
                                                    .truncate()
                                                    .text_size(px(13.))
                                                    .child(name.clone()),
                                            )
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.open_link(
                                                    target.clone(),
                                                    window.modifiers().control,
                                                    cx,
                                                );
                                            }))
                                    },
                                )),
                        ),
                )
            })
    }
}

fn message(
    icon: IconName,
    title: impl Into<SharedString>,
    subtitle: impl Into<SharedString>,
    cx: &App,
) -> impl IntoElement {
    div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .child(surface::empty_state(icon, title, subtitle, cx))
}

/// 多行提示的摘要与完整内容。
fn split_notice(notice: &str) -> (String, Option<String>) {
    let notice = notice.trim_end();
    match (notice.split_once('\n'), notice.rsplit_once('\n')) {
        (Some((first, _)), Some((_, reason))) => {
            (format!("{first}：{reason}"), Some(notice.to_owned()))
        }
        _ => (notice.to_owned(), None),
    }
}

fn notice_row(warning: Hsla) -> Div {
    h_flex()
        .w_full()
        .items_center()
        .px_4()
        .py_2()
        .gap_2()
        .text_sm()
        .child(
            Icon::new(IconName::TriangleAlert)
                .small()
                .flex_none()
                .text_color(warning),
        )
}

fn banner(text: SharedString, cx: &App) -> impl IntoElement {
    let theme = cx.theme();
    let warning = theme.warning;
    notice_row(warning)
        .flex_none()
        .bg(warning.opacity(0.10))
        .border_b_1()
        .border_color(warning.opacity(0.35))
        .child(div().min_w_0().child(text))
}

impl Render for Tenon {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.captures.viewport = window.viewport_size();
        // 切换文档会销毁持有焦点的阅读器；没有焦点时快捷键全部失效。
        if window.focused(cx).is_none() {
            window.focus(&self.focus, cx);
        }
        self.layout.enter(if self.on_home() {
            View::Reading
        } else if self.playground_visible {
            View::Playground
        } else if self.organizing {
            View::Organizer
        } else {
            View::Reading
        });
        let shown = if self.on_home() {
            Arrangement::default()
        } else {
            self.layout.arrange(self.width, &self.settings)
        };
        if let Some(reader) = self.reader() {
            let width = shown.reading_width(self.width, &self.settings);
            reader.update(cx, |reader, _| reader.set_available_width(width));
        }
        if let Some(playground) = self.shown_playground().cloned() {
            let width = match self.session {
                Some(_) => shown.reading_width(self.width, &self.settings),
                None => self.width,
            };
            playground.update(cx, |playground, cx| {
                playground.set_available_width(width, cx)
            });
        }
        let body = match &self.session {
            None if self.playground_visible => div()
                .flex_1()
                .min_h_0()
                .children(self.playground.clone())
                .into_any_element(),
            _ if self.on_home() => self.render_home(cx).into_any_element(),
            None => div().into_any_element(),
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
                            .visible(shown.tree == Display::Docked)
                            .when(shown.tree == Display::Docked, |this| {
                                this.child(self.render_tree_panel(session, cx))
                            }),
                    )
                    .child(
                        resizable_panel()
                            .when(shown != Arrangement::default(), |this| {
                                // 拖动分隔线时不把正文压到需要收栏的宽度。
                                this.size_range(READING_MIN.min(self.width)..Pixels::MAX)
                            })
                            .child(match self.shown_playground() {
                                Some(playground) => playground.clone().into_any_element(),
                                None if self.organizing => div()
                                    .size_full()
                                    .children(session.organizer.clone())
                                    .into_any_element(),
                                None => v_flex()
                                    .size_full()
                                    .when(!self.inline_tabs(), |this| {
                                        this.children(self.render_tabs(cx))
                                    })
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_h_0()
                                            .child(self.render_document(session, cx)),
                                    )
                                    .into_any_element(),
                            }),
                    )
                    .child(
                        resizable_panel()
                            .size(px(self.settings.assistant_width))
                            .size_range(ASSISTANT_RANGE)
                            .fixed()
                            .visible(shown.assistant == Display::Docked)
                            .when(shown.assistant == Display::Docked, |this| {
                                this.child(self.assistant.clone())
                            }),
                    )
                    .into_any_element()
            }
        };
        let root = v_flex()
            .size_full()
            .track_focus(&self.focus)
            .when(self.on_home(), |this| this.key_context("Home"))
            .on_action(cx.listener(Self::capture_clipboard))
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .on_action(blocks::copy_selection)
            .on_action(cx.listener(Self::prompt_for_folder))
            .on_action(cx.listener(|this, _: &jump::JumpToFile, window, cx| {
                this.open_jump(false, window, cx);
            }))
            .on_action(cx.listener(|this, _: &jump::RunCommand, window, cx| {
                this.open_jump(true, window, cx);
            }))
            .on_action(cx.listener(|this, _: &jump::ShowHome, window, cx| {
                this.show_home(window, cx);
            }))
            .on_action(cx.listener(|this, _: &jump::TogglePlayground, window, cx| {
                this.toggle_playground(window, cx);
            }))
            .on_action(cx.listener(|this, _: &jump::ToggleOrganizer, window, cx| {
                this.home.visible = false;
                this.toggle_organizer(window, cx);
            }))
            .on_action(cx.listener(Self::close_active_tab))
            .on_action(cx.listener(Self::next_tab))
            .on_action(cx.listener(Self::previous_tab))
            .on_action(cx.listener(Self::toggle_tree))
            .on_action(cx.listener(Self::toggle_assistant))
            .on_action(cx.listener(Self::toggle_focused_reading))
            .on_action(cx.listener(Self::dismiss))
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
            .on_action(cx.listener(|this, _: &reader::CopyMarkdown, window, cx| {
                this.with_reader(cx, |reader, cx| reader.copy_markdown(window, cx));
            }))
            .on_action(cx.listener(|this, _: &reader::AskAi, _, cx| {
                this.with_reader(cx, Reader::ask_ai);
            }))
            .child(self.render_toolbar(shown, cx))
            .when_some(self.theme_error.clone(), |this, error| {
                let expanded = self.theme_error_expanded;
                this.child(self.render_notice(
                    "theme-error",
                    &error,
                    expanded,
                    |this| (&mut this.theme_error, &mut this.theme_error_expanded),
                    cx,
                ))
            })
            .when_some(self.notice.clone(), |this, notice| {
                let expanded = self.notice_expanded;
                this.child(self.render_notice(
                    "notice",
                    &notice,
                    expanded,
                    |this| (&mut this.notice, &mut this.notice_expanded),
                    cx,
                ))
            })
            .children(self.render_captures(cx))
            .when_some(self.choices.as_ref(), |this, choices| {
                this.child(self.render_choices(choices, cx))
            })
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(body)
                    .children(shown.covering().map(|panel| self.render_cover(panel, cx)))
                    .children(self.render_jump(cx))
                    .children(self.render_drop_overlay(cx)),
            );
        #[cfg(feature = "bench")]
        let root = root.child(bench::paint_probe());
        root
    }
}

#[cfg(test)]
mod tests;
