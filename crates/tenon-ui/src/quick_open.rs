//! 跳转文件与运行命令的浮层。输入以 `>` 开头时列出命令。

use std::{path::PathBuf, sync::Arc};

use gpui_kit::{
    component::{
        ActiveTheme as _, h_flex,
        input::{Input, InputEvent, InputState},
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use tenon_core::finder::{self, File};

const CONTEXT: &str = "QuickOpen";
const WIDTH: Pixels = px(560.);
const ROW_HEIGHT: Pixels = px(32.);
const MAX_ROWS: usize = 50;
const VISIBLE_ROWS: usize = 10;

actions!(quick_open, [Previous, Next, OpenInNewTab]);

pub fn init(cx: &mut App) {
    // 输入框自己也绑定了方向键，需要指明在这里优先。
    let context = Some("QuickOpen > Input");
    cx.bind_keys([
        KeyBinding::new("up", Previous, context),
        KeyBinding::new("down", Next, context),
        KeyBinding::new("ctrl-enter", OpenInNewTab, context),
    ]);
}

pub struct Command {
    pub name: SharedString,
    pub shortcut: SharedString,
    pub action: Box<dyn Action>,
}

pub enum QuickOpenEvent {
    Open { path: PathBuf, new_tab: bool },
    Run(Box<dyn Action>),
}

pub struct QuickOpen {
    input: Entity<InputState>,
    /// 首次扫描完成之前为 `None`。
    files: Option<Arc<Vec<File>>>,
    recent: Vec<PathBuf>,
    commands: Vec<Command>,
    /// `files` 或 `commands` 中的位置，由输入是否以 `>` 开头决定。
    found: Vec<usize>,
    selected: usize,
    scroll: UniformListScrollHandle,
    _subscription: Subscription,
}

impl EventEmitter<QuickOpenEvent> for QuickOpen {}

impl QuickOpen {
    pub fn new(
        files: Option<Arc<Vec<File>>>,
        recent: Vec<PathBuf>,
        commands: Vec<Command>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| {
            InputState::new(window, cx).placeholder("输入文件名或路径；以 > 开头运行命令")
        });
        let subscription = cx.subscribe_in(&input, window, |this, _, event, _, cx| match event {
            InputEvent::Change => {
                this.selected = 0;
                this.search(cx);
            }
            InputEvent::PressEnter { .. } => this.confirm(this.selected, false, cx),
            _ => {}
        });
        let mut this = Self {
            input,
            files,
            recent,
            commands,
            found: Vec::new(),
            selected: 0,
            scroll: UniformListScrollHandle::new(),
            _subscription: subscription,
        };
        this.search(cx);
        this
    }

    /// 切换到命令或文件，并把焦点放到输入框。
    pub fn show(&mut self, commands: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| {
            input.set_value(if commands { ">" } else { "" }, window, cx);
            input.focus(window, cx);
        });
        self.selected = 0;
        self.search(cx);
    }

    pub fn set_files(&mut self, files: Arc<Vec<File>>, cx: &mut Context<Self>) {
        let selected = self.file(self.selected, cx).map(|file| file.path.clone());
        self.files = Some(files);
        self.search(cx);
        // 后台扫描完成时不改变用户已选中的文件。
        if let Some(path) = selected {
            let index = (0..self.found.len())
                .find(|index| self.file(*index, cx).is_some_and(|file| file.path == path));
            self.selected = index.unwrap_or(0);
        }
        cx.notify();
    }

    fn command_query(&self, cx: &App) -> Option<String> {
        let value = self.input.read(cx).value();
        value
            .strip_prefix('>')
            .map(|query| query.trim().to_lowercase())
    }

    fn file(&self, index: usize, cx: &App) -> Option<&File> {
        if self.command_query(cx).is_some() {
            return None;
        }
        self.files.as_ref()?.get(*self.found.get(index)?)
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        self.found = match self.command_query(cx) {
            Some(query) => (0..self.commands.len())
                .filter(|index| self.commands[*index].name.to_lowercase().contains(&query))
                .collect(),
            None => {
                let query = self.input.read(cx).value();
                self.files.as_ref().map_or(Vec::new(), |files| {
                    finder::search(files, &query, &self.recent, MAX_ROWS)
                })
            }
        };
        self.selected = self.selected.min(self.found.len().saturating_sub(1));
        self.scroll
            .scroll_to_item(self.selected, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn step(&mut self, offset: isize, cx: &mut Context<Self>) {
        let count = self.found.len();
        if count > 0 {
            let index = self.selected as isize + offset;
            self.selected = index.rem_euclid(count as isize) as usize;
            self.scroll
                .scroll_to_item(self.selected, ScrollStrategy::Nearest);
            cx.notify();
        }
    }

    fn confirm(&mut self, index: usize, new_tab: bool, cx: &mut Context<Self>) {
        if let Some(file) = self.file(index, cx) {
            let path = file.path.clone();
            cx.emit(QuickOpenEvent::Open { path, new_tab });
        } else if self.command_query(cx).is_some()
            && let Some(command) = self.found.get(index).map(|index| &self.commands[*index])
        {
            cx.emit(QuickOpenEvent::Run(command.action.boxed_clone()));
        }
    }

    fn render_row(&self, index: usize, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let (name, detail) = match self.file(index, cx) {
            Some(file) => {
                let (folder, name) = file
                    .relative
                    .rsplit_once('/')
                    .unwrap_or(("", &file.relative));
                (name.to_owned().into(), folder.to_owned().into())
            }
            None => {
                let command = &self.commands[self.found[index]];
                (command.name.clone(), command.shortcut.clone())
            }
        };
        h_flex()
            .id(index)
            .w_full()
            .h(ROW_HEIGHT)
            .flex_none()
            .px_3()
            .gap_3()
            .justify_between()
            .rounded(theme.radius)
            .text_sm()
            .map(|this| {
                if index == self.selected {
                    this.bg(theme.selection)
                } else {
                    this.hover(|style| style.bg(theme.foreground.opacity(0.06)))
                }
            })
            .child(div().min_w_0().truncate().child(name))
            .child(
                div()
                    .min_w_0()
                    .max_w(relative(0.5))
                    .truncate()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(detail),
            )
            .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                this.confirm(index, event.modifiers().control, cx);
            }))
    }
}

