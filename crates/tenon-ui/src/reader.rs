mod overlay;
mod place;
mod plain;
#[cfg(test)]
mod tests;

use std::{collections::HashMap, ops::Range, path::PathBuf, sync::Arc};

use crate::{
    blocks::{self, BlockRenderers},
    quote::Quote,
    surface::{self, Tone},
    theme::ReadingStyle,
};
use gpui_kit::{
    base::text::{
        CodeBlock, MarkdownExtensions, MarkdownNode, RangeHighlight, TextView, TextViewState,
        markdown_ast,
    },
    component::{
        ActiveTheme as _, Disableable as _, Icon, IconName, Selectable as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{Input, InputEvent, InputState, SelectAll, TextareaState},
        menu::{ContextMenuExt as _, PopupMenuItem},
        tooltip::Tooltip,
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
pub use place::Place;
use place::{LayoutKey, MATCH_TOP, Pending, Restore};
use tenon_core::{
    interactive::{self, LANGUAGE, contains_answers},
    markdown::{CALLOUTS, Document},
    search::find_matches,
};

actions!(
    reader,
    [
        Find,
        FindNext,
        FindPrevious,
        CloseFind,
        ToggleOutline,
        CopyMarkdown,
        AskAi
    ]
);

const FIND_CONTEXT: &str = "ReaderFind";
const MAX_MATCHES: usize = 5_000;
/// 约一屏正文；GPUI Kit 对不超过 4 KiB 的文字同步解析，不必等待后台任务。
const OPENING_BYTES: usize = 4 * 1024;
const OUTLINE_WIDTH: Pixels = px(220.);
/// 正文窄于此宽度时减小边距。
const COMPACT_WIDTH: Pixels = px(560.);
const FRONT_MATTER: &str = "front-matter";

pub fn init(cx: &mut App) {
    blocks::init(cx);
    cx.bind_keys([
        KeyBinding::new("ctrl-f", Find, None),
        KeyBinding::new("f3", FindNext, None),
        KeyBinding::new("shift-f3", FindPrevious, None),
        KeyBinding::new("ctrl-shift-o", ToggleOutline, None),
        KeyBinding::new("ctrl-shift-c", CopyMarkdown, None),
        KeyBinding::new("ctrl-l", AskAi, None),
        KeyBinding::new("escape", CloseFind, Some(FIND_CONTEXT)),
        KeyBinding::new("shift-enter", FindPrevious, Some(FIND_CONTEXT)),
    ]);
}

pub enum ReaderEvent {
    OpenLink {
        url: SharedString,
        /// 按住 Ctrl 点击。
        new_tab: bool,
    },
    /// 就选区提问；没有选区时针对整篇文档。
    AskAi(Option<Box<Quote>>),
    /// 用户在文档内跳转，附带跳转前的位置。
    Jumped(Box<Place>),
}

/// 只读 Markdown 阅读器。
pub struct Reader {
    text: Entity<TextViewState>,
    /// 文档过大时代替 `text` 显示。
    plain: Option<Entity<TextareaState>>,
    document: Arc<Document>,
    images: Arc<HashMap<String, PathBuf>>,
    extensions: MarkdownExtensions,
    renderers: BlockRenderers,
    find: Option<FindBar>,
    /// 已提示含有答案的原文；再次复制同样内容时才写入剪贴板。
    warned: Option<String>,
    outline_visible: bool,
    /// 正在浏览右侧的目录横线。
    rail_hovered: bool,
    /// 正在阅读的标题在 `Document::headings` 中的位置。
    current_heading: Option<usize>,
    /// 滚动后不再为这个选区显示工具条。
    scrolled_selection: Option<Range<usize>>,
    available_width: Pixels,
    pending_heading: Option<String>,
    pending_place: Option<Pending>,
    /// 刚回跳到的引用，短暂标记。
    marked: Option<Range<usize>>,
    _marking: Task<()>,
    /// 最近一次跳转的目标，为 `Document::display` 中的偏移；可见时优先保持它的位置。
    target: Option<usize>,
    layout: Option<LayoutKey>,
    restoring: Option<Restore>,
    locating: Task<()>,
    /// 正文已交给 `text`。
    filled: bool,
    opening_requested: bool,
    _observation: Subscription,
}

struct FindBar {
    input: Entity<InputState>,
    matches: Vec<Range<usize>>,
    current: usize,
    /// 打开查找时的位置，首次跳到匹配后交给历史记录。
    origin: Option<Place>,
    _subscription: Subscription,
}

impl FindBar {
    fn status(&self, cx: &App) -> String {
        let input = self.input.read(cx);
        match self.matches.len() {
            // 组词中的文字还没有参与查找。
            0 if input.value().is_empty() || input.is_composing() => String::new(),
            0 => "无结果".to_owned(),
            MAX_MATCHES => format!("{} / {MAX_MATCHES}+", self.current + 1),
            count => format!("{} / {count}", self.current + 1),
        }
    }
}

impl EventEmitter<ReaderEvent> for Reader {}

impl Reader {
    pub fn new(document: Document, renderers: BlockRenderers, cx: &mut Context<Self>) -> Self {
        // 扩展在首次渲染时才生效并触发重新解析；届时再填入正文，避免解析两次。
        renderers.identify(&document.id);
        renderers.prepare(document.interactive_limit);
        let text = cx.new(|cx| TextViewState::markdown("", cx).hit_testable(true));
        let observation = cx.observe(&text, |this, _, cx| {
            if this.pending_heading.is_some() || this.pending_place.is_some() {
                cx.notify();
            }
        });
        Self {
            extensions: extensions(&renderers, text.downgrade()),
            renderers,
            text,
            plain: None,
            images: Arc::new(document.images.clone()),
            document: Arc::new(document),
            find: None,
            warned: None,
            outline_visible: false,
            rail_hovered: false,
            current_heading: None,
            scrolled_selection: None,
            available_width: Pixels::MAX,
            pending_heading: None,
            pending_place: None,
            marked: None,
            _marking: Task::ready(()),
            target: None,
            layout: None,
            restoring: None,
            locating: Task::ready(()),
            filled: false,
            opening_requested: false,
            _observation: observation,
        }
    }

    pub fn document(&self) -> &Arc<Document> {
        &self.document
    }

    /// 长文档先显示开头，再在后台解析全文。
    fn fill(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.document.plain {
            return self.fill_plain(window, cx);
        }
        let document = self.document.clone();
        let shown = self.text.read(cx).rendered_text().source().len();
        match document.opening(OPENING_BYTES) {
            Some(opening)
                if shown == 0 && self.pending_heading.is_none() && self.pending_place.is_none() =>
            {
                if !self.opening_requested {
                    self.opening_requested = true;
                    self.text.update(cx, |text, cx| text.set_text(opening, cx));
                }
                // 等开头显示后再替换为全文。
                cx.on_next_frame(window, Self::fill);
            }
            _ if !self.filled => {
                self.filled = true;
                self.text
                    .update(cx, |text, cx| text.set_text(&document.display, cx));
            }
            _ => {}
        }
    }

    /// 至少已显示文档的开头。
    pub fn has_content(&self, cx: &App) -> bool {
        self.document.display.is_empty()
            || self.plain.is_some()
            || !self.text.read(cx).rendered_text().source().is_empty()
    }

    pub fn scroll_by(&mut self, distance: Pixels, cx: &mut Context<Self>) {
        if let Some(plain) = &self.plain {
            return plain.update(cx, |plain, cx| {
                plain.scroll_by_y_f64(-f64::from(distance), cx);
            });
        }
        self.text.update(cx, |text, cx| {
            text.list_state().scroll_by(distance);
            cx.notify();
        });
    }

    /// 后台解析完成，当前内容可以显示。
    pub fn is_ready(&self, cx: &App) -> bool {
        if self.document.plain {
            return self.filled;
        }
        self.text.read(cx).rendered_text().source() == self.document.display
    }

    /// 替换内容并保留阅读位置，用于外部修改或重命名后的刷新。
    pub fn set_document(&mut self, document: Document, cx: &mut Context<Self>) {
        self.renderers.identify(&document.id);
        self.renderers.prepare(document.interactive_limit);
        self.images = Arc::new(document.images.clone());
        if self.filled && document.display != self.document.display {
            let mut place = self
                .pending_place
                .take()
                .or_else(|| self.place(cx).map(Pending::Restore));
            if let Some(place) = &mut place {
                place.rename(&document.id.path);
            }
            self.marked = None;
            self.target = None;
            self.restoring = None;
            self.pending_place = place;
            if document.plain {
                self.filled = false;
                self.text.update(cx, |text, cx| text.set_text("", cx));
            } else {
                self.plain = None;
                self.text
                    .update(cx, |text, cx| text.set_text(&document.display, cx));
            }
        }
        self.document = Arc::new(document);
        self.search(cx);
        cx.notify();
    }

    /// 用户主动跳到标题；跳转前的位置进入历史记录。
    pub fn jump_to_heading(&mut self, fragment: &str, cx: &mut Context<Self>) -> bool {
        let place = self.place(cx);
        let found = self.go_to_heading(fragment, cx);
        if let Some(place) = place.filter(|_| found) {
            cx.emit(ReaderEvent::Jumped(place.into()));
        }
        found
    }

    /// 滚动到标题；文档仍在后台解析时，解析完成后再滚动。
    pub fn go_to_heading(&mut self, fragment: &str, cx: &mut Context<Self>) -> bool {
        self.cancel_scroll();
        if fragment.is_empty() {
            self.target = Some(0);
            self.scroll_into_view(0..0, cx);
            return true;
        }
        if self.document.heading(fragment).is_none() {
            return false;
        }
        self.pending_heading = Some(fragment.to_owned());
        cx.notify();
        true
    }

    fn reveal_pending_heading(&mut self, cx: &mut Context<Self>) {
        let Some(range) = self
            .pending_heading
            .as_ref()
            .and_then(|fragment| self.document.heading(fragment))
            .map(|heading| heading.range.clone())
        else {
            return;
        };
        let rendered = self.text.read(cx).rendered_text();
        if rendered.source() != self.document.display {
            return;
        }
        self.pending_heading = None;
        self.target = Some(range.start);
        if let Some(range) = rendered.range_for_source(range) {
            // 滚动只保证目标可见；从末尾往回滚才能让标题停在顶部。
            let list = self.text.read(cx).list_state();
            list.scroll_to(ListOffset {
                item_ix: list.item_count(),
                offset_in_item: Pixels::ZERO,
            });
            self.scroll_into_view(range.start..range.start, cx);
        }
    }

    fn scroll_into_view(&mut self, range: Range<usize>, cx: &mut Context<Self>) {
        if let Some(plain) = &self.plain {
            return plain.update(cx, |plain, cx| {
                plain.set_selected_range(range.start..range.start, cx);
            });
        }
        self.text.update(cx, |text, cx| {
            // 范围来自当前文本；解析结果恰好更新时放弃这次滚动即可。
            let _ = text.reveal_range(range, cx);
        });
    }

    pub fn copy_markdown(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (_, markdown) = self.selected_content(cx);
        if markdown.is_empty() {
            return;
        }
        if self.has_answers(&markdown) && self.warned.as_ref() != Some(&markdown) {
            self.warned = Some(markdown);
            self.report(
                "选区原文含有自测答案，尚未复制。再按一次 Ctrl+Shift+C 复制。",
                window,
                cx,
            );
            return;
        }
        self.warned = None;
        cx.write_to_clipboard(ClipboardItem::new_string(markdown));
    }

    pub fn ask_ai(&mut self, cx: &mut Context<Self>) {
        let quote = self.quote(cx);
        cx.emit(ReaderEvent::AskAi(quote.map(Box::new)));
    }

    /// 选区内容。优先引用原文；选区无法对应到原文时引用纯文本。
    pub fn quote(&self, cx: &App) -> Option<Quote> {
        self.selected_source_range(cx)
            .filter(|range| !self.document.source[range.clone()].trim().is_empty())
            .and_then(|range| {
                Quote::visible(&self.document, range, |fence| {
                    let start = self.document.display_offset(fence.range.start);
                    self.renderers.visible_text(start, &fence.code)
                })
            })
            .or_else(|| {
                let text = self.selected_text(cx);
                (!text.trim().is_empty()).then(|| Quote::plain(&text))
            })
    }

    /// 选区的纯文本与原文。
    fn selected_content(&self, cx: &App) -> (String, String) {
        let markdown = self
            .selected_source_range(cx)
            .map(|range| self.document.source[range].to_owned());
        (self.selected_text(cx), markdown.unwrap_or_default())
    }

    fn selected_text(&self, cx: &App) -> String {
        match &self.plain {
            Some(plain) => plain.read(cx).selected_text().to_string(),
            None => blocks::expand(&self.text.read(cx).selected_text()),
        }
    }

    /// 复制选区原文前是否需要提示；纯文本中的答案本来就可见。
    fn has_answers(&self, markdown: &str) -> bool {
        !self.document.plain && contains_answers(markdown)
    }

    /// 当前选区对应的原文范围。
    pub fn selected_source_range(&self, cx: &App) -> Option<Range<usize>> {
        if let Some(plain) = &self.plain {
            let range = plain.read(cx).selected_range();
            return (self.filled && !range.is_empty()).then_some(range);
        }
        let text = self.text.read(cx);
        if text.rendered_text().source() != self.document.display {
            return None;
        }
        let range = self.document.source_range(text.selected_source_range()?);
        self.document.source.get(range.clone())?;
        (!range.is_empty()).then_some(range)
    }

    /// 由外层在渲染前提供；不触发通知。
    /// 作为预览使用时，标明内容与正在编辑的原文不一致。
    pub fn set_outdated(&mut self, outdated: bool, cx: &mut Context<Self>) {
        self.renderers.set_outdated(outdated);
        cx.notify();
    }

    pub fn set_available_width(&mut self, width: Pixels) {
        self.available_width = width;
    }

    /// 与目录并排后正文过窄时，目录改为浮在正文上。
    fn outline_floats(&self) -> bool {
        self.available_width < COMPACT_WIDTH + OUTLINE_WIDTH
    }

    /// 关闭最上层的浮动界面；没有可关闭的内容时返回 `false`。
    pub fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.outline_visible && self.outline_floats() {
            self.toggle_outline(cx);
        } else if self.find.is_some() {
            self.close_find(window, cx);
        } else {
            return false;
        }
        true
    }

    pub fn toggle_outline(&mut self, cx: &mut Context<Self>) {
        self.outline_visible = !self.outline_visible;
        cx.notify();
    }

    pub fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let origin = self.place(cx);
        let find = self.find.get_or_insert_with(|| {
            let input = cx.new(|cx| InputState::new(window, cx).placeholder("在文档中查找"));
            let subscription =
                cx.subscribe_in(&input, window, |this, _, event, _, cx| match event {
                    InputEvent::Change => this.search(cx),
                    InputEvent::PressEnter { shift: false, .. } => this.step_match(1, cx),
                    _ => {}
                });
            FindBar {
                input,
                matches: Vec::new(),
                current: 0,
                origin,
                _subscription: subscription,
            }
        });
        find.input.update(cx, |input, cx| input.focus(window, cx));
        cx.notify();
    }

    fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.find = None;
        self.highlight(cx);
        window.focus(&self.focus_handle(cx), cx);
        cx.notify();
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        let Some(find) = &mut self.find else { return };
        let query = find.input.read(cx).value();
        find.matches = if self.document.plain {
            find_matches(&self.document.source, &query, MAX_MATCHES)
        } else {
            let rendered = self.text.read(cx).rendered_text();
            find_matches(rendered.as_str(), &query, MAX_MATCHES)
        };
        find.current = 0;
        self.show_match(cx);
    }

    pub fn step_match(&mut self, offset: isize, cx: &mut Context<Self>) {
        let Some(find) = &mut self.find else { return };
        if find.matches.is_empty() {
            return;
        }
        let count = find.matches.len() as isize;
        find.current = (find.current as isize + offset).rem_euclid(count) as usize;
        self.show_match(cx);
    }

    fn show_match(&mut self, cx: &mut Context<Self>) {
        self.highlight(cx);
        let Some(find) = &mut self.find else { return };
        let Some(range) = find.matches.get(find.current).cloned() else {
            return;
        };
        if let Some(origin) = find.origin.take() {
            cx.emit(ReaderEvent::Jumped(origin.into()));
        }
        self.cancel_scroll();
        self.target = if self.document.plain {
            Some(range.start)
        } else {
            place::source_offset(&self.text.read(cx).rendered_text(), range.start)
        };
        self.scroll_into_view(range, cx);
        if let Some(offset) = self.target {
            self.place_at(offset, MATCH_TOP, cx);
        }
    }

    /// 标出查找匹配与刚回跳到的引用。
    fn highlight(&mut self, cx: &mut Context<Self>) {
        let theme = cx.theme();
        let (warning, accent) = (theme.warning, theme.ring);
        let matches = self.find.iter().flat_map(|find| {
            find.matches.iter().enumerate().map(move |(index, range)| {
                let opacity = if index == find.current { 0.65 } else { 0.25 };
                (range.clone(), warning.opacity(opacity))
            })
        });
        let marked = self
            .marked
            .iter()
            .map(|range| (range.clone(), accent.opacity(0.3)));
        let highlights: Vec<_> = matches.chain(marked).collect();
        if self.document.plain {
            return self.highlight_plain(highlights, cx);
        }
        let highlights: Vec<_> = highlights
            .into_iter()
            .map(|(range, color)| RangeHighlight::new(range, color))
            .collect();
        self.text.update(cx, |text, cx| {
            // 解析结果刚好更新时范围可能失效，下一次输入会重新查找。
            if text.set_range_highlights(highlights, cx).is_err() {
                text.clear_range_highlights(cx);
            }
        });
        cx.notify();
    }

    fn render_find(&self, find: &FindBar, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (title_bar, border, muted) = {
            let theme = cx.theme();
            (theme.title_bar, theme.border, theme.muted_foreground)
        };
        let none = find.matches.is_empty();
        let status = find.status(cx);
        let status_tone = if status == "无结果" {
            Tone::Danger
        } else {
            Tone::Neutral
        };
        h_flex()
            .key_context(FIND_CONTEXT)
            .on_action(cx.listener(|this, _: &CloseFind, window, cx| this.close_find(window, cx)))
            .on_action(cx.listener(|this, _: &FindPrevious, _, cx| this.step_match(-1, cx)))
            .w_full()
            .flex_none()
            .px_4()
            .py_2()
            .gap_2()
            .items_center()
            .bg(title_bar.opacity(0.75))
            .border_b_1()
            .border_color(border)
            .child(
                Icon::new(IconName::Search)
                    .small()
                    .flex_none()
                    .text_color(muted),
            )
            .child(Input::new(&find.input).small().max_w(px(320.)))
            .children((!status.is_empty()).then(|| surface::badge(status, status_tone, cx)))
            .child(surface::hairline_v(cx))
            .child(
                Button::new("find-previous")
                    .ghost()
                    .small()
                    .icon(IconName::ChevronUp)
                    .tooltip("上一个（Shift+F3）")
                    .disabled(none)
                    .on_click(cx.listener(|this, _, _, cx| this.step_match(-1, cx))),
            )
            .child(
                Button::new("find-next")
                    .ghost()
                    .small()
                    .icon(IconName::ChevronDown)
                    .tooltip("下一个（F3）")
                    .disabled(none)
                    .on_click(cx.listener(|this, _, _, cx| this.step_match(1, cx))),
            )
            .child(
                Button::new("find-close")
                    .ghost()
                    .small()
                    .icon(IconName::Close)
                    .tooltip("关闭（Esc）")
                    .on_click(cx.listener(|this, _, window, cx| this.close_find(window, cx))),
            )
    }

    fn render_outline(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (border, background, muted, title_bar) = {
            let theme = cx.theme();
            (
                theme.border,
                theme.background,
                theme.muted_foreground,
                theme.title_bar,
            )
        };
        let headings = &self.document.headings;
        let heading_count = headings.len();
        let label = if self.document.plain {
            "纯文本没有目录"
        } else if headings.is_empty() {
            "没有标题"
        } else {
            "目录"
        };
        v_flex()
            .w(OUTLINE_WIDTH)
            .h_full()
            .flex_none()
            .bg(title_bar.opacity(0.35))
            .border_l_1()
            .border_color(border)
            .when(self.outline_floats(), |this| {
                this.absolute()
                    .top_0()
                    .right_0()
                    .occlude()
                    .bg(background)
                    .shadow_lg()
            })
            .child(
                h_flex()
                    .w_full()
                    .px_3()
                    .py_2()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .border_b_1()
                    .border_color(border)
                    .child(
                        h_flex()
                            .gap_1p5()
                            .items_center()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(muted)
                                    .child(label),
                            )
                            .when(!self.document.plain && heading_count > 0, |this| {
                                this.child(surface::count_pill(heading_count, Tone::Neutral, cx))
                            }),
                    )
                    .child(
                        Button::new("close-outline")
                            .ghost()
                            .xsmall()
                            .icon(IconName::Close)
                            .tooltip("收起目录")
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_outline(cx))),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .py_1()
                    .child(self.render_headings(cx)),
            )
    }

    fn render_headings(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let headings = &self.document.headings;
        uniform_list(
            "outline",
            headings.len(),
            cx.processor(|this, range: Range<usize>, _, cx| {
                let theme = cx.theme();
                range
                    .map(|index| {
                        let heading = &this.document.headings[index];
                        let active = this.current_heading == Some(index);
                        h_flex()
                            .id(index)
                            .relative()
                            .h(px(28.))
                            .w_full()
                            .pl(px(12.) * f32::from(heading.level - 1) + px(10.))
                            .pr_2()
                            .items_center()
                            .text_sm()
                            .rounded(px(4.))
                            .cursor_pointer()
                            .map(|this| {
                                if active {
                                    this.bg(theme.primary.opacity(0.08))
                                        .text_color(theme.primary)
                                        .font_weight(FontWeight::MEDIUM)
                                        .child(
                                            div()
                                                .absolute()
                                                .left_0()
                                                .top(px(5.))
                                                .bottom(px(5.))
                                                .w(px(2.))
                                                .rounded_full()
                                                .bg(theme.primary),
                                        )
                                } else {
                                    this.text_color(theme.muted_foreground).hover(|style| {
                                        style
                                            .bg(theme.foreground.opacity(0.05))
                                            .text_color(theme.foreground)
                                    })
                                }
                            })
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .child(SharedString::from(heading.title.clone())),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let slug = this.document.headings[index].slug.clone();
                                this.jump_to_heading(&slug, cx);
                                if this.outline_floats() {
                                    this.outline_visible = false;
                                }
                            }))
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .size_full()
        .px_2()
    }

    fn render_text(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let images = self.images.clone();
        let reader = cx.weak_entity();
        let style = ReadingStyle::global(cx);
        style
            .apply(TextView::new(&self.text))
            .style(style.text())
            .pt_4()
            // 给滚动条留出位置，避免遮住代码块按钮。
            .pr_4()
            .selectable(true)
            .scrollable(true)
            .markdown_extensions(self.extensions.clone())
            .image_source(move |url| images.get(url.as_ref()).cloned().unwrap_or_default().into())
            .code_block_actions({
                let explain = self.renderers.is_enabled();
                move |block, window, cx| code_block_actions(block, explain, window, cx)
            })
            .link_tooltip(|url, window, cx| Tooltip::new(link_description(url)).build(window, cx))
            .on_link_click(move |url, _, window, cx| {
                let (url, new_tab) = (url.clone(), window.modifiers().control);
                let _ = reader.update(cx, |_, cx| cx.emit(ReaderEvent::OpenLink { url, new_tab }));
            })
    }
}

impl Focusable for Reader {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        match &self.plain {
            Some(plain) => plain.focus_handle(cx),
            None => self.text.read(cx).focus_handle().clone(),
        }
    }
}

