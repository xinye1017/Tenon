//! 快速跳转文件与运行命令（Ctrl+P / Ctrl+K）。

use std::sync::Arc;

use gpui_kit::*;
use tenon_core::finder::{self, File};
use tenon_ui::{
    quick_open::{Command, QuickOpen, QuickOpenEvent},
    reader,
};

use super::{
    GoBack, GoForward, OpenFolder, Tenon, ToggleAssistant, ToggleFocusedReading, ToggleTree,
};

const TOP: Pixels = px(24.);

actions!(
    tenon,
    [
        JumpToFile,
        RunCommand,
        ShowHome,
        TogglePlayground,
        ToggleOrganizer
    ]
);

#[derive(Default)]
pub(super) struct Jump {
    view: Option<(Entity<QuickOpen>, Subscription)>,
    return_focus: Option<FocusHandle>,
    _scan: Option<Task<()>>,
}

impl Tenon {
    pub(super) fn open_jump(
        &mut self,
        commands: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((view, _)) = &self.jump.view {
            return view.update(cx, |view, cx| view.show(commands, window, cx));
        }
        let files = match &self.session {
            Some(session) => session.files.clone(),
            None => Some(Arc::default()),
        };
        let recent = self
            .settings
            .recent_files
            .iter()
            .map(|file| file.workspace.join(&file.path))
            .filter(|path| !self.is_showing(path))
            .collect();
        let list = self.commands();
        self.jump.return_focus = window.focused(cx);
        let view = cx.new(|cx| QuickOpen::new(files, recent, list, window, cx));
        view.update(cx, |view, cx| view.show(commands, window, cx));
        let subscription = cx.subscribe_in(&view, window, |this, _, event, window, cx| {
            if matches!(event, QuickOpenEvent::Open { .. }) {
                // 原来的阅读器会被替换，焦点还给它会让快捷键失效。
                this.jump.return_focus = None;
            }
            this.close_jump(window, cx);
            match event {
                QuickOpenEvent::Open { path, new_tab } => {
                    if *new_tab {
                        this.add_tab(cx);
                    }
                    this.navigate(path.clone(), None, cx);
                }
                QuickOpenEvent::Run(action) => window.dispatch_action(action.boxed_clone(), cx),
            }
        });
        self.jump.view = Some((view, subscription));
        self.scan_files(cx);
        cx.notify();
    }

    /// 先用上次的列表，后台重新列出后替换。
    pub(super) fn scan_files(&mut self, cx: &mut Context<Self>) {
        let Some(session) = &self.session else {
            return;
        };
        let workspace = session.workspace.clone();
        let root = workspace.root().to_owned();
        self.jump._scan = Some(cx.spawn(async move |this, cx| {
            let files: Arc<Vec<File>> = cx
                .background_spawn(async move { Arc::new(finder::scan(&workspace)) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Some(session) = &mut this.session
                    && session.workspace.root() == root
                {
                    session.files = Some(files.clone());
                    if let Some((view, _)) = &this.jump.view {
                        view.update(cx, |view, cx| view.set_files(files, cx));
                    }
                }
            });
        }));
    }

    /// 返回是否关闭了浮层。
    pub(super) fn close_jump(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.jump.view.take().is_none() {
            return false;
        }
        let focus = self.jump.return_focus.take();
        window.focus(&focus.unwrap_or_else(|| self.focus.clone()), cx);
        cx.notify();
        true
    }

    fn commands(&self) -> Vec<Command> {
        let command =
            |name: &'static str, shortcut: &'static str, action: Box<dyn Action>| Command {
                name: name.into(),
                shortcut: shortcut.into(),
                action,
            };
        let mut commands = vec![
            command("打开文件夹…", "Ctrl+O", Box::new(OpenFolder)),
            command("试验区", "", Box::new(TogglePlayground)),
        ];
        if self.session.is_some() {
            commands.extend([
                command("主页", "", Box::new(ShowHome)),
                command("整理", "", Box::new(ToggleOrganizer)),
            ]);
        }
        if self.session.is_some() && !self.on_home() {
            commands.extend([
                command("显示或隐藏文件树", "Ctrl+B", Box::new(ToggleTree)),
                command("显示或隐藏 AI 侧栏", "Ctrl+J", Box::new(ToggleAssistant)),
                command("后退", "Alt+←", Box::new(GoBack)),
                command("前进", "Alt+→", Box::new(GoForward)),
            ]);
        }
        if self.reader().is_some() && !self.on_home() && !self.playground_visible {
            commands.extend([
                command("专注阅读", "F11", Box::new(ToggleFocusedReading)),
                command("在文档中查找", "Ctrl+F", Box::new(reader::Find)),
                command(
                    "固定或收起目录",
                    "Ctrl+Shift+O",
                    Box::new(reader::ToggleOutline),
                ),
                command(
                    "复制 Markdown",
                    "Ctrl+Shift+C",
                    Box::new(reader::CopyMarkdown),
                ),
                command("询问 AI", "Ctrl+L", Box::new(reader::AskAi)),
            ]);
        }
        commands
    }

    pub(super) fn render_jump(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let (view, _) = self.jump.view.as_ref()?;
        Some(
            div()
                .id("jump-backdrop")
                .absolute()
                .inset_0()
                .occlude()
                .on_click(cx.listener(|this, _, window, cx| {
                    this.close_jump(window, cx);
                }))
                .child(
                    div()
                        .flex()
                        .justify_center()
                        .px_4()
                        .pt(TOP)
                        .child(div().id("jump").occlude().child(view.clone())),
                ),
        )
    }
}
