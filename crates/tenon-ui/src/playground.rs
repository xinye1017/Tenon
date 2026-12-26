mod writer;
use std::{path::PathBuf, time::Duration};

use gpui_kit::{
    component::{
        ActiveTheme as _, Disableable as _, IconName, Selectable as _, Sizable as _,
        WindowExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{Input, InputEvent, InputState, Textarea, TextareaState},
        notification::Notification,
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use tenon_core::{
    editor::{self, Target},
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
    Replace(String, Option<Target>),
}

/// Markdown 源码是唯一的可编辑内容。只有显式保存才能写入文件。
pub struct Playground {
    data_directory: PathBuf,
    input: Entity<TextareaState>,
    writer: writer::Writer,
    target: Option<Target>,
    saving: bool,
    status: String,
    property: Entity<InputState>,
    properties: Option<PropertyForm>,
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
    applied: Option<SharedString>,
    _subscription: Subscription,
}

struct PropertyForm {
    source: SharedString,
    cursor: usize,
    fields: Vec<(String, String)>,
    active: usize,
}

struct Checked {
    document: Document,
    problems: Vec<String>,
    invalid: bool,
    bare: bool,
}

impl EventEmitter<PlaygroundEvent> for Playground {}

impl Playground {
    pub fn new(
        interactive: bool,
        data_directory: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx
            .new(|cx| TextareaState::new(window, cx).placeholder("在这里输入，或点击“粘贴并预览”"));
        let subscription = cx.subscribe(&input, |this, _, event, cx| {
            if let InputEvent::Change = event {
                // 程序化替换也会发出 Change，不能让输入防抖取消已经安排的即时预览。
                if this
                    .applied
                    .take()
                    .is_some_and(|text| this.source(cx) == text)
                {
                    return;
                }
                this.status.clear();
                this.check(CHECK_DELAY, cx);
                cx.notify();
            }
        });
        Self {
            input,
            data_directory,
            writer: writer::Writer::new(window, cx),
            target: None,
            saving: false,
            status: String::new(),
            property: cx.new(|cx| InputState::new(window, cx).placeholder("组件标题")),
            properties: None,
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
            applied: None,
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

    pub fn is_saving(&self) -> bool {
        self.saving || self.writer.running.is_some()
    }

    pub fn is_changed(&self, cx: &App) -> bool {
        self.source(cx) != self.kept
    }

    pub fn focus_input(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| input.focus(window, cx));
    }

    /// 用一段完整的 Markdown 替换草稿；有未保留的改动时先询问。
    pub fn open(&mut self, source: String, window: &mut Window, cx: &mut Context<Self>) {
        self.open_target(source, None, window, cx);
    }

    pub fn open_target(
        &mut self,
        source: String,
        target: Option<Target>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_saving() {
            return report("正在保存，请稍后再打开", window, cx);
        }
        if self.is_changed(cx) {
            self.pending = Some(Pending::Replace(source, target));
            cx.notify();
        } else {
            self.load(source, target, window, cx);
        }
    }

    fn load(
        &mut self,
        source: String,
        target: Option<Target>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.applied = None;
        self.writer.folder = None;
        self.writer.shown = false;
        self.target = target;
        self.status.clear();
        self.properties = None;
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
        if self.is_saving() {
            return;
        }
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
            Some(Pending::Replace(source, target)) => self.load(source, target, window, cx),
            None => {}
        }
        cx.notify();
    }

    fn copy_all(&mut self, cx: &mut Context<Self>) {
        let text = self.source(cx);
        if self.target.is_none() {
            self.kept = text.clone();
        }
        cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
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

    fn apply_text(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.input
            .update(cx, |input, cx| input.replace_all(text, window, cx));
        self.applied = Some(self.source(cx));
        self.check(Duration::ZERO, cx);
        self.focus_input(window, cx);
        cx.notify();
    }

    fn save_file(&mut self, as_new: bool, cx: &mut Context<Self>) {
        if self.is_saving() {
            return;
        }
        let target = self.target.clone().filter(|_| !as_new);
        let picker = target
            .is_none()
            .then(|| cx.prompt_for_new_path(std::path::Path::new(""), Some("Note.md")));
        let source = self.source(cx);
        let data = self.data_directory.clone();
        self.saving = true;
        self.status.clear();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let path = match picker {
                Some(dialog) => dialog.await.ok().and_then(Result::ok).flatten(),
                None => None,
            };
            let text = source.clone();
            let result = cx
                .background_spawn(async move {
                    let dest = match (target, path) {
                        (Some(target), _) => Ok(target),
                        (_, Some(path)) => Target::new_file(path),
                        _ => return None,
                    };
                    Some(dest.and_then(|file| file.save(&text, &data)))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.saving = false;
                match result {
                    Some(Ok(saved)) => {
                        this.target = Some(saved);
                        this.kept = source;
                        this.status = if this.is_changed(cx) {
                            "已保存之前的版本"
                        } else {
                            "已保存"
                        }
                        .into();
                    }
                    Some(Err(e)) => this.status = e,
                    None => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn edit_properties(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.source(cx);
        let cursor = self.input.read(cx).cursor();
        let Some(fields) = fences(&text)
            .into_iter()
            .find(|f| f.range.contains(&cursor))
            .and_then(|block| editor::properties(&block.code).ok())
            .filter(|fields| !fields.is_empty())
        else {
            return report("请先把光标放进一个有效组件", window, cx);
        };
        self.properties = Some(PropertyForm {
            source: text,
            cursor,
            fields,
            active: 0,
        });
        self.pick_property(0, window, cx);
    }

    fn pick_property(&mut self, offset: isize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(form) = &mut self.properties {
            form.active =
                (form.active as isize + offset).rem_euclid(form.fields.len() as isize) as usize;
            self.property.update(cx, |input, cx| {
                input.set_value(form.fields[form.active].1.clone(), window, cx);
                input.focus(window, cx);
            });
            cx.notify();
        }
    }

    fn render_properties(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let form = self.properties.as_ref()?;
        let path = form.fields[form.active].0.trim_start_matches('/');
        let label = match path {
            "title" => "标题",
            "expression" => "聚合方式",
            "columns" => "列数",
            "question" => "题目",
            "metric" => "指标",
            "parameter" => "参数",
            _ => path,
        };
        Some(
            h_flex()
                .flex_wrap()
                .px_3()
                .gap_2()
                .child(
                    header_button("prev-field", "‹")
                        .on_click(cx.listener(|this, _, w, cx| this.pick_property(-1, w, cx))),
                )
                .child(format!(
                    "{} / {} · {label}",
                    form.active + 1,
                    form.fields.len()
                ))
                .child(
                    header_button("next-field", "›")
                        .on_click(cx.listener(|this, _, w, cx| this.pick_property(1, w, cx))),
                )
                .child(
                    div()
                        .min_w(px(140.))
                        .flex_1()
                        .child(Input::new(&self.property).small()),
                )
                .child(
                    header_button("apply-property", "应用").on_click(cx.listener(
                        |this, _, window, cx| {
                            if let Some(form) = this.properties.as_ref() {
                                if this.source(cx) != form.source {
                                    this.status = "源码已更新，请重新选择组件".into();
                                    this.properties = None;
                                } else {
                                    match editor::edit_property(
                                        &form.source,
                                        form.cursor,
                                        &form.fields[form.active].0,
                                        &this.property.read(cx).value(),
                                    ) {
                                        Ok(next) => {
                                            this.properties = None;
                                            this.apply_text(next, window, cx);
                                        }
                                        Err(e) => this.status = e,
                                    }
                                }
                            }
                            cx.notify();
                        },
                    )),
                )
                .child(
                    header_button("cancel-property", "取消").on_click(cx.listener(
                        |this, _, _, cx| {
                            this.properties = None;
                            cx.notify();
                        },
                    )),
                )
                .into_any_element(),
        )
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
            .child(surface::badge(
                self.target.as_ref().map_or("本地草稿".to_owned(), |file| {
                    file.path()
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned()
                }),
                Tone::Neutral,
                cx,
            ))
            .when(!self.is_split(), |this| {
                this.child(surface::hairline_v(cx))
                    .child(tab("source-tab", "原文", false))
                    .child(tab("preview-tab", "预览", true))
            })
            .child(div().flex_1())
            .child(
                header_button("import-chat", "导入…")
                    .disabled(self.is_saving())
                    .tooltip("从 ChatGPT 导出、Markdown 或静态内容创建草稿")
                    .on_click(cx.listener(|this, _, window, cx| this.import_chat(window, cx))),
            )
            .child(
                header_button("writer", "Agent 编辑")
                    .disabled(self.is_saving())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.writer.shown = !this.writer.shown;
                        this.writer.folder = None;
                        cx.notify();
                    })),
            )
            .child(
                header_button("edit-title", "属性")
                    .tooltip("修改光标所在组件的文本或数值")
                    .on_click(cx.listener(|this, _, window, cx| this.edit_properties(window, cx))),
            )
            .child(
                header_button("save", "保存")
                    .primary()
                    .disabled(self.is_saving())
                    .on_click(cx.listener(|this, _, _, cx| this.save_file(false, cx))),
            )
            .when(self.target.is_some(), |row| {
                row.child(
                    header_button("save-as", "另存为")
                        .disabled(self.is_saving())
                        .on_click(cx.listener(|this, _, _, cx| this.save_file(true, cx))),
                )
                .child(
                    header_button("restore", "恢复上一版")
                        .tooltip("恢复到编辑区，核对后再保存")
                        .disabled(self.is_saving())
                        .on_click(cx.listener(|this, _, window, cx| {
                            if let Some(file) = &this.target {
                                match file.previous(&this.data_directory) {
                                    Ok(source) => this.apply_text(source, window, cx),
                                    Err(e) => this.status = e,
                                }
                                cx.notify();
                            }
                        })),
                )
            })
            .when(self.bare, |this| {
                this.child(
                    header_button("wrap", "作为交互块预览")
                        .outline()
                        .on_click(cx.listener(|this, _, window, cx| {
                            if let Some(source) = wrap(&this.source(cx)) {
                                this.apply_text(source, window, cx);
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
            Pending::Replace(..) => "草稿有改动，打开新的内容会替换它。",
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
            .children(self.writer_bar(cx))
            .children(self.render_properties(cx))
            .when(!self.status.is_empty() || self.is_changed(cx), |view| {
                view.child(div().px_3().text_sm().child(format!(
                    "{} {}",
                    if self.is_changed(cx) { "未保存" } else { "" },
                    self.status
                )))
            })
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
