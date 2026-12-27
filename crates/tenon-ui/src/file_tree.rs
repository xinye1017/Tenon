#[cfg(test)]
mod tests;

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use gpui_kit::{
    component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex},
    prelude::FluentBuilder as _,
    *,
};
use tenon_core::{
    file_tree::{FileTree, Row},
    watcher::Changes,
    workspace::{Entry, EntryKind, Workspace},
};

actions!(
    file_tree,
    [SelectPrevious, SelectNext, Expand, Collapse, Open]
);

const CONTEXT: &str = "FileTree";
const ROW_HEIGHT: Pixels = px(28.);
const INDENT: Pixels = px(12.);

pub enum FileTreeEvent {
    Open(Entry),
    Failed(SharedString),
}

/// 按需读取、虚拟化渲染的工作区文件树。
pub struct FileTreeView {
    workspace: Workspace,
    tree: FileTree,
    selected: Option<PathBuf>,
    /// 正在读取的目录与最近一次读取的编号；较早的读取可能更晚返回。
    loads: HashMap<PathBuf, u64>,
    last_load: u64,
    focus: FocusHandle,
    scroll: UniformListScrollHandle,
}

impl EventEmitter<FileTreeEvent> for FileTreeView {}

pub fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("up", SelectPrevious, Some(CONTEXT)),
        KeyBinding::new("down", SelectNext, Some(CONTEXT)),
        KeyBinding::new("right", Expand, Some(CONTEXT)),
        KeyBinding::new("left", Collapse, Some(CONTEXT)),
        KeyBinding::new("enter", Open, Some(CONTEXT)),
    ]);
}

impl FileTreeView {
    pub fn new(workspace: Workspace, cx: &mut Context<Self>) -> Self {
        let root = workspace.root().to_owned();
        let mut view = Self {
            tree: FileTree::new(root.clone()),
            workspace,
            selected: None,
            loads: HashMap::new(),
            last_load: 0,
            focus: cx.focus_handle(),
            scroll: UniformListScrollHandle::new(),
        };
        view.load(root, cx);
        view
    }

    pub fn select(&mut self, path: Option<&Path>, cx: &mut Context<Self>) {
        self.selected = path.map(Path::to_owned);
        cx.notify();
    }

    /// 只重新读取受影响且已加载的目录。
    pub fn apply_changes(&mut self, changes: &Changes, cx: &mut Context<Self>) {
        let mut reload = Vec::new();
        for (from, to) in &changes.renames {
            reload.extend(self.tree.rename_directory(from, to));
            if let Some(selected) = &mut self.selected
                && let Ok(rest) = selected.strip_prefix(from)
            {
                *selected = if rest.as_os_str().is_empty() {
                    to.clone()
                } else {
                    to.join(rest)
                };
            }
        }
        if changes.rescan {
            reload.extend(self.tree.loaded_directories());
            reload.extend(self.loads.keys().cloned());
        }
        reload.extend(
            changes
                .paths
                .iter()
                .filter_map(|path| path.parent())
                .filter(|directory| {
                    self.tree.is_loaded(directory) || self.loads.contains_key(*directory)
                })
                .map(Path::to_owned),
        );
        reload.sort();
        reload.dedup();
        for directory in reload {
            self.load(directory, cx);
        }
    }

    fn load(&mut self, directory: PathBuf, cx: &mut Context<Self>) {
        let load = self.begin_load(&directory);
        let workspace = self.workspace.clone();
        cx.spawn(async move |this, cx| {
            let target = directory.clone();
            let result = cx
                .background_spawn(async move { workspace.list(&target) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.finish_load(&directory, load, result, cx);
            });
        })
        .detach();
    }

    fn begin_load(&mut self, directory: &Path) -> u64 {
        self.last_load += 1;
        self.loads.insert(directory.to_owned(), self.last_load);
        self.last_load
    }

    fn finish_load(
        &mut self,
        directory: &Path,
        load: u64,
        result: tenon_core::Result<Vec<Entry>>,
        cx: &mut Context<Self>,
    ) {
        if self.loads.get(directory) != Some(&load) {
            return;
        }
        self.loads.remove(directory);
        match result {
            Ok(entries) => self.tree.set_listing(directory, entries),
            Err(error) => {
                self.tree.remove_directory(directory);
                // 目录在读取前被删除属于正常的外部变化。
                if directory == self.tree.root() || directory.exists() {
                    cx.emit(FileTreeEvent::Failed(error.to_string().into()));
                }
            }
        }
        cx.notify();
    }

    fn activate(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(row) = self.tree.rows().get(index).cloned() else {
            return;
        };
        self.selected = Some(row.entry.path.clone());
        if row.entry.kind == EntryKind::Directory {
            self.set_expanded(&row, !row.expanded, cx);
        } else {
            cx.emit(FileTreeEvent::Open(row.entry));
        }
        cx.notify();
    }

    fn set_expanded(&mut self, row: &Row, expanded: bool, cx: &mut Context<Self>) {
        let path = &row.entry.path;
        if !expanded {
            self.tree.collapse(path);
        } else if self.tree.expand(path) {
            self.load(path.clone(), cx);
        }
        cx.notify();
    }

    fn selected_index(&self) -> Option<usize> {
        self.tree.index_of(self.selected.as_deref()?)
    }