impl Render for Reader {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.filled {
            cx.on_next_frame(window, Self::fill);
        }
        self.keep_place(window, cx);
        self.current_heading = self.heading_at_top(cx);
        if self.pending_heading.is_some() {
            // 列表至少布局一次后才能滚动。
            cx.on_next_frame(window, |this, _, cx| this.reveal_pending_heading(cx));
        }
        let focus = self.focus_handle(cx);
        let reader = cx.weak_entity();
        v_flex()
            .size_full()
            .when_some(self.find.as_ref(), |this, find| {
                this.child(self.render_find(find, cx))
            })
            .when(self.document.plain, |this| {
                this.child(self.plain_notice(cx))
            })
            .child(
                h_flex()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .items_start()
                    .child(
                        div()
                            // 图片随阅读器一起释放。
                            .image_cache(retain_all("reader-images"))
                            .id("reader")
                            .relative()
                            .flex()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .justify_center()
                            .map(|this| {
                                if self.available_width < COMPACT_WIDTH {
                                    this.pl_4()
                                } else {
                                    this.px_6()
                                }
                            })
                            .child(self.scroll_monitor(cx))
                            .child(
                                div()
                                    .size_full()
                                    .max_w(ReadingStyle::global(cx).max_width)
                                    .capture_action(blocks::copy_selection)
                                    .map(|this| match &self.plain {
                                        Some(plain) => this.child(Self::render_plain(plain, cx)),
                                        None => this.child(self.render_text(cx)),
                                    }),
                            )
                            .child(self.render_overflow_hints(cx))
                            .children(self.render_rail(cx))
                            .children(self.render_selection_bar(cx))
                            .context_menu(move |menu, _, cx| {
                                // 点击菜单会清除选区，因此在打开时取出内容。
                                let (plain, markdown) = reader
                                    .upgrade()
                                    .map(|reader| reader.read(cx).selected_content(cx))
                                    .unwrap_or_default();
                                let quote = reader
                                    .upgrade()
                                    .and_then(|reader| reader.read(cx).quote(cx));
                                let target = reader.clone();
                                let label = if quote.is_some() {
                                    "就选区询问 AI"
                                } else {
                                    "就当前文档询问 AI"
                                };
                                let answers = reader
                                    .upgrade()
                                    .is_some_and(|reader| reader.read(cx).has_answers(&markdown));
                                let copy_markdown = if answers {
                                    "复制为 Markdown（含自测答案）"
                                } else {
                                    "复制为 Markdown"
                                };
                                menu.item(PopupMenuItem::new(label).on_click(move |_, _, cx| {
                                    let quote = quote.clone();
                                    let _ = target.update(cx, |_, cx| {
                                        cx.emit(ReaderEvent::AskAi(quote.map(Box::new)));
                                    });
                                }))
                                .separator()
                                .item(copy_item("复制", plain))
                                .item(copy_item(copy_markdown, markdown))
                                .separator()
                                .action_context(focus.clone())
                                .menu("全选", Box::new(SelectAll))
                            }),
                    )
                    .when(self.outline_visible, |this| {
                        this.child(self.render_outline(cx))
                    }),
            )
    }
}

