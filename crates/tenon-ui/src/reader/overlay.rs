//! 浮在正文上的界面：选区工具条、目录横线与超宽内容的提示。均不改变正文布局。

use gpui_kit::{
    base::{ElementExt as _, text::CaretAffinity},
    component::{
        ActiveTheme as _, IconName, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex, v_flex,
    },
    *,
};

use super::Reader;
use crate::{surface, theme::ReadingStyle};

const BAR_HEIGHT: Pixels = px(36.);
const BAR_GAP: Pixels = px(8.);
/// 正文右侧至少留有这么宽的空白时才显示目录横线。
const RAIL_WIDTH: Pixels = px(32.);
const RAIL_LINES: usize = 40;
const CARD_WIDTH: Pixels = px(232.);
const HINT_WIDTH: Pixels = px(24.);
/// 代码块与表格的内边距，提示应盖住整块的高度。
const BLOCK_PADDING: Pixels = px(12.);

impl Reader {
    /// 松开鼠标后出现在选区旁；滚动或取消选区后消失。
    pub(super) fn render_selection_bar(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let selected = self.selected_source_range(cx)?;
        if self.scrolled_selection.as_ref() == Some(&selected) {
            return None;
        }
        let (start, end, viewport) = match &self.plain {
            Some(plain) => {
                let plain = plain.read(cx);
                (
                    plain.range_to_bounds(&(selected.start..selected.start)),
                    plain.range_to_bounds(&(selected.end..selected.end)),
                    plain.input_bounds(),
                )
            }
            None => {
                let text = self.text.read(cx);
                if text.is_selecting() {
                    return None;
                }
                let shown = text.selected_source_range()?;
                (
                    text.bounds_for_source_offset(shown.start, CaretAffinity::Downstream),
                    text.bounds_for_source_offset(shown.end, CaretAffinity::Upstream),
                    text.list_state().viewport_bounds(),
                )
            }
        };
        let above = start.filter(|start| start.top() - BAR_HEIGHT - BAR_GAP >= viewport.top());
        let (anchor, position) = match (above, end) {
            (Some(start), end) => {
                // 跨行选区从首行起点算起，否则中点会落在选区之外。
                let right = end
                    .filter(|end| end.top() == start.top())
                    .map_or(viewport.right(), |end| end.right());
                let center = start.left() + (right - start.left()) / 2.;
                (Anchor::BottomCenter, point(center, start.top() - BAR_GAP))
            }
            (None, Some(end)) if end.bottom() < viewport.bottom() => (
                Anchor::TopCenter,
                point(end.right(), end.bottom() + BAR_GAP),
            ),
            _ => return None,
        };
        let action = |update: fn(&mut Reader, &mut Context<Reader>)| {
            cx.listener(move |this, _: &ClickEvent, _, cx| {
                update(this, cx);
                this.scrolled_selection = this.selected_source_range(cx);
                cx.notify();
            })
        };
        let (border, popover) = {
            let theme = cx.theme();
            (theme.border, theme.popover)
        };
        Some(deferred(
            anchored()
                .anchor(anchor)
                .position(position)
                .snap_to_window_with_margin(BAR_GAP)
                .child(
                    h_flex()
                        .debug_selector(|| "selection-bar".into())
                        .relative()
                        .occlude()
                        .h(BAR_HEIGHT)
                        .px_1p5()
                        .gap_1()
                        .items_center()
                        .rounded(px(9.))
                        .border_1()
                        .border_color(border)
                        .bg(popover)
                        .shadow_md()
                        // 按下按钮不清除选区，否则工具条会在松开之前消失。
                        .keep_text_selection("selection-bar")
                        .child(
                            Button::new("ask-selection")
                                .ghost()
                                .small()
                                .icon(IconName::Bot)
                                .label("询问 AI")
                                .tooltip("就选区询问 AI（Ctrl+L）")
                                .on_click(action(Self::ask_ai)),
                        )
                        .child(surface::kbd("Ctrl+L", cx))
                        .child(surface::hairline_v(cx))
                        .child(
                            Button::new("copy-selection")
                                .ghost()
                                .small()
                                .icon(IconName::Copy)
                                .label("复制")
                                .on_click(action(|this, cx| {
                                    let (plain, _) = this.selected_content(cx);
                                    cx.write_to_clipboard(ClipboardItem::new_string(plain));
                                })),
                        ),
                ),
        ))
    }