impl Focusable for QuickOpen {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.input.focus_handle(cx)
    }
}

impl Render for QuickOpen {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let rows = self.found.len();
        let scanning = self.files.is_none() && self.command_query(cx).is_none();
        let empty = if scanning {
            "正在读取文件列表…"
        } else {
            "没有匹配的结果"
        };
        v_flex()
            .debug_selector(|| "quick-open".into())
            .key_context(CONTEXT)
            .on_action(cx.listener(|this, _: &Previous, _, cx| this.step(-1, cx)))
            .on_action(cx.listener(|this, _: &Next, _, cx| this.step(1, cx)))
            .on_action(cx.listener(|this, _: &OpenInNewTab, _, cx| {
                this.confirm(this.selected, true, cx);
            }))
            .w(WIDTH)
            .max_w_full()
            .p_2()
            .gap_2()
            .bg(theme.popover)
            .border_1()
            .border_color(theme.border)
            .shadow_lg()
            .rounded(px(10.))
            .child(Input::new(&self.input))
            .when(rows == 0, |this| {
                this.child(
                    div()
                        .px_3()
                        .py_2()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(empty),
                )
            })
            .when(rows > 0, |this| {
                this.child(
                    uniform_list(
                        "quick-open-rows",
                        rows,
                        cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                            range
                                .map(|index| this.render_row(index, cx))
                                .collect::<Vec<_>>()
                        }),
                    )
                    .track_scroll(&self.scroll)
                    .h(ROW_HEIGHT * rows.min(VISIBLE_ROWS) as f32),
                )
            })
    }
}
