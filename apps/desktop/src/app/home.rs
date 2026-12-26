//! 主页：收件箱、最近的工作区与阅读记录。

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use gpui_kit::{
    assets::IconName as LucideName,
    component::{
        ActiveTheme as _, Icon, IconName, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        menu::{DropdownMenu as _, PopupMenuItem},
        scroll::ScrollableElement as _,
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use tenon_core::{
    inbox,
    settings::{HomeModule, RecentFile, Settings},
};

use super::{OpenFolder, Tenon, captures::CaptureClipboard};

/// 主页内容的最大宽度。
const WIDTH: Pixels = px(840.);
/// 连续打开多篇文档时合并写入设置。
const SAVE_DELAY: Duration = Duration::from_millis(500);

/// 主页的显示状态与后台检查的结果。
#[derive(Default)]
pub(super) struct Home {
    /// 用户从工作区回到主页。没有工作区时总是显示主页。
    pub visible: bool,
    inbox_error: Option<SharedString>,
    missing: HashSet<PathBuf>,
    _check: Option<Task<()>>,
    _save: Option<Task<()>>,
}

impl Tenon {
    pub(super) fn on_home(&self) -> bool {
        (self.home.visible || self.session.is_none()) && !self.playground_visible
    }

    pub(super) fn show_home(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_place(cx);
        self.layout.close_cover();
        self.layout.focused_reading = false;
        self.playground_visible = false;
        self.choices = None;
        self.home.visible = true;
        window.focus(&self.focus, cx);
        self.check_home(cx);
        cx.notify();
    }

    /// 回到工作区中原来的页面。
    pub(super) fn leave_home(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.home.visible = false;
        window.focus(&self.reading_focus(cx), cx);
        cx.notify();
    }

    /// 在后台检查记录中的路径；网络磁盘可能很慢。
    pub(super) fn check_home(&mut self, cx: &mut Context<Self>) {
        self.refresh_inbox_suggestions(cx);
        let inbox = self.settings.inbox.clone();
        let paths: Vec<_> = self
            .settings
            .recent_workspaces
            .iter()
            .cloned()
            .chain(self.settings.recent_files.iter().map(RecentFile::absolute))
            .collect();
        self.home._check = Some(cx.spawn(async move |this, cx| {
            let (error, missing) = cx
                .background_spawn(async move {
                    let error = inbox.and_then(|inbox| inbox::check(&inbox).err());
                    let missing = paths.into_iter().filter(|path| !path.exists()).collect();
                    (error, missing)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.home.inbox_error = error.map(|error| error.to_string().into());
                this.home.missing = missing;
                cx.notify();
            });
        }));
    }

    pub(super) fn record_reading(&mut self, path: &Path, cx: &mut Context<Self>) {
        let Some(session) = &self.session else { return };
        let root = session.workspace.root();
        let Ok(relative) = path.strip_prefix(root) else {
            return;
        };
        self.settings.add_recent_file(RecentFile {
            workspace: root.to_owned(),
            path: relative.to_owned(),
            opened: now(),
        });
        self.home._save = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SAVE_DELAY).await;
            let _ = this.update(cx, |this, cx| this.save_settings(cx));
        }));
    }

    pub(super) fn choose_inbox(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let selection = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("选择收件箱".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(result) = selection.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| match result {
                Ok(Some(paths)) => {
                    if let Some(path) = paths.into_iter().next() {
                        this.set_inbox(path, cx);
                    }
                }
                Ok(None) => {}
                Err(error) => this.show_notice(format!("无法打开文件夹选择框：{error}"), cx),
            });
        })
        .detach();
    }

    pub(super) fn set_inbox(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if let Err(error) = inbox::check(&path) {
            return self.show_notice(error.to_string(), cx);
        }
        self.settings.inbox = Some(path);
        self.save_settings(cx);
        self.check_home(cx);
        self.resume_capture(cx);
        cx.notify();
    }

    fn open_recent_file(&mut self, file: &RecentFile, window: &mut Window, cx: &mut Context<Self>) {
        let is_open = self
            .session
            .as_ref()
            .is_some_and(|session| session.workspace.root() == file.workspace);
        if !is_open {
            self.open_workspace(&file.workspace, window, cx);
        }
        // 打开失败时已有提示，原来的工作区不变。
        if self
            .session
            .as_ref()
            .is_some_and(|session| session.workspace.root() == file.workspace)
        {
            self.navigate(file.absolute(), None, cx);
        }
    }

    fn edit_recent(&mut self, cx: &mut Context<Self>, edit: impl FnOnce(&mut Settings)) {
        edit(&mut self.settings);
        self.save_settings(cx);
        cx.notify();
    }

    pub(super) fn render_home(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let modules = self.settings.home_modules.clone();
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        div()
            .id("home")
            .debug_selector(|| "home".into())
            .size_full()
            .overflow_y_scrollbar()
            .child(
                v_flex()
                    .mx_auto()
                    .w_full()
                    .max_w(WIDTH)
                    .px_6()
                    .py_10()
                    .gap_8()
                    .child(
                        h_flex()
                            .justify_between()
                            .items_end()
                            .gap_4()
                            .child(
                                v_flex()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_2xl()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child("Tenon · 榫"),
                                    )
                                    .child(
                                        div()
                                            .text_color(muted)
                                            .child("普通文件，保存在本机。已有的文件不会被修改。"),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .flex_none()
                                    .map(|this| {
                                        #[cfg(windows)]
                                        let this = this.child(self.background_menu(cx));
                                        this
                                    })
                                    .child(self.home_menu(cx)),
                            ),
                    )
                    .child(self.render_inbox(cx))
                    .child(capture_card(cx))
                    .child(
                        h_flex()
                            .flex_wrap()
                            .gap_2()
                            .children(self.return_button(cx))
                            .child(
                                Button::new("home-open")
                                    .outline()
                                    .icon(IconName::FolderOpen)
                                    .label("打开文件夹")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.prompt_for_folder(&OpenFolder, window, cx);
                                    })),
                            )
                            .child(
                                Button::new("home-playground")
                                    .outline()
                                    .label("试验区")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_playground(None, window, cx);
                                    })),
                            ),
                    )
                    .children(modules.into_iter().filter_map(|module| match module {
                        HomeModule::Captures => self.render_jobs(cx),
                        HomeModule::Workspaces => self.render_workspaces(cx),
                        HomeModule::Files => self.render_files(cx),
                    })),
            )
    }

    fn return_button(&self, cx: &mut Context<Self>) -> Option<Button> {
        let session = self.session.as_ref()?;
        let name = match &session.document {
            Some(document) => document.path.file_name()?.to_string_lossy().into_owned(),
            None => session.workspace.name(),
        };
        Some(
            Button::new("home-return")
                .debug_selector(|| "home-return".into())
                .outline()
                .icon(IconName::ArrowLeft)
                .max_w(px(360.))
                .label(format!("返回 {name}"))
                .tooltip("Esc")
                .on_click(cx.listener(|this, _, window, cx| this.leave_home(window, cx))),
        )
    }

    fn render_inbox(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let inbox = self.settings.inbox.clone();
        let error = self.home.inbox_error.clone();
        let (text, color): (SharedString, _) = match (&inbox, error) {
            (None, _) => (
                "收藏的内容会作为普通文件新建在收件箱中。选定之前，Tenon 不写入任何位置。".into(),
                theme.muted_foreground,
            ),
            (Some(_), Some(error)) => (error, theme.danger),
            (Some(path), None) => (path.display().to_string().into(), theme.muted_foreground),
        };
        h_flex()
            .debug_selector(|| "inbox".into())
            .gap_4()
            .p_4()
            .rounded(theme.radius)
            .border_1()
            .border_color(theme.border)
            .bg(theme.title_bar)
            .child(Icon::new(LucideName::Inbox).text_color(theme.muted_foreground))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(div().font_weight(FontWeight::MEDIUM).child("收件箱"))
                    .child(div().text_sm().text_color(color).child(text)),
            )
            .map(|this| match inbox {
                None => this.child(
                    Button::new("choose-inbox")
                        .primary()
                        .label("选择收件箱…")
                        .on_click(cx.listener(|this, _, window, cx| this.choose_inbox(window, cx))),
                ),
                Some(path) => this
                    .child(
                        Button::new("open-inbox")
                            .ghost()
                            .label("打开")
                            .tooltip("作为工作区打开")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_workspace(&path, window, cx);
                            })),
                    )
                    .child(Button::new("change-inbox").ghost().label("更换…").on_click(
                        cx.listener(|this, _, window, cx| this.choose_inbox(window, cx)),
                    )),
            })
    }

    fn render_workspaces(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.settings.recent_workspaces.is_empty() {
            return None;
        }
        let theme = cx.theme();
        let (border, muted, hover) = (theme.border, theme.muted_foreground, theme.list_hover);
        let radius = theme.radius;
        let paths = self.settings.recent_workspaces.iter().enumerate();
        let cards = paths
            .map(|(index, path)| {
                let missing = self.home.missing.contains(path);
                let location = path.display().to_string();
                let name = path
                    .file_name()
                    .map_or(location.clone(), |name| name.to_string_lossy().into_owned());
                let (target, removed) = (path.clone(), path.clone());
                h_flex()
                    .id(("workspace", index))
                    .debug_selector(move || format!("workspace-{index}"))
                    .w(px(256.))
                    .p_3()
                    .gap_2()
                    .items_start()
                    .rounded(radius)
                    .border_1()
                    .border_color(border)
                    .when(missing, |this| this.text_color(muted))
                    .when(!missing, |this| {
                        this.hover(|this| this.bg(hover)).on_click(cx.listener(
                            move |this, _, window, cx| this.open_workspace(&target, window, cx),
                        ))
                    })
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(div().truncate().child(name))
                            .child(div().truncate().text_xs().text_color(muted).child(
                                if missing {
                                    "路径不存在".into()
                                } else {
                                    location
                                },
                            )),
                    )
                    .child(
                        remove_button(("remove-workspace", index)).on_click(cx.listener(
                            move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.edit_recent(cx, |settings| {
                                    settings.recent_workspaces.retain(|path| *path != removed);
                                });
                            },
                        )),
                    )
            })
            .collect::<Vec<_>>();
        let clear = Button::new("clear-workspaces").on_click(cx.listener(|this, _, _, cx| {
            this.edit_recent(cx, |settings| settings.recent_workspaces.clear());
        }));
        let cards = h_flex().flex_wrap().gap_3().children(cards);
        Some(section("最近工作区", clear, cards, cx).into_any_element())
    }

    fn render_files(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.settings.recent_files.is_empty() {
            return None;
        }
        let theme = cx.theme();
        let (muted, hover, radius) = (theme.muted_foreground, theme.list_hover, theme.radius);
        let now = now();
        let files = self.settings.recent_files.iter().enumerate();
        let rows = files
            .map(|(index, file)| {
                let missing = self.home.missing.contains(&file.absolute());
                let name = file.path.file_name().unwrap_or_default().to_string_lossy();
                let folders = file.path.parent().into_iter().flat_map(Path::iter);
                let place = file.workspace.file_name().into_iter().chain(folders);
                let place = place.map(|part| part.to_string_lossy()).collect::<Vec<_>>();
                let place = if missing {
                    "文件不存在".into()
                } else {
                    place.join(" › ")
                };
                let (target, removed) = (file.clone(), file.clone());
                h_flex()
                    .id(("file", index))
                    .debug_selector(move || format!("file-{index}"))
                    .px_2()
                    .py_1()
                    .gap_4()
                    .rounded(radius)
                    .when(missing, |this| this.text_color(muted))
                    .when(!missing, |this| {
                        this.hover(|this| this.bg(hover)).on_click(cx.listener(
                            move |this, _, window, cx| this.open_recent_file(&target, window, cx),
                        ))
                    })
                    .child(div().flex_1().min_w_0().truncate().child(name.into_owned()))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_sm()
                            .text_color(muted)
                            .child(place),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_sm()
                            .text_color(muted)
                            .child(elapsed(now.saturating_sub(file.opened))),
                    )
                    .child(remove_button(("remove-file", index)).on_click(cx.listener(
                        move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.edit_recent(cx, |settings| {
                                settings.recent_files.retain(|file| *file != removed);
                            });
                        },
                    )))
            })
            .collect::<Vec<_>>();
        let clear = Button::new("clear-files").on_click(cx.listener(|this, _, _, cx| {
            this.edit_recent(cx, |settings| settings.recent_files.clear());
        }));
        Some(section("最近阅读", clear, v_flex().children(rows), cx).into_any_element())
    }

    /// 显示、隐藏与上移主页中的模块。
    fn home_menu(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let view = cx.weak_entity();
        let shown = self.settings.home_modules.clone();
        Button::new("home-modules")
            .ghost()
            .small()
            .label("调整主页")
            .dropdown_menu(move |mut menu, _, _| {
                let item = |label: String, edit: fn(&mut Settings, HomeModule), module| {
                    let view = view.clone();
                    PopupMenuItem::new(label).on_click(move |_, _, cx| {
                        let _ = view.update(cx, |this, cx| {
                            this.edit_recent(cx, |settings| edit(settings, module));
                        });
                    })
                };
                for module in HomeModule::ALL {
                    let label = format!("显示{}", module.name());
                    menu = menu.item(item(label, toggle, module).checked(shown.contains(&module)));
                }
                for (index, module) in shown.iter().enumerate().skip(1) {
                    if index == 1 {
                        menu = menu.separator();
                    }
                    menu = menu.item(item(format!("上移{}", module.name()), raise, *module));
                }
                menu
            })
    }
}

