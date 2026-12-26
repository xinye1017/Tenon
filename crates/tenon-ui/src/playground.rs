use std::{path::PathBuf, time::Duration};

use gpui_kit::{
    component::{
        ActiveTheme as _, Disableable as _, IconName, Selectable as _, Sizable as _,
        WindowExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{InputEvent, Textarea, TextareaState},
        notification::Notification,
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use tenon_core::{
    interactive::{Problem, diagnose, fences, wrap},
    markdown::Document,
};

use crate::{
    blocks::BlockRenderers,
    quote::Quote,
    reader::{Reader, ReaderEvent},
    surface::{self, Tone},
};

/// 停止输入后等待多久再校验。
const CHECK_DELAY: Duration = Duration::from_millis(280);
/// 窄于此宽度时，原文与预览切换显示。
const SPLIT_WIDTH: Pixels = px(640.);
const MAX_PASTE: usize = 1024 * 1024;

pub enum PlaygroundEvent {
    /// 草稿已放弃或没有改动。
    Closed,
    /// 用户确认放弃草稿并退出程序。
    Quit,
    AskAi(Box<Quote>),
    OpenLink(SharedString),
}

/// 丢弃改动之前等待用户确认的操作。
enum Pending {
    Close,
    Quit,
    Replace(String),
}

/// 一份只存在于内存中的 Markdown 草稿及其预览。不读写工作区，也不调用模型。
pub struct Playground {
    input: Entity<TextareaState>,
    preview: Option<Entity<Reader>>,
    interactive: bool,
    /// 最近一次载入或整篇复制时的原文；与当前内容不同即有未保留的改动。
    kept: SharedString,
    problems: Vec<String>,
    details: bool,
    /// 当前原文有误，预览仍是上一次正确的内容。
    stale: bool,
    /// 原文是单个组件的 JSON，尚未放入围栏。
    bare: bool,
    pending: Option<Pending>,
    show_preview: bool,
    available_width: Pixels,
    checking: Task<()>,
    _subscription: Subscription,
}

struct Checked {
    document: Document,
    problems: Vec<String>,
    invalid: bool,
    bare: bool,
}

impl EventEmitter<PlaygroundEvent> for Playground {}

impl Playground {
    pub fn new(interactive: bool, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx
            .new(|cx| TextareaState::new(window, cx).placeholder("在这里输入，或点击“粘贴并预览”"));
        let subscription = cx.subscribe(&input, |this, _, event, cx| {
            if let InputEvent::Change = event {
                this.check(CHECK_DELAY, cx);
                cx.notify();
            }
        });
        Self {
            input,
            preview: None,
            interactive,
            kept: SharedString::default(),
            problems: Vec::new(),
            details: false,
            stale: false,
            bare: false,
            pending: None,
            show_preview: false,
            available_width: Pixels::MAX,
            checking: Task::ready(()),
            _subscription: subscription,
        }
    }

    pub fn preview(&self) -> Option<&Entity<Reader>> {
        self.preview.as_ref()
    }

    pub fn set_available_width(&mut self, width: Pixels, cx: &mut Context<Self>) {
        self.available_width = width;
        if let Some(preview) = &self.preview {
            let width = if self.is_split() { width / 2. } else { width };
            preview.update(cx, |preview, _| preview.set_available_width(width));
        }
    }

    fn is_split(&self) -> bool {
        self.available_width >= SPLIT_WIDTH
    }

    pub fn source(&self, cx: &App) -> SharedString {
        self.input.read(cx).value()
    }

    pub fn is_changed(&self, cx: &App) -> bool {
        self.source(cx) != self.kept
    }

    pub fn focus_input(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| input.focus(window, cx));
    }

    /// 用一段完整的 Markdown 替换草稿；有未保留的改动时先询问。
    pub fn open(&mut self, source: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_changed(cx) {
            self.pending = Some(Pending::Replace(source));
            cx.notify();
        } else {
            self.load(source, window, cx);
        }
    }

    fn load(&mut self, source: String, window: &mut Window, cx: &mut Context<Self>) {
        self.kept = source.into();
        self.set_source(self.kept.clone(), window, cx);
        // 新的内容不应与上一份草稿的预览混淆。
        self.preview = None;
        self.stale = false;
        self.show_preview = true;
    }

    fn set_source(&mut self, source: SharedString, window: &mut Window, cx: &mut Context<Self>) {
        self.input
            .update(cx, |input, cx| input.set_value(source, window, cx));
        self.check(Duration::ZERO, cx);
        cx.notify();
    }

    fn paste(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = cx.read_from_clipboard().and_then(|item| item.text());
        match text {
            Some(text) if text.len() > MAX_PASTE => {
                report("剪贴板内容超过 1 MiB，没有粘贴", window, cx);
            }
            Some(text) if !text.trim().is_empty() => {
                self.open(text.replace("\r\n", "\n"), window, cx);
            }
            _ => report("剪贴板中没有文字", window, cx),
        }
    }

    /// 关闭或退出之前调用；没有改动时直接完成。
    pub fn request_close(&mut self, quit: bool, cx: &mut Context<Self>) {
        let pending = if quit { Pending::Quit } else { Pending::Close };
        if self.is_changed(cx) {
            self.pending = Some(pending);
            cx.notify();
        } else {
            cx.emit(if quit {
                PlaygroundEvent::Quit
            } else {
                PlaygroundEvent::Closed
            });
        }
    }

    fn proceed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.pending.take() {
            Some(Pending::Close) => cx.emit(PlaygroundEvent::Closed),
            Some(Pending::Quit) => cx.emit(PlaygroundEvent::Quit),
            Some(Pending::Replace(source)) => self.load(source, window, cx),
            None => {}
        }
        cx.notify();
    }

    fn copy_all(&mut self, cx: &mut Context<Self>) {
        self.kept = self.source(cx);
        cx.write_to_clipboard(ClipboardItem::new_string(self.kept.to_string()));
        cx.notify();
    }

    fn copy_block(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let source = self.source(cx);
        let cursor = self.input.read(cx).cursor();
        let block = fences(&source)
            .into_iter()
            .find(|fence| fence.range.start <= cursor && cursor <= fence.range.end);
        match block {
            Some(fence) => {
                cx.write_to_clipboard(ClipboardItem::new_string(source[fence.range].to_owned()))
            }
            None => report("请先把光标放到要复制的组件源码中", window, cx),
        }
    }

    fn ask_ai(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let selected = self.input.read(cx).selected_value();
        if selected.trim().is_empty() {
            return report("请先在原文中选中要转换的片段", window, cx);
        }
        cx.emit(PlaygroundEvent::AskAi(Box::new(Quote::plain(&selected))));
    }

    /// 每次输入都会取消上一次校验，因此显示的总是最后的内容。
    fn check(&mut self, delay: Duration, cx: &mut Context<Self>) {
        self.checking = cx.spawn(async move |this, cx| {
            if !delay.is_zero() {
                cx.background_executor().timer(delay).await;
            }
            loop {
                match this.read_with(cx, |this, cx| this.input.read(cx).is_composing()) {
                    // 输入法仍在组词，内容还不完整。
                    Ok(true) => cx.background_executor().timer(CHECK_DELAY).await,
                    Ok(false) => break,
                    Err(_) => return,
                }
            }
            let Ok(source) = this.read_with(cx, |this, cx| this.source(cx)) else {
                return;
            };
            let checked = cx.background_spawn(async move { check(source) }).await;
            let _ = this.update(cx, |this, cx| this.show(checked, cx));
        });
    }

    fn show(&mut self, checked: Checked, cx: &mut Context<Self>) {
        self.problems = checked.problems;
        self.bare = checked.bare;
        self.stale = checked.invalid && self.preview.is_some();
        if !self.stale {
            match &self.preview {
                Some(preview) => {
                    preview.update(cx, |preview, cx| preview.set_document(checked.document, cx));
                }
                None if checked.document.source.trim().is_empty() => {}
                None => self.create_preview(checked.document, cx),
            }
        }
        if let Some(preview) = &self.preview {
            preview.update(cx, |preview, cx| preview.set_outdated(self.stale, cx));
        }
        cx.notify();
    }

    fn create_preview(&mut self, document: Document, cx: &mut Context<Self>) {
        let interactive = self.interactive;
        let preview = cx.new(|cx| Reader::new(document, BlockRenderers::new(interactive), cx));
        cx.subscribe(&preview, |_, preview, event, cx| match event {
            ReaderEvent::OpenLink { url, .. } => cx.emit(PlaygroundEvent::OpenLink(url.clone())),
            ReaderEvent::AskAi(quote) => {
                let quote = match quote {
                    Some(quote) => Some((**quote).clone()),
                    None => {
                        let document = preview.read(cx).document().clone();
                        Quote::visible(&document, 0..document.source.len(), |_| None)
                    }
                };
                // 草稿不是工作区中的文件，引用不能回跳。
                if let Some(quote) = quote {
                    cx.emit(PlaygroundEvent::AskAi(Box::new(Quote::plain(quote.text()))));
                }
            }
            ReaderEvent::Jumped(_) => cx.notify(),
        })
        .detach();
        // 选区改变时，应用工具栏需要更新。
        cx.observe(&preview, |_, _, cx| cx.notify()).detach();
        self.preview = Some(preview);
    }

    fn render_header(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let empty = self.source(cx).is_empty();
        let tab = |name: &'static str, label: &'static str, preview: bool| {
            header_button(name, label)
                .selected(self.show_preview == preview)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.show_preview = preview;
                    if !preview {
                        this.focus_input(window, cx);
                    }
                    cx.notify();
                }))
        };
        let (border, title_bar) = {
            let theme = cx.theme();
            (theme.border, theme.title_bar)
        };
        h_flex()
            .w_full()
            .flex_none()
            .flex_wrap()
            .items_center()
            .gap_1()
            .px_3()
            .py_1p5()
            .bg(title_bar.opacity(0.5))
            .border_b_1()
            .border_color(border)
            .child(div().font_weight(FontWeight::SEMIBOLD).child("试验区"))
            .child(surface::badge("仅在本机，不保存", Tone::Neutral, cx))
            .when(!self.is_split(), |this| {
                this.child(surface::hairline_v(cx))
                    .child(tab("source-tab", "原文", false))
                    .child(tab("preview-tab", "预览", true))
            })
            .child(div().flex_1())
            .when(self.bare, |this| {
                this.child(
                    header_button("wrap", "作为交互块预览")
                        .outline()
                        .on_click(cx.listener(|this, _, window, cx| {
                            if let Some(source) = wrap(&this.source(cx)) {
                                this.set_source(source.into(), window, cx);
                            }
                        })),
                )
            })
            .child(
                header_button("paste", "粘贴并预览")
                    .outline()
                    .on_click(cx.listener(|this, _, window, cx| this.paste(window, cx))),
            )
            .child(surface::hairline_v(cx))
            .child(
                header_button("copy-block", "复制当前块")
                    .tooltip("复制光标所在组件的源码")
                    .disabled(empty)
                    .on_click(cx.listener(|this, _, window, cx| this.copy_block(window, cx))),
            )
            .child(
                header_button("copy-all", "复制全文")
                    .tooltip("复制 Markdown 原文")
                    .disabled(empty)
                    .on_click(cx.listener(|this, _, _, cx| this.copy_all(cx))),
            )
            .child(
                header_button("ask", "询问 AI")
                    .tooltip("把原文中选中的片段加入 AI 草稿，不会立即发送")
                    .disabled(empty)
                    .on_click(cx.listener(|this, _, window, cx| this.ask_ai(window, cx))),
            )
            .child(surface::hairline_v(cx))
            .child(
                Button::new("close")
                    .ghost()
                    .small()
                    .debug_selector(|| "playground/close".into())
                    .icon(IconName::Close)
                    .tooltip("关闭试验区")
                    .on_click(cx.listener(|this, _, _, cx| this.request_close(false, cx))),
            )
    }

    fn render_problems(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let first = self.problems.first()?;
        let rest = self.problems.len() - 1;
        let theme = cx.theme();
        let summary = h_flex()
            .w_full()
            .gap_2()
            .items_start()
            .child(div().flex_1().min_w_0().child(first.clone()))
            .when(rest > 0, |this| {
                this.child(
                    Button::new("details")
                        .ghost()
                        .xsmall()
                        .label(if self.details {
                            "收起".to_owned()
                        } else {
                            format!("另有 {rest} 处")
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.details = !this.details;
                            cx.notify();
                        })),
                )
            });
        Some(
            v_flex()
                .w_full()
                .flex_none()
                .gap_1()
                .px_3()
                .py_2()
                .text_sm()
                .border_b_1()
                .border_color(theme.border)
                .bg(theme.warning.opacity(0.12))
                .debug_selector(|| "playground/problems".into())
                .child(summary)
                .when(self.details, |this| {
                    this.child(
                        v_flex()
                            .id("problem-list")
                            .w_full()
                            .max_h(px(160.))
                            .overflow_y_scroll()
                            .children(self.problems[1..].to_vec()),
                    )
                }),
        )
    }

    fn render_confirmation(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let question = match self.pending.as_ref()? {
            Pending::Close => "草稿有改动，关闭后无法恢复。",
            Pending::Quit => "试验区的草稿有改动，退出后无法恢复。",
            Pending::Replace(_) => "草稿有改动，打开新的内容会替换它。",
        };
        let keep = header_button("keep-editing", "继续编辑").on_click(cx.listener(
            |this, _, window, cx| {
                this.pending = None;
                this.focus_input(window, cx);
                cx.notify();
            },
        ));
        let discard = header_button("discard", "放弃改动")
            .on_click(cx.listener(|this, _, window, cx| this.proceed(window, cx)));
        let copy = header_button("copy-and-proceed", "复制原文并继续")
            .primary()
            .on_click(cx.listener(|this, _, window, cx| {
                this.copy_all(cx);
                this.proceed(window, cx);
            }));
        Some(
            h_flex()
                .w_full()
                .flex_none()
                .flex_wrap()
                .gap_2()
                .px_3()
                .py_2()
                .text_sm()
                .border_b_1()
                .border_color(cx.theme().warning)
                .child(div().flex_1().min_w(px(180.)).child(question))
                .child(keep)
                .child(discard)
                .child(copy),
        )
    }

    fn render_preview(&self, cx: &App) -> impl IntoElement + use<> {
        let theme = cx.theme();
        v_flex()
            .size_full()
            .when(self.stale, |this| {
                this.child(
                    div()
                        .w_full()
                        .flex_none()
                        .px_3()
                        .py_1p5()
                        .border_b_1()
                        .border_color(theme.border)
                        .bg(theme.warning.opacity(0.08))
                        .text_xs()
                        .text_color(theme.warning)
                        .debug_selector(|| "playground/outdated".into())
                        .child("旧预览：原文有误，下面是上一次正确的内容"),
                )
            })
            .child(match &self.preview {
                Some(preview) => div()
                    .flex_1()
                    .min_h_0()
                    .when(self.stale, |this| this.opacity(0.6))
                    .child(preview.clone())
                    .into_any_element(),
                None => div()
                    .flex()
                    .size_full()
                    .items_center()
                    .justify_center()
                    .child(surface::empty_state(
                        IconName::BookOpen,
                        "预览显示在这里",
                        "在左侧输入 Markdown 或点击“粘贴并预览”",
                        cx,
                    ))
                    .into_any_element(),
            })
    }
}

