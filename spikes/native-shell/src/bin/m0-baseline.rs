//! 最小的 GPUI Kit 原生窗口，用作启动与内存基线。

use gpui_kit::{component::ActiveTheme as _, *};
use m0_native_shell::metrics::since_process_start;

struct Baseline;

impl Render for Baseline {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(cx.theme().background)
            .child("Tenon 榫 — native baseline")
    }
}

fn main() {
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(|cx| {
            gpui_kit::init(cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::centered(None, size(px(1280.), px(800.)), cx)),
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, |window, cx| {
                window.on_next_frame(|window, _| {
                    if let Ok(elapsed) = since_process_start() {
                        println!("first_frame_ms={:.1}", elapsed.as_secs_f64() * 1000.);
                    }
                    println!("gpu={:?}", window.gpu_specs());
                    println!("scale_factor={}", window.scale_factor());
                });
                cx.new(|_| Baseline)
            })
            .detach_and_log_err(cx);
        });
}