fn copy_item(label: &'static str, content: String) -> PopupMenuItem {
    PopupMenuItem::new(label)
        .disabled(content.is_empty())
        .on_click(move |_, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(content.clone()));
        })
}

pub fn outline_button(reader: &Entity<Reader>, cx: &App) -> Button {
    let target = reader.downgrade();
    Button::new("toggle-outline")
        .ghost()
        .icon(IconName::BookOpen)
        .tooltip("目录（Ctrl+Shift+O）")
        .selected(reader.read(cx).outline_visible)
        .on_click(move |_, _, cx| {
            let _ = target.update(cx, |reader, cx| reader.toggle_outline(cx));
        })
}

/// `explain` 为 `true` 时，说明 `tenon-ui` 代码块为何没有显示为组件。
pub(crate) fn code_block_actions(
    block: &CodeBlock,
    explain: bool,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement + use<> {
    let code = block.code();
    h_flex()
        .gap_1()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .map(|this| match block.lang() {
            Some(language) if explain && language == LANGUAGE => {
                let problem = blocks::problem(&code);
                let open = window.use_keyed_state("problem-open", cx, |_, _| false);
                let expanded = *open.read(cx);
                let label = match interactive::declared(&code) {
                    Some(kind) => format!("{}组件未显示", kind.label),
                    None => "组件未显示".to_owned(),
                };
                this.child(
                    h_flex()
                        .id("problem")
                        // 按钮区浮在代码上方，底色避免文字重叠。
                        .px_1()
                        .rounded(cx.theme().radius)
                        .bg(cx.theme().background)
                        .gap_1()
                        .text_color(cx.theme().warning)
                        .child(Icon::new(IconName::TriangleAlert).xsmall())
                        .child(if expanded {
                            format!("{label}：{problem}")
                        } else {
                            label
                        })
                        .on_click(move |_, _, cx| {
                            open.update(cx, |open, cx| {
                                *open = !*open;
                                cx.notify();
                            });
                        })
                        .tooltip(move |window, cx| Tooltip::new(problem.clone()).build(window, cx)),
                )
            }
            language => this.children(language),
        })
        .child(
            Button::new("copy-code")
                .ghost()
                .xsmall()
                .icon(IconName::Copy)
                .tooltip("复制代码")
                .on_click(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(code.to_string()));
                }),
        )
}

