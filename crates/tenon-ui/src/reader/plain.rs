use gpui_kit::{
    component::{
        ActiveTheme as _, Icon, IconName, Sizable as _, h_flex,
        input::{TextDecoration, Textarea, TextareaState},
    },
    *,
};
use tenon_core::markdown::MAX_FORMATTED_BYTES;

use super::{
    Reader,
    place::{RESTORE_FRAMES, Viewpoint},
};
use crate::theme::ReadingStyle;

/// `offset` 处与视口顶部的距离；没有绘制时返回 `None`。
pub(super) fn top_of(plain: &TextareaState, offset: usize) -> Option<Pixels> {
    let bounds = plain.range_to_bounds(&(offset..offset))?;
    Some(bounds.top() - plain.input_bounds().top())
}

impl Reader {
    pub(super) fn fill_plain(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.filled {
            return;
        }
        let plain = self
            .plain
            .get_or_insert_with(|| cx.new(|cx| TextareaState::new(window, cx).context_menu(false)));
        let source = self.document.source.clone();
        plain.update(cx, |plain, cx| plain.set_value(source, window, cx));
        self.filled = true;
        self.search(cx);
        cx.notify();
    }

    pub(super) fn plain_viewpoint(&self, plain: &TextareaState) -> Option<Viewpoint> {
        let bounds = plain.input_bounds();
        let top = |offset| {
            let top = top_of(plain, offset)?;
            Some(Viewpoint { offset, top })
        };
        self.target
            .and_then(top)
            .filter(|target| target.top >= Pixels::ZERO && target.top < bounds.size.height)
            .or_else(|| {
                let corner = bounds.origin + point(px(1.), px(1.));
                top(plain.index_for_mouse_position(corner).0)
            })
    }

    pub(super) fn continue_restoring_plain(&mut self, cx: &mut Context<Self>) {
        let (Some(plain), Some(restore)) = (&self.plain, &mut self.restoring) else {
            return;
        };
        if restore.settled || restore.frames > RESTORE_FRAMES {
            self.restoring = None;
            return;
        }
        restore.frames += 1;
        let Viewpoint { offset, top } = restore.target;
        if let Some(current) = top_of(plain.read(cx), offset) {
            restore.settled = true;
            plain.update(cx, |plain, cx| {
                plain.scroll_by_y_f64(f64::from(top - current), cx);
                cx.notify();
            });
        } else if restore.frames == 1 {
            self.scroll_into_view(offset..offset, cx);
        }
        cx.notify();
    }

    pub(super) fn highlight_plain(
        &mut self,
        highlights: Vec<(std::ops::Range<usize>, Hsla)>,
        cx: &mut Context<Self>,
    ) {
        let decorations = highlights
            .into_iter()
            .map(|(range, color)| {
                let style = HighlightStyle {
                    background_color: Some(color),
                    ..HighlightStyle::default()
                };
                TextDecoration::new(range, style)
            })
            .collect();
        if let Some(plain) = &self.plain {
            plain.update(cx, |plain, cx| plain.set_decorations(decorations, cx));
        }
        cx.notify();
    }

    pub(super) fn render_plain(
        plain: &Entity<TextareaState>,
        cx: &App,
    ) -> impl IntoElement + use<> {
        ReadingStyle::global(cx)
            .apply(Textarea::new(plain))
            .aria_label("文档正文")
            .readonly(true)
            .appearance(false)
            .h(relative(1.))
    }

    pub(super) fn plain_notice(&self, cx: &App) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let size = self.document.source.len() as f64 / 1024. / 1024.;
        h_flex()
            .w_full()
            .flex_none()
            .px_4()
            .py_1()
            .gap_2()
            .border_b_1()
            .border_color(theme.border)
            .text_sm()
            .text_color(theme.muted_foreground)
            .child(Icon::new(IconName::Info).small().flex_none())
            .child(
                div()
                    .min_w_0()
                    .child(if self.document.source.len() > MAX_FORMATTED_BYTES {
                        format!(
                            "文档为 {size:.1} MiB，超过 {} KiB。为避免占用过多内存，以纯文本显示。",
                            MAX_FORMATTED_BYTES / 1024
                        )
                    } else {
                        "纯文本文件，只读显示。".into()
                    }),
            )
    }
}
