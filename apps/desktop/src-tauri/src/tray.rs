use tauri::{
    AppHandle, Manager,
    image::Image,
    menu::{Menu, MenuItem, PredefinedMenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

pub const DEFAULT_HOTKEY: &str = "CommandOrControl+Alt+Space";

pub fn setup_tray(app: &AppHandle) -> tauri::Result<()> {
    let show = MenuItem::with_id(app, "show", "打开 Tenon", true, None::<&str>)?;
    let capture = MenuItem::with_id(app, "capture", "快速收藏小窗", true, None::<&str>)?;
    let sep = PredefinedMenuItem::separator(app)?;
    let quit = MenuItem::with_id(app, "quit", "退出", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show, &capture, &sep, &quit])?;

    let icon_bytes = include_bytes!("../icons/tray.png");
    let icon = Image::from_bytes(icon_bytes).ok();

    let mut builder = TrayIconBuilder::with_id("tenon-tray")
        .menu(&menu)
        .tooltip("Tenon · 榫")
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "show" => show_main_window(app),
            "capture" => toggle_capture_window(app),
            "quit" => {
                app.exit(0);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main_window(tray.app_handle());
            }
        });

    if let Some(icon) = icon {
        builder = builder.icon(icon);
    }

    builder.build(app)?;
    Ok(())
}

pub fn show_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

pub fn toggle_capture_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("capture") {
        if window.is_visible().unwrap_or(false) {
            let _ = window.hide();
        } else {
            let _ = window.show();
            let _ = window.set_focus();
        }
        return;
    }

    if let Ok(window) = tauri::WebviewWindowBuilder::new(
        app,
        "capture",
        tauri::WebviewUrl::App("index.html?window=capture".into()),
    )
    .title("Tenon 快速收藏")
    .inner_size(420.0, 260.0)
    .resizable(false)
    .always_on_top(true)
    .center()
    .build()
    {
        let _ = window.set_focus();
    }
}

pub fn apply_hotkey(app: &AppHandle, enabled: bool) -> Result<(), String> {
    let shortcuts = app.global_shortcut();
    let _ = shortcuts.unregister(DEFAULT_HOTKEY);
    if enabled {
        shortcuts
            .on_shortcut(DEFAULT_HOTKEY, |app, _shortcut, event| {
                if event.state == ShortcutState::Pressed {
                    toggle_capture_window(app);
                }
            })
            .map_err(|e| format!("无法注册快捷键 {DEFAULT_HOTKEY}：{e}"))?;
    }
    Ok(())
}