fn link_description(url: &SharedString) -> SharedString {
    use tenon_core::links::{WIKI_SCHEME, decode};
    match url.strip_prefix(WIKI_SCHEME) {
        Some(target) => format!("[[{}]]", decode(target)).into(),
        None => url.clone(),
    }
}

fn extensions(renderers: &BlockRenderers, text: WeakEntity<TextViewState>) -> MarkdownExtensions {
    let text_view = text.clone();
    let mut extensions = MarkdownExtensions::default()
        .frontmatter()
        .raw_html(false)
        .block_parser(|node, _| {
            let markdown_ast::Node::Yaml(yaml) = node else {
                return None;
            };
            let value = SharedString::from(yaml.value.clone());
            Some(MarkdownNode::new(FRONT_MATTER, value.clone()).text(value))
        })
        .block_renderer(FRONT_MATTER, move |node, window, cx| {
            render_front_matter(node.as_text().to_owned().into(), &text_view, window, cx)
        });
    for (name, title) in CALLOUTS {
        extensions = extensions.block_surface(*name, |_, cx| render_callout(name, title, cx));
    }
    renderers.install(extensions, text)
}

fn render_front_matter(
    value: SharedString,
    text: &WeakEntity<TextViewState>,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement + use<> {
    let open = window.use_keyed_state("front-matter-open", cx, |_, _| false);
    let expanded = *open.read(cx);
    let text = text.clone();
    let theme = cx.theme();
    v_flex()
        .w_full()
        .pb_3()
        .gap_1p5()
        .text_sm()
        .text_color(theme.muted_foreground)
        .child(
            h_flex().child(
                Button::new("front-matter")
                    .outline()
                    .xsmall()
                    .icon(if expanded {
                        IconName::ChevronDown
                    } else {
                        IconName::ChevronRight
                    })
                    .label("文档属性")
                    .on_click(move |_, _, cx| {
                        open.update(cx, |open, cx| {
                            *open = !*open;
                            cx.notify();
                        });
                        let _ = text.update(cx, |text, cx| text.invalidate_inline_layout(cx));
                    }),
            ),
        )
        .when(expanded, |this| {
            this.child(
                div()
                    .w_full()
                    .px_3()
                    .py_2()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.title_bar.opacity(0.6))
                    .text_xs()
                    .font_family(theme.mono_font_family.clone())
                    .child(value),
            )
        })
}

fn render_callout(name: &str, title: &'static str, cx: &App) -> Div {
    let theme = cx.theme();
    let (color, icon) = match name {
        "tip" | "hint" | "success" => (theme.success, IconName::CircleCheck),
        "warning" | "caution" | "attention" | "question" => {
            (theme.warning, IconName::TriangleAlert)
        }
        "danger" | "error" | "failure" | "bug" => (theme.danger, IconName::CircleX),
        _ => (theme.info, IconName::Info),
    };
    v_flex()
        .px_4()
        .py_3()
        .rounded(theme.radius)
        .border_l_4()
        .border_color(color)
        .bg(color.opacity(0.08))
        .child(
            h_flex()
                .pb_1()
                .gap_2()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color)
                .child(Icon::new(icon).small())
                .child(title),
        )
}
