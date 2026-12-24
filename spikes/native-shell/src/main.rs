//! M0 交互 spike：真实 Markdown 文件、跨块选区、TOML 主题、中文输入框与滚动帧耗时。
//!
//! 用法：`m0-native-shell [--bench-scroll] [Markdown 文件]`，在仓库根目录运行。

use std::{
    env, fs,
    path::{Path, PathBuf},
    time::Instant,
};

use anyhow::{Context as _, Result};
use gpui_kit::{
    base::text::{TextView, TextViewSelection, TextViewState},
    component::{
        ActiveTheme as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{Textarea, TextareaState},
        v_flex,
    },
    *,
};
use m0_native_shell::{
    metrics::{percentile, since_process_start},
    theme::ThemeFile,
};

const THEMES: [&str; 2] = ["themes/paper.toml", "themes/dark.toml"];
const BENCH_FRAMES: usize = 600;
const BENCH_STEP: Pixels = px(60.);

struct Spike {
    document: PathBuf,
    text: Entity<TextViewState>,
    input: Entity<TextareaState>,
    theme: ThemeFile,
    status: SharedString,
    selection: Option<TextViewSelection>,
    messages: Vec<SharedString>,
}

impl Spike {
    fn new(
        document: PathBuf,
        source: &str,
        theme: ThemeFile,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            text: cx.new(|cx| TextViewState::markdown(source, cx)),
            input: cx.new(|cx| {
                TextareaState::new(window, cx)
                    .auto_grow(3, 8)
                    .placeholder("在这里测试中文输入法")
            }),
            status: format!("主题 {}", theme.name).into(),
            document,
            theme,
            selection: None,
            messages: Vec::new(),
        }
    }

    fn load_theme(&mut self, path: &str, cx: &mut Context<Self>) {
        match ThemeFile::load(Path::new(path)) {
            Ok(theme) => {
                theme.apply(cx);
                self.status = format!("主题 {}", theme.name).into();
                self.theme = theme;
            }
            Err(error) => self.status = format!("保留上一主题：{error:#}").into(),
        }
        cx.notify();
    }

    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let value = self.input.read(cx).value();
        if value.trim().is_empty() {
            return;
        }
        self.messages.push(value.to_string().into());
        self.input
            .update(cx, |input, cx| input.set_value("", window, cx));
        cx.notify();
    }

    fn reader(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let directory = self
            .document
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_default();
        let view = cx.weak_entity();
        h_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .items_start()
            .justify_center()
            .px_6()
            .child(
                div()
                    .w_full()
                    .h_full()
                    .max_w(px(self.theme.markdown.body.max_width))
                    .font(self.theme.body_font())
                    .text_size(self.theme.body_size())
                    .line_height(self.theme.body_line_height())
                    .child(
                        TextView::new(&self.text)
                            .selectable(true)
                            .scrollable(true)
                            .style(self.theme.text_view_style(window.rem_size()))
                            .image_source(move |uri| local_image(&directory, uri))
                            .on_selection_change(move |selection, _, cx| {
                                let selection = selection.cloned();
                                let _ = view.update(cx, |this, cx| {
                                    this.selection = selection;
                                    cx.notify();
                                });
                            }),
                    ),
            )
    }

    fn side_panel(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let selection = match &self.selection {
            Some(selection) => format!(
                "源码字节范围：{}\n\n{}",
                selection
                    .source_range
                    .as_ref()
                    .map_or("无法映射".into(), |range| format!("{range:?}")),
                selection.text
            ),
            None => "在左侧拖选文字，可跨越多个块。".into(),
        };
        v_flex()
            .w(px(360.))
            .h_full()
            .p_4()
            .gap_3()
            .bg(self.theme.panel())
            .border_l_1()
            .border_color(cx.theme().border)
            .child(div().font_weight(FontWeight::SEMIBOLD).child("当前选区"))
            .child(
                div()
                    .id("selection")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .text_sm()
                    .child(selection),
            )
            .children(self.messages.iter().map(|message| {
                div()
                    .p_2()
                    .rounded(cx.theme().radius)
                    .bg(cx.theme().background)
                    .child(message.clone())
            }))
            .child(Textarea::new(&self.input))
            .child(
                Button::new("send")
                    .primary()
                    .label("加入列表（不发送给 Agent）")
                    .on_click(cx.listener(|this, _, window, cx| this.send(window, cx))),
            )
    }
}

impl Render for Spike {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let toolbar = h_flex()
            .w_full()
            .px_4()
            .py_2()
            .gap_2()
            .bg(self.theme.panel())
            .border_b_1()
            .border_color(cx.theme().border)
            .children(THEMES.map(|path| {
                Button::new(path)
                    .label(path)
                    .on_click(cx.listener(move |this, _, _, cx| this.load_theme(path, cx)))
            }))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(self.status.clone()),
            );
        v_flex()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(toolbar)
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .child(self.reader(window, cx))
                    .child(self.side_panel(cx)),
            )
    }
}

/// 相对路径以文档目录为基准；远程图片默认不加载。
fn local_image(directory: &Path, uri: &str) -> ImageSource {
    if uri.contains("://") || uri.starts_with("data:") {
        return ImageSource::from(PathBuf::new());
    }
    directory.join(uri.replace("%20", " ")).into()
}

/// 每帧滚动固定距离，记录相邻帧回调的间隔。
fn bench_scroll(
    text: Entity<TextViewState>,
    mut frames: Vec<f64>,
    last: Instant,
    window: &mut Window,
) {
    window.on_next_frame(move |window, cx| {
        let now = Instant::now();
        frames.push((now - last).as_secs_f64() * 1000.);
        if frames.len() == BENCH_FRAMES {
            println!(
                "scroll_frames={} p50_ms={:.2} p95_ms={:.2} max_ms={:.2}",
                frames.len(),
                percentile(&mut frames, 50),
                percentile(&mut frames, 95),
                percentile(&mut frames, 100),
            );
            cx.quit();
            return;
        }
        text.update(cx, |state, cx| {
            state.list_state().scroll_by(BENCH_STEP);
            cx.notify();
        });
        bench_scroll(text, frames, now, window);
    });
}

fn main() -> Result<()> {
    let mut document = PathBuf::from("fixtures/markdown/mixed.md");
    let mut bench = false;
    for argument in env::args().skip(1) {
        match argument.as_str() {
            "--bench-scroll" => bench = true,
            path => document = path.into(),
        }
    }
    let source = fs::read_to_string(&document)
        .with_context(|| format!("无法读取 {}", document.display()))?;
    let theme = ThemeFile::load(Path::new(THEMES[0]))?;

    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            theme.apply(cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::centered(None, size(px(1280.), px(800.)), cx)),
                titlebar: Some(TitlebarOptions {
                    title: Some("Tenon M0 Spike".into()),
                    ..Default::default()
                }),
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, move |window, cx| {
                let view = cx.new(|cx| Spike::new(document, &source, theme, window, cx));
                let text = view.read(cx).text.clone();
                window.on_next_frame(move |window, _| {
                    if let Ok(elapsed) = since_process_start() {
                        println!("first_frame_ms={:.1}", elapsed.as_secs_f64() * 1000.);
                    }
                    if bench {
                        bench_scroll(text, Vec::new(), Instant::now(), window);
                    }
                });
                view
            })
            .detach_and_log_err(cx);
        });
    Ok(())
}
