use std::{
    path::Path,
    sync::{Arc, OnceLock},
};

use gpui_kit::{
    component::{
        ActiveTheme as _, IconName, Sizable as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        h_flex, v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use tenon_ai::context::{Budget, CONFIRM_BYTES, DocumentContext, LIMIT_BYTES, preview};
use tenon_core::{
    anchor::{DocumentId, Located, Revision, TextAnchor},
    interactive::visible_text,
    markdown::Document,
};

use super::{Assistant, AssistantEvent};
use crate::quote::Quote;

/// 每次展开预览增加的字数。
const EXPAND_CHARS: usize = 2_000;
const EXCERPT_CHARS: usize = 40;

/// 组件已换成未操作时可见的文字。
#[derive(Clone)]
struct FullText {
    text: Arc<str>,
    characters: usize,
}

/// 等待用户确认后随下一个问题发送的文档内容。
#[derive(Clone)]
pub(super) struct Attachment {
    id: DocumentId,
    document: Arc<Document>,
    /// 附带全文时发送的内容，勾选后才计算。
    full_text: OnceLock<FullText>,
    quote: Option<Quote>,
    include_document: bool,
    /// 预览展开到的字节数。
    shown: usize,
    /// 文件已修改，等待用户选择保留或更新。
    latest: Option<Arc<Document>>,
    /// 用户选择保留引用时，文件的修订。
    kept: Option<Revision>,
    update_error: Option<&'static str>,
}

impl Attachment {
    fn new(document: Arc<Document>, quote: Option<Quote>) -> Self {
        Self {
            shown: quote
                .as_ref()
                .map_or(0, |quote| preview(quote.text()).len()),
            id: document.id.clone(),
            full_text: OnceLock::new(),
            document,
            quote,
            include_document: false,
            latest: None,
            kept: None,
            update_error: None,
        }
    }

    fn full_text(&self) -> Option<&FullText> {
        self.include_document.then(|| {
            self.full_text.get_or_init(|| {
                let whole = 0..self.document.source.len();
                let text: Arc<str> = visible_text(&self.document, whole, |_| None).into();
                FullText {
                    characters: text.chars().count(),
                    text,
                }
            })
        })
    }

    #[cfg(test)]
    pub fn has_computed_full_text(&self) -> bool {
        self.full_text.get().is_some()
    }

    #[cfg(test)]
    pub fn include_document(&mut self) {
        self.include_document = true;
    }

    fn context(&self) -> DocumentContext {
        DocumentContext {
            path: self.path(),
            selection: self.quote.as_ref().map(|quote| quote.text().to_owned()),
            document: self.full_text().map(|full| full.text.to_string()),
        }
    }

    fn path(&self) -> String {
        self.id.path.display().to_string()
    }

    pub fn anchor(&self) -> Option<&TextAnchor> {
        self.quote.as_ref()?.anchor()
    }

    /// 文件名与所在小节。
    fn source_label(&self) -> String {
        match self.anchor().and_then(TextAnchor::heading) {
            Some(heading) => format!("{} › {heading}", self.path()),
            None => self.path(),
        }
    }

    fn is_folded(&self) -> bool {
        self.quote
            .as_ref()
            .is_some_and(|quote| self.shown < quote.text().len())
    }

    fn set_quote(&mut self, document: Arc<Document>, quote: Option<Quote>) {
        *self = Self {
            include_document: self.include_document,
            ..Self::new(document, quote)
        };
    }

    fn document_changed(&mut self, document: &Arc<Document>) {
        if self.id != document.id || self.kept == Some(document.revision) {
            return;
        }
        self.update_error = None;
        self.latest = (self.document.revision != document.revision).then(|| document.clone());
    }

    fn rename(&mut self, from: &Path, to: &Path) {
        let Ok(rest) = self.id.path.strip_prefix(from) else {
            return;
        };
        self.id.path = if rest.as_os_str().is_empty() {
            to.to_owned()
        } else {
            to.join(rest)
        };
        if let Some(anchor) = self.quote.as_mut().and_then(Quote::anchor_mut) {
            anchor.rename(&self.id.path);
        }
    }
}

/// 下一个问题附带的全部引用。
#[derive(Default)]
pub(super) struct Draft {
    pub attachments: Vec<Attachment>,
    /// 用户按下发送，但引用较大，正在等待再次确认。
    confirming: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Volume {
    characters: usize,
    bytes: usize,
}

impl Draft {
    /// 已勾选附上的全文的总字节数。
    pub fn attached_document_len(&self) -> Option<usize> {
        self.attachments
            .iter()
            .filter_map(Attachment::full_text)
            .map(|full| full.text.len())
            .reduce(|total, length| total + length)
    }

    pub fn volume(&self) -> Volume {
        let mut volume = Volume::default();
        for attachment in &self.attachments {
            if let Some(quote) = &attachment.quote {
                volume.characters += quote.characters();
                volume.bytes += quote.text().len();
            }
            if let Some(full) = attachment.full_text() {
                volume.characters += full.characters;
                volume.bytes += full.text.len();
            }
        }
        volume
    }

    #[cfg(test)]
    pub fn is_confirming(&self) -> bool {
        self.confirming
    }

    pub fn budget(&self) -> Budget {
        Budget::of(self.volume().bytes)
    }

    pub fn is_stale(&self) -> bool {
        self.attachments.iter().any(|item| item.latest.is_some())
    }

    pub fn contexts(&self) -> Vec<DocumentContext> {
        self.attachments.iter().map(Attachment::context).collect()
    }

    fn add(&mut self, document: Arc<Document>, quote: Option<Quote>) {
        let same = |item: &&mut Attachment| item.id == document.id;
        match quote {
            None if self.attachments.iter_mut().any(|item| same(&item)) => return,
            Some(_) if self.attachments.iter().any(|item| item.quote == quote) => return,
            Some(_) => {
                // 先前只附带了文件路径。
                if let Some(empty) = self
                    .attachments
                    .iter_mut()
                    .filter(same)
                    .find(|item| item.quote.is_none())
                {
                    empty.set_quote(document, quote);
                    return;
                }
            }
            None => {}
        }
        self.attachments.push(Attachment::new(document, quote));
    }
}

fn kibibytes(bytes: usize) -> String {
    if bytes < 1024 {
        format!("{bytes} 字节")
    } else {
        format!("{:.1} KiB", bytes as f64 / 1024.)
    }
}

impl std::fmt::Display for Volume {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "{} 字，{}",
            self.characters,
            kibibytes(self.bytes)
        )
    }
}

impl Assistant {
    /// 把选区或文档加入草稿，不发送。
    pub fn attach(
        &mut self,
        document: Arc<Document>,
        quote: Option<Quote>,
        cx: &mut Context<Self>,
    ) {
        self.draft.add(document, quote);
        self.focus_requested = true;
        self.draft_changed(cx);
    }

    /// 草稿引用的文件，相对工作区根目录。
    pub fn attached_documents(&self) -> impl Iterator<Item = &DocumentId> {
        self.draft.attachments.iter().map(|item| &item.id)
    }

    /// 工作区中的文件已修改；`document` 是新的内容。
    pub fn document_changed(&mut self, document: &Arc<Document>, cx: &mut Context<Self>) {
        for attachment in &mut self.draft.attachments {
            attachment.document_changed(document);
        }
        self.draft_changed(cx);
    }

    /// 路径相对工作区根目录。
    pub fn document_renamed(&mut self, from: &Path, to: &Path, cx: &mut Context<Self>) {
        let sent = self.sent.values_mut().flatten();
        for attachment in self.draft.attachments.iter_mut().chain(sent) {
            attachment.rename(from, to);
        }
        cx.notify();
    }

    /// 引用、问题或提供方变化后，先前的确认失效。
    pub(super) fn draft_changed(&mut self, cx: &mut Context<Self>) {
        self.draft.confirming = false;
        cx.notify();
    }

    /// 可以立即发送时返回 `true`；否则显示原因或请求确认。
    pub(super) fn check_draft(&mut self, cx: &mut Context<Self>) -> bool {
        if self.draft.is_stale() {
            return false;
        }
        match self.draft.budget() {
            Budget::Ready => true,
            Budget::NeedsConfirmation => {
                self.draft.confirming = true;
                cx.notify();
                false
            }
            Budget::Exceeded => false,
        }
    }

    /// 把已发送的问题与引用放回草稿，由用户检查后重新发送。
    pub(super) fn edit_again(
        &mut self,
        index: usize,
        prompt: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.draft.attachments = self.sent.get(&index).cloned().unwrap_or_default();
        self.input
            .update(cx, |input, cx| input.set_value(prompt, window, cx));
        self.focus_input(window, cx);
        self.draft_changed(cx);
    }

    pub(super) fn remove_attachment(&mut self, index: usize, cx: &mut Context<Self>) {
        if index < self.draft.attachments.len() {
            self.draft.attachments.remove(index);
        }
        self.draft_changed(cx);
    }

    pub(super) fn keep_quote(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(item) = self.draft.attachments.get_mut(index) {
            item.kept = item.latest.take().map(|item| item.revision);
        }
        self.draft_changed(cx);
    }

    pub(super) fn update_quote(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(attachment) = self.draft.attachments.get_mut(index) else {
            return;
        };
        let Some(latest) = attachment.latest.clone() else {
            return;
        };
        let Some(quote) = &attachment.quote else {
            attachment.set_quote(latest, None);
            return self.draft_changed(cx);
        };
        let Some(anchor) = quote.anchor().cloned() else {
            attachment.update_error = Some("无法确认这段文字的位置，请重新选择");
            return cx.notify();
        };
        let document = latest.clone();
        self._update = cx.spawn(async move |this, cx| {
            let (located, anchor) = cx
                .background_spawn(async move { (anchor.locate(&document), anchor) })
                .await;
            let _ = this.update(cx, |this, cx| {
                // 查找期间草稿或文件可能又有变化。
                let Some(attachment) = this.draft.attachments.iter_mut().find(|item| {
                    item.anchor() == Some(&anchor)
                        && item
                            .latest
                            .as_ref()
                            .is_some_and(|current| current.revision == latest.revision)
                }) else {
                    return;
                };
                match located {
                    Located::Found(range) => {
                        let quote = Quote::new(&latest, range);
                        attachment.set_quote(latest, quote);
                    }
                    Located::Ambiguous => {
                        attachment.update_error = Some("有多处相同内容，请重新选择");
                    }
                    Located::Missing => {
                        attachment.update_error = Some("原文已改写或删除，请重新选择");
                    }
                }
                this.draft_changed(cx);
            });
        });
    }

    pub(super) fn quote_preview_only(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(attachment) = self.draft.attachments.get_mut(index) else {
            return;
        };
        let Some(quote) = &attachment.quote else {
            return;
        };
        let length = preview(quote.text()).len();
        let shortened = quote.shortened(&attachment.document, length);
        attachment.set_quote(attachment.document.clone(), shortened);
        self.draft_changed(cx);
    }

    pub(super) fn render_draft(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        if self.draft.attachments.is_empty() {
            return None;
        }
        let recipient = self.provider().map_or("AI", |item| item.name());
        let volume = self.draft.volume();
        let exceeded = self.draft.budget() == Budget::Exceeded;
        let items: Vec<_> = (0..self.draft.attachments.len())
            .map(|index| {
                self.render_attachment(index, exceeded, cx)
                    .into_any_element()
            })
            .collect();
        let theme = cx.theme();
        Some(
            v_flex()
                .w_full()
                .gap_2()
                .text_xs()
                .child(format!("将发送给 {recipient}：{volume}"))
                .child(
                    v_flex()
                        .id("draft")
                        .w_full()
                        .max_h(px(240.))
                        .overflow_y_scroll()
                        .gap_2()
                        .children(items),
                )
                .when(exceeded, |this| {
                    this.child(div().text_color(theme.danger).child(format!(
                        "引用超过 {} 上限，不会发送。请移除引用、取消全文，或只引用预览片段。",
                        kibibytes(LIMIT_BYTES)
                    )))
                })
                .when(self.draft.confirming, |this| {
                    this.child(
                        v_flex()
                            .w_full()
                            .p_2()
                            .gap_2()
                            .rounded(theme.radius)
                            .border_1()
                            .border_color(theme.warning)
                            .child(format!(
                                "引用超过 {}。将发送完整引用（{volume}）给 {recipient}。",
                                kibibytes(CONFIRM_BYTES)
                            ))
                            .child(
                                h_flex()
                                    .gap_2()
                                    .child(
                                        Button::new("cancel-send")
                                            .small()
                                            .label("返回修改")
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.draft_changed(cx);
                                                this.focus_input(window, cx);
                                            })),
                                    )
                                    .child(
                                        Button::new("confirm-send")
                                            .small()
                                            .label("继续发送")
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                // 确认之后引用、问题或提供方都没有变化。
                                                if this.draft.confirming {
                                                    this.send_now(window, cx);
                                                }
                                            })),
                                    ),
                            ),
                    )
                }),
        )
    }

    fn render_attachment(
        &self,
        index: usize,
        exceeded: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let attachment = &self.draft.attachments[index];
        let theme = cx.theme();
        let first = self
            .draft
            .attachments
            .iter()
            .position(|item| item.id == attachment.id)
            == Some(index);
        let folded = attachment.is_folded();
        v_flex()
            .w_full()
            .flex_none()
            .p_2p5()
            .gap_1p5()
            .rounded(px(8.))
            .border_1()
            .border_color(theme.border)
            .bg(theme.background)
            .child(
                h_flex()
                    .gap_1()
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::MEDIUM)
                            .child(attachment.source_label()),
                    )
                    .child(
                        Button::new(("remove-attachment", index))
                            .ghost()
                            .xsmall()
                            .icon(IconName::Close)
                            .tooltip("移除引用")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.remove_attachment(index, cx);
                            })),
                    ),
            )
            .children(attachment.quote.as_ref().map(|quote| {
                div()
                    .w_full()
                    .pl_2p5()
                    .border_l_2()
                    .border_color(theme.primary.opacity(0.45))
                    .text_color(theme.muted_foreground)
                    .child(quote.text()[..attachment.shown].to_owned())
            }))
            .when(folded, |this| {
                this.child(
                    h_flex()
                        .flex_wrap()
                        .gap_2()
                        .child("预览已折叠，发送内容不变")
                        .child(
                            Button::new(("expand", index))
                                .xsmall()
                                .label("展开")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.expand_preview(index, cx);
                                })),
                        )
                        .when(exceeded, |this| {
                            this.child(
                                Button::new(("preview-only", index))
                                    .xsmall()
                                    .label("只引用预览片段")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.quote_preview_only(index, cx);
                                    })),
                            )
                        }),
                )
            })
            .when(attachment.latest.is_some(), |this| {
                this.child(
                    h_flex()
                        .flex_wrap()
                        .gap_2()
                        .child(
                            div()
                                .text_color(theme.warning)
                                .child(attachment.update_error.unwrap_or("引用来自旧版本")),
                        )
                        .child(
                            Button::new(("keep-quote", index))
                                .xsmall()
                                .label("保留")
                                .tooltip("仍发送旧版本的内容")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.keep_quote(index, cx);
                                })),
                        )
                        .when(attachment.update_error.is_none(), |this| {
                            this.child(
                                Button::new(("update-quote", index))
                                    .xsmall()
                                    .label("更新")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.update_quote(index, cx);
                                    })),
                            )
                        }),
                )
            })
            .when(first, |this| {
                this.child(
                    Checkbox::new(("include-document", index))
                        .xsmall()
                        .label(match attachment.full_text() {
                            Some(full) => format!("附带全文（{}）", kibibytes(full.text.len())),
                            None => format!(
                                "附带全文（约 {}）",
                                kibibytes(attachment.document.source.len())
                            ),
                        })
                        .checked(attachment.include_document)
                        .on_click(cx.listener(move |this, checked: &bool, _, cx| {
                            if let Some(item) = this.draft.attachments.get_mut(index) {
                                item.include_document = *checked;
                            }
                            this.draft_changed(cx);
                        })),
                )
            })
    }

    fn expand_preview(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(attachment) = self.draft.attachments.get_mut(index)
            && let Some(quote) = &attachment.quote
        {
            let rest = &quote.text()[attachment.shown..];
            attachment.shown += rest
                .char_indices()
                .nth(EXPAND_CHARS)
                .map_or(rest.len(), |(index, _)| index);
            cx.notify();
        }
    }

    /// 已发送的引用。点击后由应用回到原文。
    pub(super) fn render_sent(
        &self,
        index: usize,
        cx: &mut Context<Self>,
    ) -> Vec<impl IntoElement + use<>> {
        self.sent
            .get(&index)
            .into_iter()
            .flatten()
            .enumerate()
            .map(|(number, attachment)| {
                let label = match &attachment.quote {
                    Some(quote) => {
                        let text = quote.text().trim();
                        let line = text.lines().next().unwrap_or_default();
                        let mut excerpt: String = line.chars().take(EXCERPT_CHARS).collect();
                        if excerpt.len() < text.len() {
                            excerpt.push('…');
                        }
                        format!("{}：{excerpt}", attachment.source_label())
                    }
                    None => attachment.path(),
                };
                let anchor = attachment.anchor().cloned();
                h_flex()
                    .id(("reference", index * 1_000 + number))
                    .w_full()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .when_some(anchor, |this, anchor| {
                        this.cursor_pointer()
                            .text_color(cx.theme().link)
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.emit(AssistantEvent::OpenReference(anchor.clone().into()));
                            }))
                    })
                    .child(div().w_full().truncate().child(label))
            })
            .collect()
    }
}
