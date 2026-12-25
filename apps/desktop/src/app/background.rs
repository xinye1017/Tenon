//! 关闭窗口后留在托盘、全局快捷键与收藏小窗。默认都不启用。

use gpui_kit::{
    component::{
        ActiveTheme as _, IconName, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        menu::{DropdownMenu as _, PopupMenuItem},
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};

use super::{Tenon, captures::CaptureClipboard};
use crate::{
    exchange::{self, Drag},
    tray::{self, Event, HOTKEY_LABEL, Tray},
};

const SHELF_SIZE: Size<Pixels> = size(px(300.), px(170.));

pub(super) struct Background {
    window: AnyWindowHandle,
    tray: Option<Tray>,
    shelf: Option<AnyWindowHandle>,
    _events: Task<()>,
}

impl Background {
    pub fn new(window: &Window) -> Self {
        Self {
            window: window.window_handle(),
            tray: None,
            shelf: None,
            _events: Task::ready(()),
        }
    }
}

#[derive(Clone, Copy)]
enum Choice {
    Background,
    Hotkey,
    LaunchAtLogin,
}

impl Tenon {
    /// 按设置创建或移除托盘与快捷键。
    pub(super) fn apply_background(&mut self, cx: &mut Context<Self>) {
        // 另一个 Tenon 已经在使用时不重复占用；本窗口关闭后直接退出。
        if cfg!(test) || tray::is_running() {
            return;
        }
        if let Err(error) = self.update_tray(cx) {
            self.show_notice(format!("{error:#}"), cx);
        }
    }

    fn update_tray(&mut self, cx: &mut Context<Self>) -> anyhow::Result<()> {
        let (icon, hotkey) = (self.settings.background, self.settings.hotkey);
        if !icon && !hotkey {
            self.background.tray = None;
            self.background._events = Task::ready(());
            return Ok(());
        }
        if self.background.tray.is_none() {
            anyhow::ensure!(
                !tray::is_running(),
                "另一个 Tenon 窗口已在使用托盘或快捷键，请在那个窗口中设置"
            );
            let (tray, events) = Tray::new()?;
            self.background.tray = Some(tray);
            self.background._events = cx.spawn(async move |this, cx| {
                while let Ok(event) = events.recv().await {
                    if this
                        .update(cx, |this, cx| this.handle_tray(event, cx))
                        .is_err()
                    {
                        return;
                    }
                }
            });
        }
        if let Some(tray) = &mut self.background.tray {
            tray.show_icon(icon)?;
            tray.set_hotkey(hotkey)?;
        }
        Ok(())
    }

    fn handle_tray(&mut self, event: Event, cx: &mut Context<Self>) {
        match event {
            Event::Show => self.show_window(cx),
            Event::Shelf => self.toggle_shelf(cx),
            Event::Quit if self.can_quit(cx) => {
                // 退出时不会销毁视图，先移除图标与快捷键。
                self.background.tray = None;
                cx.quit();
            }
            // 试验区的草稿需要用户确认。
            Event::Quit => self.show_window(cx),
        }
    }

    fn show_window(&self, cx: &mut Context<Self>) {
        let window = self.background.window;
        cx.defer(move |cx| {
            let _ = window.update(cx, |_, window, _| {
                tray::set_shown(window, true);
                window.activate_window();
            });
        });
    }

    /// 启动时隐藏了窗口、却没有托盘图标时，把窗口显示出来。
    pub(crate) fn stay_reachable(&self, cx: &mut Context<Self>) {
        if !self.settings.background || self.background.tray.is_none() {
            self.show_window(cx);
        }
    }

    /// 关闭窗口时：留在托盘则隐藏并返回 `false`，否则退出。
    pub(super) fn close_window(&mut self, window: &Window, cx: &mut Context<Self>) -> bool {
        if self.settings.background && self.background.tray.is_some() {
            tray::set_shown(window, false);
            return false;
        }
        let quit = self.can_quit(cx);
        if quit {
            self.background.tray = None;
            cx.quit();
        }
        quit
    }

    pub(super) fn toggle_shelf(&mut self, cx: &mut Context<Self>) {
        if let Some(shelf) = self.background.shelf.take()
            && shelf
                .update(cx, |_, window, _| window.remove_window())
                .is_ok()
        {
            return;
        }
        let app = cx.entity();
        let bounds = cx.primary_display().map(|display| {
            let area = display.visible_bounds();
            let margin = px(16.);
            let origin =
                area.bottom_right() - point(SHELF_SIZE.width + margin, SHELF_SIZE.height + margin);
            Bounds::new(origin, SHELF_SIZE)
        });
        let options = WindowOptions {
            window_bounds: bounds.map(WindowBounds::Windowed),
            titlebar: None,
            focus: false,
            kind: WindowKind::PopUp,
            is_resizable: false,
            is_minimizable: false,
            ..Default::default()
        };
        // 等本次更新结束后再创建窗口：小窗绘制时要读取 `Tenon`。
        cx.spawn(async move |this, cx| {
            let opened = cx.update(|cx| {
                gpui_kit::open_window(options, cx, |window, cx| {
                    cx.new(|cx| Shelf::new(app, window, cx))
                })
            });
            let opened = opened.await;
            let _ = this.update(cx, |this, cx| match opened {
                Ok((shelf, _)) => {
                    // 连按快捷键时可能已经打开了另一个。
                    if let Some(other) = this.background.shelf.replace(shelf) {
                        let _ = other.update(cx, |_, window, _| window.remove_window());
                    }
                }
                Err(error) => this.show_notice(format!("无法打开收藏小窗：{error}"), cx),
            });
        })
        .detach();
    }

    fn choose(&mut self, choice: Choice, cx: &mut Context<Self>) {
        let previous = (self.settings.background, self.settings.hotkey);
        match choice {
            Choice::Background => self.settings.background = !self.settings.background,
            Choice::Hotkey => self.settings.hotkey = !self.settings.hotkey,
            Choice::LaunchAtLogin => {
                if let Err(error) = tray::set_launch_at_login(!tray::launches_at_login()) {
                    self.show_notice(format!("{error:#}"), cx);
                }
                return;
            }
        }
        if let Err(error) = self.update_tray(cx) {
            // 没有生效的选项恢复原状。
            (self.settings.background, self.settings.hotkey) = previous;
            self.show_notice(format!("{error:#}"), cx);
        }
        self.save_settings(cx);
        cx.notify();
    }

    pub(super) fn background_menu(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let view = cx.weak_entity();
        let (background, hotkey) = (self.settings.background, self.settings.hotkey);
        Button::new("background-menu")
            .debug_selector(|| "background-menu".into())
            .ghost()
            .small()
            .label("后台与快捷键")
            .dropdown_menu(move |menu, _, _| {
                let item = |label: String, checked, choice| {
                    let view = view.clone();
                    PopupMenuItem::new(label)
                        .checked(checked)
                        .on_click(move |_, _, cx| {
                            let _ = view.update(cx, |this, cx| this.choose(choice, cx));
                        })
                };
                let shelf = view.clone();
                menu.item(item(
                    "关闭窗口后留在托盘".into(),
                    background,
                    Choice::Background,
                ))
                .item(item(
                    "登录 Windows 时启动".into(),
                    tray::launches_at_login(),
                    Choice::LaunchAtLogin,
                ))
                .item(item(
                    format!("用 {HOTKEY_LABEL} 打开收藏小窗"),
                    hotkey,
                    Choice::Hotkey,
                ))
                .separator()
                .item(
                    PopupMenuItem::new("打开收藏小窗").on_click(move |_, _, cx| {
                        let _ = shelf.update(cx, |this, cx| this.toggle_shelf(cx));
                    }),
                )
            })
    }
}

/// 总在最前的小窗，接收拖放与剪贴板内容。
pub(super) struct Shelf {
    app: Entity<Tenon>,
    dragging: bool,
    _drags: Task<()>,
    _changes: Subscription,
}

impl Shelf {
    fn new(app: Entity<Tenon>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let drags = match exchange::accept_drops(window) {
            Ok(drags) => cx.spawn(async move |this, cx| {
                while let Ok(drag) = drags.recv().await {
                    if this
                        .update(cx, |this, cx| this.handle_drag(drag, cx))
                        .is_err()
                    {
                        return;
                    }
                }
            }),
            Err(_) => Task::ready(()),
        };
        let changes = cx.observe(&app, |_, _, cx| cx.notify());
        Self {
            app,
            dragging: false,
            _drags: drags,
            _changes: changes,
        }
    }

    fn handle_drag(&mut self, drag: Drag, cx: &mut Context<Self>) {
        self.dragging = matches!(drag, Drag::Entered(..) | Drag::Moved(_));
        if let Drag::Dropped(payload, _) = drag {
            self.app.update(cx, |app, cx| match payload {
                Some(payload) => {
                    app.capture(payload, cx);
                    // 文件夹与收件箱都需要在主窗口中选择。
                    if app.needs_decision() {
                        app.show_window(cx);
                    }
                }
                None => app.show_notice("无法读取拖入的内容，没有保存".into(), cx),
            });
        }
        cx.notify();
    }
}

impl Render for Shelf {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let status = self.app.read(cx).capture_status();
        let app = self.app.downgrade();
        let paste = self.app.clone();
        let theme = cx.theme();
        v_flex()
            .size_full()
            .p_3()
            .gap_2()
            .bg(theme.background)
            .text_color(theme.foreground)
            .border_1()
            .border_color(if self.dragging {
                theme.primary
            } else {
                theme.border
            })
            .child(
                h_flex()
                    .justify_between()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::MEDIUM)
                            .child("收藏到收件箱"),
                    )
                    .child(
                        Button::new("shelf-close")
                            .ghost()
                            .xsmall()
                            .icon(IconName::Close)
                            .on_click(move |_, _, cx| {
                                let _ = app.update(cx, |app, cx| app.toggle_shelf(cx));
                            }),
                    ),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .items_center()
                    .justify_center()
                    .rounded(theme.radius)
                    .border_1()
                    .border_dashed()
                    .border_color(theme.border)
                    .text_sm()
                    .when(self.dragging, |this| this.bg(theme.primary.opacity(0.08)))
                    .child(if self.dragging {
                        "松手保存副本"
                    } else {
                        "把文件、文字或网址拖到这里"
                    }),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .children(status),
                    )
                    .child(
                        Button::new("shelf-paste")
                            .outline()
                            .xsmall()
                            .label("收藏剪贴板内容")
                            .on_click(move |_, window, cx| {
                                paste.update(cx, |app, cx| {
                                    app.capture_clipboard(&CaptureClipboard, window, cx);
                                    if app.needs_decision() {
                                        app.show_window(cx);
                                    }
                                });
                            }),
                    ),
            )
    }
}