impl Render for Playground {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let split = self.is_split();
        let (border, title_bar, muted) = {
            let theme = cx.theme();
            (theme.border, theme.title_bar, theme.muted_foreground)
        };
        let pane_bar = |label: &'static str, status: Option<Div>| {
            h_flex()
                .w_full()
                .h(px(28.))
                .flex_none()
                .px_3()
                .gap_2()
                .items_center()
                .justify_between()
                .border_b_1()
                .border_color(border)
                .bg(title_bar.opacity(0.55))
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .text_color(muted)
                .child(label)
                .children(status)
        };
        let preview_status = if self.stale {
            Some(surface::badge("旧预览", Tone::Warning, cx))
        } else if !self.problems.is_empty() {
            Some(surface::badge("有提示", Tone::Warning, cx))
        } else if self.preview.is_some() {
            Some(surface::badge("正常", Tone::Success, cx))
        } else {
            None
        };
        let pane = || v_flex().flex_1().min_w_0().h_full();
        let source = pane()
            .when(split, |this| this.child(pane_bar("Markdown 原文", None)))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .p_2()
                    .debug_selector(|| "playground/source".into())
                    .child(
                        Textarea::new(&self.input)
                            .h(relative(1.))
                            .appearance(false)
                            .aria_label("Markdown 原文"),
                    ),
            );
        let preview = pane()
            .when(split, |this| {
                this.border_l_1()
                    .border_color(border)
                    .child(pane_bar("实时预览", preview_status))
            })
            .child(div().flex_1().min_h_0().child(self.render_preview(cx)));
        v_flex()
            .size_full()
            .child(self.render_header(cx))
            .children(self.render_confirmation(cx))
            .children(self.render_problems(cx))
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .items_start()
                    .when(split || !self.show_preview, |this| this.child(source))
                    .when(split || self.show_preview, |this| this.child(preview)),
            )
    }
}

