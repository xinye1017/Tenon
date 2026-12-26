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
use tenon_ui::surface::{self, Tone};

use super::{OpenFolder, Tenon, captures::CaptureClipboard};
use crate::assets;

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
    note: Option<Entity<tenon_ui::reader::Reader>>,
    note_error: Option<String>,
    reading: Option<Task<()>>,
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
        self.load_home_note(cx);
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

    fn load_home_note(&mut self, cx: &mut Context<Self>) {
        self.home.reading = None;
        self.home.note_error = None;
        let Some(path) = self.settings.home_note.clone() else {
            self.home.note = None;
            return;
        };
        let files = self.settings.recent_files.len();
        let spaces = self.settings.recent_workspaces.len();
        self.home.reading = Some(cx.spawn(async move |this, cx| {
            let doc = cx
                .background_spawn(async move {
                    let (_, source) = tenon_core::editor::Target::open(path.clone())?;
                    if source.len() > 512 * 1024 {
                        return Err("主页文档超过 512 KiB".to_owned());
                    }
                    let source = source
                        .replace("{{recent_count}}", &files.to_string())
                        .replace("{{workspace_count}}", &spaces.to_string());
                    let mut doc = tenon_core::markdown::Document::prepare(source, |_| {
                        Err("主页不读取外部资源")
                    });
                    doc.id.path = path;
                    Ok(doc)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                match doc {
                    Ok(doc) => {
                        let enabled = this.settings.interactive_blocks;
                        this.home.note = Some(cx.new(|cx| {
                            tenon_ui::reader::Reader::new(
                                doc,
                                tenon_ui::blocks::BlockRenderers::new(enabled),
                                cx,
                            )
                        }));
                    }
                    Err(e) => {
                        this.home.note = None;
                        this.home.note_error = Some(e);
                    }
                }
                cx.notify();
            });
        }));
    }

    fn select_home_note(&mut self, cx: &mut Context<Self>) {
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("选择主页 Markdown".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = picker.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                this.settings.home_note = paths.into_iter().next();
                this.save_settings(cx);
                this.load_home_note(cx);
                cx.notify();
            });
        })
        .detach();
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
        let (title_bar, border, foreground, muted, primary) = {
            let theme = cx.theme();
            (
                theme.title_bar,
                theme.border,
                theme.foreground,
                theme.muted_foreground,
                theme.primary,
            )
        };
        let has_workspace = self.session.is_some();
        let command_hint = if has_workspace {
            "搜索工作区文件或运行命令…"
        } else {
            "运行命令、打开文件夹或进入试验区…"
        };
        let command_bar = h_flex()
            .id("home-command-bar")
            .debug_selector(|| "home-command-bar".into())
            .w_full()
            .h(px(42.))
            .px_3p5()
            .gap_2p5()
            .items_center()
            .rounded(px(10.))
            .border_1()
            .border_color(border)
            .bg(cx.theme().background)
            .shadow_xs()
            .hover(|style| style.border_color(primary.opacity(0.5)))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_jump(!has_workspace, window, cx);
            }))
            .child(Icon::new(IconName::Search).small().text_color(muted))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_sm()
                    .text_color(muted)
                    .child(command_hint),
            )
            .when(has_workspace, |this| this.child(surface::kbd("Ctrl+P", cx)))
            .child(surface::kbd("Ctrl+K", cx));
        let quick_actions = h_flex()
            .flex_wrap()
            .justify_center()
            .pt_1()
            .gap_2()
            .child(
                Button::new("capture-clipboard")
                    .outline()
                    .label("收藏剪贴板内容")
                    .tooltip("Ctrl+V")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.capture_clipboard(&CaptureClipboard, window, cx);
                    })),
            )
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
            );
        let hero = h_flex()
            .justify_between()
            .items_center()
            .gap_4()
            .child(
                h_flex()
                    .gap_3p5()
                    .items_center()
                    .min_w_0()
                    .child(
                        div()
                            .size_10()
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(10.))
                            .border_1()
                            .border_color(border)
                            .bg(title_bar)
                            .shadow_xs()
                            .child(assets::brand_mark(px(22.), foreground)),
                    )
                    .child(
                        v_flex()
                            .gap_0p5()
                            .min_w_0()
                            .child(
                                div()
                                    .text_2xl()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(foreground)
                                    .child("Tenon · 榫"),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(muted)
                                    .child("本地 Markdown · 阅读默认只读，编辑后主动保存。"),
                            ),
                    ),
            )
            .child(
                h_flex()
                    .flex_none()
                    .gap_1()
                    .map(|this| {
                        #[cfg(windows)]
                        let this = this.child(self.background_menu(cx));
                        this
                    })
                    .child(self.home_menu(cx)),
            );
        let capture_hub = v_flex()
            .gap_3()
            .child(self.render_inbox(cx))
            .child(capture_card(quick_actions, cx));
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
                    .py_6()
                    .gap_4()
                    .child(hero)
                    .child(command_bar)
                    .children(
                        self.home
                            .note_error
                            .clone()
                            .map(|e| div().text_sm().child(e)),
                    )
                    .children(
                        self.home
                            .note
                            .clone()
                            .map(|note| div().w_full().h(px(360.)).overflow_hidden().child(note)),
                    )
                    .child(capture_hub)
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
        let inbox = self.settings.inbox.clone();
        let error = self.home.inbox_error.clone();
        let (title_bar, border, muted, mono, primary, danger, muted_bg) = {
            let theme = cx.theme();
            (
                theme.title_bar,
                theme.border,
                theme.muted_foreground,
                theme.mono_font_family.clone(),
                theme.primary,
                theme.danger,
                theme.muted,
            )
        };
        let (status_label, status_tone, icon_bg, icon_fg, text, text_color, is_path): (
            &'static str,
            Tone,
            Hsla,
            Hsla,
            SharedString,
            Hsla,
            bool,
        ) = match (&inbox, error) {
            (None, _) => (
                "未选定",
                Tone::Neutral,
                muted_bg,
                muted,
                "收藏的内容会作为普通文件新建在收件箱中。选定之前，Tenon 不写入任何位置。".into(),
                muted,
                false,
            ),
            (Some(_), Some(error)) => (
                "不可用",
                Tone::Danger,
                danger.opacity(0.12),
                danger,
                error,
                danger,
                false,
            ),
            (Some(path), None) => (
                "已就绪",
                Tone::Success,
                primary.opacity(0.12),
                primary,
                path.display().to_string().into(),
                muted,
                true,
            ),
        };
        h_flex()
            .debug_selector(|| "inbox".into())
            .gap_3p5()
            .px_4()
            .py_3p5()
            .items_center()
            .rounded(px(10.))
            .border_1()
            .border_color(border)
            .bg(title_bar.opacity(0.6))
            .child(
                div()
                    .size_9()
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(8.))
                    .bg(icon_bg)
                    .child(Icon::new(LucideName::Inbox).small().text_color(icon_fg)),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(div().font_weight(FontWeight::SEMIBOLD).child("收件箱"))
                            .child(surface::badge(status_label, status_tone, cx)),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_xs()
                            .text_color(text_color)
                            .when(is_path, |this| this.font_family(mono))
                            .child(text),
                    ),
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
                            .outline()
                            .small()
                            .label("打开")
                            .tooltip("作为工作区打开")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_workspace(&path, window, cx);
                            })),
                    )
                    .child(
                        Button::new("change-inbox")
                            .ghost()
                            .small()
                            .label("更换…")
                            .on_click(
                                cx.listener(|this, _, window, cx| this.choose_inbox(window, cx)),
                            ),
                    ),
            })
    }

    fn render_workspaces(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.settings.recent_workspaces.is_empty() {
            return None;
        }
        let count = self.settings.recent_workspaces.len();
        let (bg, border, title_bar, muted, primary, muted_bg, mono) = {
            let theme = cx.theme();
            (
                theme.background,
                theme.border,
                theme.title_bar,
                theme.muted_foreground,
                theme.primary,
                theme.muted,
                theme.mono_font_family.clone(),
            )
        };
        let paths = self.settings.recent_workspaces.iter().enumerate();
        let cards = paths
            .map(|(index, path)| {
                let missing = self.home.missing.contains(path);
                let location = path.display().to_string();
                let name = path
                    .file_name()
                    .map_or(location.clone(), |name| name.to_string_lossy().into_owned());
                let (target, removed) = (path.clone(), path.clone());
                let icon_bg = if missing {
                    muted_bg
                } else {
                    primary.opacity(0.1)
                };
                let icon_fg = if missing { muted } else { primary };
                h_flex()
                    .id(("workspace", index))
                    .debug_selector(move || format!("workspace-{index}"))
                    .w(px(252.))
                    .p_3p5()
                    .gap_3()
                    .items_start()
                    .rounded(px(10.))
                    .border_1()
                    .border_color(border)
                    .bg(bg)
                    .when(missing, |this| this.text_color(muted))
                    .when(!missing, |this| {
                        this.cursor_pointer()
                            .hover(|this| {
                                this.bg(title_bar.opacity(0.6))
                                    .border_color(primary.opacity(0.35))
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_workspace(&target, window, cx)
                            }))
                    })
                    .child(
                        div()
                            .size_8()
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(7.))
                            .bg(icon_bg)
                            .child(Icon::new(IconName::Folder).small().text_color(icon_fg)),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(
                                div()
                                    .truncate()
                                    .text_sm()
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(name),
                            )
                            .child(if missing {
                                surface::badge("路径不存在", Tone::Danger, cx)
                            } else {
                                div()
                                    .truncate()
                                    .text_xs()
                                    .font_family(mono.clone())
                                    .text_color(muted)
                                    .child(location)
                            }),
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
        Some(section_with_count("最近工作区", count, clear, cards, cx).into_any_element())
    }

    fn render_files(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.settings.recent_files.is_empty() {
            return None;
        }
        let count = self.settings.recent_files.len();
        let (muted, hover, border) = {
            let theme = cx.theme();
            (theme.muted_foreground, theme.list_hover, theme.border)
        };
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
                    .px_3()
                    .py_2p5()
                    .gap_3()
                    .items_center()
                    .when(index > 0, |this| this.border_t_1().border_color(border))
                    .when(missing, |this| this.text_color(muted))
                    .when(!missing, |this| {
                        this.cursor_pointer()
                            .hover(|this| this.bg(hover))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_recent_file(&target, window, cx)
                            }))
                    })
                    .child(
                        Icon::new(IconName::FileText)
                            .small()
                            .flex_none()
                            .text_color(muted),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_sm()
                            .font_weight(FontWeight::MEDIUM)
                            .child(name.into_owned()),
                    )
                    .child(if missing {
                        surface::badge("文件不存在", Tone::Danger, cx)
                    } else {
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_color(muted)
                            .child(place)
                    })
                    .child(
                        div()
                            .flex_none()
                            .text_xs()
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
        let card = surface::card(cx).overflow_hidden().children(rows);
        Some(section_with_count("最近阅读", count, clear, card, cx).into_any_element())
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
                let choose = view.clone();
                let reset = view.clone();
                menu = menu
                    .item(
                        PopupMenuItem::new("选择主页 Markdown…").on_click(move |_, _, cx| {
                            let _ = choose.update(cx, |this, cx| this.select_home_note(cx));
                        }),
                    )
                    .item(
                        PopupMenuItem::new("移除主页 Markdown").on_click(move |_, _, cx| {
                            let _ = reset.update(cx, |this, cx| {
                                this.settings.home_note = None;
                                this.load_home_note(cx);
                                this.save_settings(cx);
                                cx.notify();
                            });
                        }),
                    )
                    .separator();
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

pub(super) fn section_with_count(
    title: &'static str,
    count: usize,
    clear: Button,
    content: impl IntoElement,
    cx: &App,
) -> Div {
    v_flex()
        .gap_2p5()
        .child(
            h_flex()
                .justify_between()
                .items_center()
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(cx.theme().foreground)
                                .child(title),
                        )
                        .child(surface::count_pill(count, Tone::Neutral, cx)),
                )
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

fn capture_card<E: IntoElement>(actions: E, cx: &App) -> impl IntoElement + use<E> {
    let theme = cx.theme();
    let chips = ["Markdown", "图片", "PDF", "网页链接", "文本片段"]
        .into_iter()
        .map(|label| surface::badge(label, Tone::Neutral, cx));
    v_flex()
        .items_center()
        .gap_2p5()
        .px_6()
        .py_4()
        .rounded(px(12.))
        .border_1()
        .border_dashed()
        .border_color(theme.border)
        .bg(theme.title_bar.opacity(0.35))
        .child(
            div()
                .size_10()
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .bg(theme.background)
                .border_1()
                .border_color(theme.border)
                .child(Icon::new(LucideName::Download).text_color(theme.primary)),
        )
        .child(
            v_flex()
                .items_center()
                .gap_1()
                .child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.foreground)
                        .child("把文件、文件夹、文字或网址拖到窗口中的任意位置"),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child("保存的是副本，原文件不变。也可以按 Ctrl+V 粘贴。"),
                ),
        )
        .child(
            h_flex()
                .flex_wrap()
                .justify_center()
                .gap_1p5()
                .children(chips),
        )
        .child(actions)
}
