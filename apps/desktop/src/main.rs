#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod assets;
#[cfg(windows)]
mod exchange;
mod fatal;
mod layout;
mod themes;

use std::{
    env,
    path::{Path, PathBuf},
};

use gpui_kit::{component::TitleBar, *};
use tenon_core::{
    settings::data_directory,
    watcher::{Changes, WorkspaceWatcher},
};

const DEFAULT_SIZE: Size<Pixels> = size(px(1280.), px(820.));
const MINIMUM_SIZE: Size<Pixels> = size(px(720.), px(480.));

/// 默认尺寸不超过显示器的可用区域，否则高缩放比例下标题栏会移出屏幕。
fn window_bounds(cx: &App) -> WindowBounds {
    let available = cx.primary_display().map(|display| display.visible_bounds());
    let size = available.map_or(DEFAULT_SIZE, |bounds| {
        size(
            DEFAULT_SIZE.width.min(bounds.size.width * 0.92),
            DEFAULT_SIZE.height.min(bounds.size.height * 0.92),
        )
    });
    WindowBounds::centered(None, size, cx)
}

/// 监听目录。测试中不启动：监听线程会从 GPUI 测试调度器之外唤醒任务。
fn watch(
    root: &Path,
) -> tenon_core::Result<(Option<WorkspaceWatcher>, async_channel::Receiver<Changes>)> {
    if cfg!(test) {
        return Ok((None, async_channel::bounded(1).1));
    }
    let (watcher, changes) = WorkspaceWatcher::start(root)?;
    Ok((Some(watcher), changes))
}

fn main() {
    fatal::report_panics();
    let workspace = env::args_os().nth(1).map(PathBuf::from);
    gpui_kit::application()
        .with_assets(assets::AppAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            tenon_ui::file_tree::init(cx);
            tenon_ui::reader::init(cx);
            app::init(cx);
            cx.on_window_closed(|cx, _| cx.quit()).detach();
            let options = WindowOptions {
                window_bounds: Some(window_bounds(cx)),
                window_min_size: Some(MINIMUM_SIZE),
                titlebar: Some(TitlebarOptions {
                    title: Some("Tenon".into()),
                    ..TitleBar::title_bar_options()
                }),
                ..TitleBar::window_options()
            };
            let window = gpui_kit::open_window(options, cx, move |window, cx| {
                cx.new(|cx| app::Tenon::new(data_directory(), workspace, window, cx))
            });
            cx.spawn(async move |cx| {
                if let Err(error) = window.await {
                    fatal::show(&format!("无法创建窗口，请检查显卡驱动。\n\n{error:#}"));
                    cx.update(|cx| cx.quit());
                }
            })
            .detach();
        });
}