    fn move_selection(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(row) = self.tree.rows().get(index) {
            self.selected = Some(row.entry.path.clone());
            self.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
            cx.notify();
        }
    }

    fn select_previous(&mut self, _: &SelectPrevious, _: &mut Window, cx: &mut Context<Self>) {
        let index = self.selected_index().unwrap_or(1);
        self.move_selection(index.saturating_sub(1), cx);
    }

    fn select_next(&mut self, _: &SelectNext, _: &mut Window, cx: &mut Context<Self>) {
        self.move_selection(self.selected_index().map_or(0, |index| index + 1), cx);
    }

    fn expand(&mut self, _: &Expand, _: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.selected_index() else {
            return;
        };
        let row = self.tree.rows()[index].clone();
        if row.expanded {
            self.move_selection(index + 1, cx);
        } else if row.entry.kind == EntryKind::Directory {
            self.set_expanded(&row, true, cx);
        }
    }

    fn collapse(&mut self, _: &Collapse, _: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.selected_index() else {
            return;
        };
        let row = self.tree.rows()[index].clone();
        if row.expanded {
            self.set_expanded(&row, false, cx);
        } else if let Some(parent) = row
            .entry
            .path
            .parent()
            .and_then(|parent| self.tree.index_of(parent))
        {
            self.move_selection(parent, cx);
        }
    }

    fn open(&mut self, _: &Open, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(index) = self.selected_index() {
            self.activate(index, cx);
        }
    }

    fn render_row(&self, index: usize, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let row = &self.tree.rows()[index];
        let theme = cx.theme();
        let selected = self.selected.as_ref() == Some(&row.entry.path);
        let is_dir = row.entry.kind == EntryKind::Directory;
        let icon = match row.entry.kind {
            EntryKind::Directory if row.expanded => IconName::FolderOpen,
            EntryKind::Directory => IconName::Folder,
            EntryKind::Markdown => IconName::FileText,
            EntryKind::File => IconName::File,
            EntryKind::Link => IconName::ExternalLink,
        };
        let muted = matches!(row.entry.kind, EntryKind::File | EntryKind::Link);
        let icon_color = if selected && row.entry.kind == EntryKind::Markdown {
            theme.primary
        } else {
            theme.muted_foreground
        };
        let chevron: AnyElement = if is_dir {
            Icon::new(if row.expanded {
                IconName::ChevronDown
            } else {
                IconName::ChevronRight
            })
            .with_size(px(12.))
            .flex_none()
            .text_color(theme.muted_foreground)
            .into_any_element()
        } else {
            div().w(px(12.)).flex_none().into_any_element()
        };
        let palette = cx.global::<crate::theme::WorkbenchColors>();
        let guide_color = palette.subtle;
        let guides = (0..row.depth).map(|level| {
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left(INDENT * level as f32 + px(18.))
                .w(px(1.))
                .bg(guide_color)
        });
        h_flex()
            .id(index)
            .relative()
            .w_full()
            .h(ROW_HEIGHT)
            .flex_none()
            .pl(INDENT * row.depth as f32 + px(8.))
            .pr_2()
            .text_size(px(13.))
            .line_height(px(20.))
            .text_color(theme.sidebar_foreground)
            .rounded(px(4.))
            .when(muted, |this| this.text_color(theme.muted_foreground))
            .map(|this| {
                if selected {
                    this.bg(theme.selection)
                        .hover(|s| s.bg(palette.selected_hover))
                        .active(|s| s.bg(palette.selected_pressed))
                        .text_color(theme.foreground)
                        .font_weight(FontWeight::MEDIUM)
                } else {
                    this.hover(|s| s.bg(theme.list_hover).text_color(theme.foreground))
                        .active(|s| s.bg(theme.secondary_active))
                }
            })
            .children(guides)
            .when(selected, |this| {
                this.child(
                    div()
                        .absolute()
                        .left_0()
                        .top(px(6.))
                        .bottom(px(6.))
                        .w(px(2.))
                        .rounded_full()
                        .bg(theme.primary),
                )
            })
            .child(
                div()
                    .w(px(20.))
                    .flex_none()
                    .flex()
                    .justify_center()
                    .child(chevron),
            )
            .child(
                Icon::new(icon)
                    .with_size(px(16.))
                    .mr(px(8.))
                    .flex_none()
                    .text_color(icon_color),
            )
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .child(SharedString::from(row.entry.name.clone())),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                window.focus(&this.focus, cx);
                this.activate(index, cx);
            }))
    }
}

impl Focusable for FileTreeView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for FileTreeView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .bg(cx.theme().sidebar)
            .track_focus(&self.focus)
            .focus_visible(|s| s.border_color(cx.theme().ring))
            .border_1()
            .border_color(transparent_black())
            .key_context(CONTEXT)
            .on_action(cx.listener(Self::select_previous))
            .on_action(cx.listener(Self::select_next))
            .on_action(cx.listener(Self::expand))
            .on_action(cx.listener(Self::collapse))
            .on_action(cx.listener(Self::open))
            .child(
                uniform_list(
                    "file-tree",
                    self.tree.rows().len(),
                    cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                        range
                            .map(|index| this.render_row(index, cx))
                            .collect::<Vec<_>>()
                    }),
                )
                .track_scroll(&self.scroll)
                .size_full()
                .px(px(3.)),
            )
    }
}