fn toggle(settings: &mut Settings, module: HomeModule) {
    let modules = &mut settings.home_modules;
    match modules.iter().position(|shown| *shown == module) {
        Some(index) => {
            modules.remove(index);
        }
        None => modules.push(module),
    }
}

fn raise(settings: &mut Settings, module: HomeModule) {
    let modules = &mut settings.home_modules;
    if let Some(index) = modules.iter().position(|shown| *shown == module)
        && index > 0
    {
        modules.swap(index, index - 1);
    }
}

pub(super) fn section(
    title: &'static str,
    clear: Button,
    content: impl IntoElement,
    cx: &App,
) -> Div {
    v_flex()
        .gap_2()
        .child(
            h_flex()
                .justify_between()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(title)
                .child(clear.ghost().xsmall().label("清空记录")),
        )
        .child(content)
}

fn remove_button(id: impl Into<ElementId>) -> Button {
    Button::new(id)
        .ghost()
        .xsmall()
        .icon(IconName::Close)
        .tooltip("从列表移除，不影响文件")
}

pub(super) fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs())
}

pub(super) fn elapsed(seconds: u64) -> String {
    match seconds {
        0..60 => "刚刚".into(),
        60..3600 => format!("{} 分钟前", seconds / 60),
        3600..86400 => format!("{} 小时前", seconds / 3600),
        _ => format!("{} 天前", seconds / 86400),
    }
}

fn capture_card(cx: &mut Context<Tenon>) -> impl IntoElement + use<> {
    let theme = cx.theme();
    v_flex()
        .items_center()
        .gap_3()
        .p_8()
        .rounded(theme.radius)
        .border_1()
        .border_dashed()
        .border_color(theme.border)
        .child("把文件、文件夹、文字或网址拖到窗口中的任意位置")
        .child(
            div()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child("保存的是副本，原文件不变。也可以按 Ctrl+V 粘贴。"),
        )
        .child(
            Button::new("capture-clipboard")
                .outline()
                .label("收藏剪贴板内容")
                .on_click(cx.listener(|this, _, window, cx| {
                    this.capture_clipboard(&CaptureClipboard, window, cx);
                })),
        )
}