fn header_button(name: &'static str, label: &'static str) -> Button {
    Button::new(name)
        .ghost()
        .small()
        .debug_selector(move || format!("playground/{name}"))
        .label(label)
}

fn report(message: &'static str, window: &mut Window, cx: &mut App) {
    window.push_notification(Notification::info(message), cx);
}

fn check(source: SharedString) -> Checked {
    let mut invalid = false;
    let problems = diagnose(&source)
        .into_iter()
        .map(|diagnosis| {
            let start = source[..diagnosis.range.start].matches('\n').count() + 1;
            let (line, message) = match diagnosis.problem {
                Some(Problem::Invalid(mut fault)) => {
                    invalid = true;
                    // 围栏内的行号换算为草稿中的行号。
                    let line = fault.line.take().map_or(start, |line| start + line);
                    (line, fault.to_string())
                }
                Some(problem) => (start, format!("{problem}，按源码显示")),
                None => (start, "超出显示上限，按源码显示".to_owned()),
            };
            format!("第 {} 个组件，第 {line} 行：{message}", diagnosis.number)
        })
        .collect();
    let mut document = Document::prepare(source.to_string(), |_| {
        Err("试验区不知道原文件的位置，无法显示图片")
    });
    document.id.path = PathBuf::from("试验区（临时草稿）");
    Checked {
        bare: wrap(&source).is_some(),
        document,
        problems,
        invalid,
    }
}
