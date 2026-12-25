use std::path::{Path, PathBuf};

use gpui_kit::{
    base::text::{TextView, TextViewState},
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
use tenon_core::{
    document::read_document,
    settings::Settings,
    watcher::{Changes, WorkspaceWatcher},
    workspace::{EntryKind, Workspace, is_markdown},
};
use tenon_ui::file_tree::{FileTreeEvent, FileTreeView};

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
    session: Option<Session>,
    notice: Option<SharedString>,
    focus: FocusHandle,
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
    _load: Task<()>,
}

enum Content {
    Loading,
    Markdown(Entity<TextViewState>),
    /// 外部删除后保留已显示的内容，并提示用户。
    Missing(Option<Entity<TextViewState>>),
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
        let (settings, notice) = match Settings::load(&data_directory) {
            Ok(settings) => (settings, None),
            Err(error) => (Settings::default(), Some(error.to_string().into())),
        };
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let mut this = Self {
            data_directory,
            settings,
            session: None,
            notice,
            focus,
        };
        if let Some(path) = workspace {
            this.open_workspace(&path, window, cx);
        }
        this
    }

    fn open_workspace(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let workspace = match Workspace::open(path, self.settings.excluded_names.clone()) {
            Ok(workspace) => workspace,
            Err(error) => return self.show_notice(error.to_string(), cx),
        };
        self.notice = None;
        let tree = cx.new(|cx| FileTreeView::new(workspace.clone(), cx));
        let subscription = cx.subscribe(&tree, |this, _, event, cx| match event {
            FileTreeEvent::Open(entry) if entry.kind == EntryKind::Link => {
                this.show_notice("Tenon 不跟随符号链接或目录联接".into(), cx);
            }
            FileTreeEvent::Open(entry) => this.navigate(entry.path.clone(), cx),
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

    fn navigate(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if let Some(session) = &mut self.session {
            session.history.visit(path.clone());
            self.show_document(path, cx);
        }
    }

    fn step_history(&mut self, offset: isize, cx: &mut Context<Self>) {
        if let Some(path) = self
            .session
            .as_mut()
            .and_then(|session| session.history.step(offset))
        {
            self.show_document(path, cx);
        }
    }

    fn show_document(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.notice = None;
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
            _load: load,
        });
        cx.notify();
    }

    fn finish_loading(
        &mut self,
        path: &Path,
        result: tenon_core::Result<String>,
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
            Content::Markdown(text) | Content::Missing(Some(text)) => Some(text.clone()),
            _ => None,
        };
        document.content = match result {
            Ok(source) => match shown {
                Some(text) => {
                    text.update(cx, |text, cx| text.set_text(&source, cx));
                    Content::Markdown(text)
                }
                None => Content::Markdown(cx.new(|cx| TextViewState::markdown(&source, cx))),
            },
            Err(_) if !path.exists() => Content::Missing(shown),
            Err(error) => Content::Failed(error.to_string().into()),
        };
        cx.notify();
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

    fn toggle_assistant(&mut self, _: &ToggleAssistant, _: &mut Window, cx: &mut Context<Self>) {
        self.settings.assistant_visible = !self.settings.assistant_visible;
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
            Content::Missing(Some(text)) => v_flex()
                .size_full()
                .child(banner(
                    "文件已被删除或移动，下面是最后读取的内容".into(),
                    cx,
                ))
                .child(div().flex_1().min_h_0().child(reader(text)))
                .into_any_element(),
            Content::Markdown(text) => reader(text).into_any_element(),
        }
    }

    fn render_assistant(&self, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .size_full()
            .bg(cx.theme().title_bar)
            .child(message("尚未连接 AI 提供方", cx))
    }
}

fn load_document(workspace: Workspace, path: PathBuf, cx: &mut Context<Tenon>) -> Task<()> {
    cx.spawn(async move |this, cx| {
        let target = path.clone();
        let result = cx
            .background_spawn(async move {
                workspace.ensure_inside(&target)?;
                read_document(&target)
            })
            .await;
        let _ = this.update(cx, |this, cx| this.finish_loading(&path, result, cx));
    })
}

fn reader(text: &Entity<TextViewState>) -> impl IntoElement {
    h_flex()
        .size_full()
        .items_start()
        .justify_center()
        .px_6()
        .child(
            div().w_full().h_full().max_w(px(820.)).child(
                TextView::new(text)
                    .selectable(true)
                    .scrollable(true)
                    // 本地与远程图片在 M2 统一处理，此前一律不加载。
                    .image_source(|_| PathBuf::new().into()),
            ),
        )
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
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
                            .child(self.render_assistant(cx)),
                    )
                    .into_any_element()
            }
        };
        v_flex()
            .size_full()
            .track_focus(&self.focus)
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .on_action(cx.listener(Self::prompt_for_folder))
            .on_action(cx.listener(Self::toggle_tree))
            .on_action(cx.listener(Self::toggle_assistant))
            .on_action(cx.listener(|this, _: &GoBack, _, cx| this.step_history(-1, cx)))
            .on_action(cx.listener(|this, _: &GoForward, _, cx| this.step_history(1, cx)))
            .child(self.render_toolbar(cx))
            .when_some(self.notice.clone(), |this, notice| {
                this.child(banner(notice, cx))
            })
            .child(div().flex_1().min_h_0().w_full().child(body))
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