    /// 正文右侧的目录横线，指针移入后展开为目录。
    pub(super) fn render_rail(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let headings = &self.document.headings;
        let margin = (self.available_width - ReadingStyle::global(cx).max_width) / 2.;
        if headings.len() < 2 || self.outline_visible || margin < RAIL_WIDTH {
            return None;
        }
        let (border, popover, muted, primary) = {
            let theme = cx.theme();
            (
                theme.border,
                theme.popover,
                theme.muted_foreground,
                theme.primary,
            )
        };
        // 标题很多时只画较高的层级。
        let depth = (1..=6)
            .rev()
            .find(|depth| {
                headings
                    .iter()
                    .filter(|heading| heading.level <= *depth)
                    .count()
                    <= RAIL_LINES
            })
            .unwrap_or(1);
        let lines = headings
            .iter()
            .enumerate()
            .filter(|(_, heading)| heading.level <= depth)
            .take(RAIL_LINES);
        let current = lines
            .clone()
            .map(|(index, _)| index)
            .take_while(|index| Some(*index) <= self.current_heading)
            .last();
        let content = if self.rail_hovered {
            v_flex()
                .debug_selector(|| "outline-card".into())
                .w(CARD_WIDTH)
                .h(px(28.) * headings.len() as f32 + px(46.))
                .max_h(relative(0.8))
                .rounded(px(10.))
                .border_1()
                .border_color(border)
                .bg(popover.opacity(0.97))
                .shadow_lg()
                .overflow_hidden()
                .child(
                    h_flex()
                        .w_full()
                        .flex_none()
                        .px_3()
                        .py_1p5()
                        .border_b_1()
                        .border_color(border)
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(muted)
                        .child("目录"),
                )
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .py_1()
                        .child(self.render_headings(cx)),
                )
        } else {
            v_flex()
                .debug_selector(|| "outline-rail".into())
                .w(RAIL_WIDTH)
                .py_4()
                .gap(px(8.))
                .items_end()
                .children(lines.map(|(index, heading)| {
                    let width = match heading.level {
                        1 => px(16.),
                        2 => px(10.),
                        _ => px(6.),
                    };
                    div()
                        .w(width)
                        .h(px(2.))
                        .rounded_full()
                        .bg(if current == Some(index) {
                            primary
                        } else {
                            muted.opacity(0.4)
                        })
                }))
        };
        Some(
            v_flex()
                .absolute()
                .top_0()
                .bottom_0()
                .right_3()
                .justify_center()
                .child(content.id("outline-rail").occlude().on_hover(cx.listener(
                    |this, hovered, _, cx| {
                        this.rail_hovered = *hovered;
                        cx.notify();
                    },
                ))),
        )
    }

    /// 代码块或表格右侧还有内容时，在它的右缘画出渐隐。
    pub(super) fn render_overflow_hints(&self, cx: &App) -> impl IntoElement + use<> {
        let document = self.document.clone();
        let text = self.text.clone();
        let table = cx.theme().background;
        let code = ReadingStyle::global(cx).text().code_background();
        canvas(
            |_, _, _| {},
            move |_, _, window, cx| {
                let text = text.read(cx);
                if document.wide_blocks.is_empty()
                    || text.rendered_text().source() != document.display
                {
                    return;
                }
                let viewport = text.list_state().viewport_bounds();
                let at = |y| {
                    let point = point(viewport.left() + px(1.), y);
                    text.source_offset_for_point(point).map(|hit| hit.offset())
                };
                let first = at(viewport.top() + px(1.)).unwrap_or(0);
                let last = at(viewport.bottom() - px(1.)).unwrap_or(document.display.len());
                for block in &document.wide_blocks {
                    if block.range.end < first || block.range.start > last {
                        continue;
                    }
                    let bounds =
                        |offset| text.bounds_for_source_offset(offset, CaretAffinity::Upstream);
                    let overflows = block
                        .ends
                        .iter()
                        .filter_map(|end| bounds(*end))
                        .any(|end| end.right() > viewport.right() - px(1.));
                    if !overflows {
                        continue;
                    }
                    let color = if block.code { code } else { table };
                    let top = text
                        .bounds_for_source_offset(block.range.start, CaretAffinity::Downstream)
                        .map_or(viewport.top(), |start| start.top() - BLOCK_PADDING);
                    let bottom = block
                        .ends
                        .iter()
                        .chain([&block.range.end])
                        .filter_map(|end| bounds(*end))
                        .map(|end| end.bottom() + BLOCK_PADDING)
                        .fold(top, Pixels::max);
                    let area = Bounds::from_corners(
                        point(viewport.right() - HINT_WIDTH, top.max(viewport.top())),
                        point(viewport.right(), bottom.min(viewport.bottom())),
                    );
                    window.paint_quad(fill(
                        area,
                        linear_gradient(
                            90.,
                            linear_color_stop(color.opacity(0.), 0.),
                            linear_color_stop(color, 1.),
                        ),
                    ));
                }
            },
        )
        .absolute()
        .inset_0()
    }
}
