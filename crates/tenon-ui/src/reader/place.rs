use std::path::Path;

use gpui_kit::{
    base::text::{CaretAffinity, RenderedText},
    component::{WindowExt as _, notification::Notification},
    *,
};
use tenon_core::anchor::{Located, TextAnchor};

use super::Reader;
use crate::theme::ReadingStyle;

/// 目标至少有这么高的一部分留在视口内。
const VISIBLE_HEIGHT: Pixels = px(24.);
/// 等待目标完成布局的帧数。
const RESTORE_FRAMES: usize = 30;

/// 文档中的阅读位置。文档修改后仍可恢复。
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    anchor: TextAnchor,
    /// 相对锚定行起点的字节数；很长的段落在原文中只有一行。
    column: usize,
    top: Pixels,
}

impl Place {
    pub fn anchor(&self) -> &TextAnchor {
        &self.anchor
    }

    /// 只用于已确认的重命名。
    pub fn rename(&mut self, path: &Path) {
        self.anchor.rename(path);
    }
}

/// 显示文本中的一个位置，以及它与视口顶部的距离。
#[derive(Clone, Copy)]
struct Viewpoint {
    offset: usize,
    top: Pixels,
}

pub(super) struct Restore {
    target: Viewpoint,
    frames: usize,
    /// 已校正一次，等待绘制生效。
    settled: bool,
}

/// 任一项变化都会使正文重新排版。
#[derive(Clone, Copy, PartialEq)]
pub(super) struct LayoutKey {
    width: Pixels,
    outline: bool,
    style: usize,
}

/// 渲染文字中 `position` 处的字符在显示文本中的偏移。
///
/// GPUI Kit 只提供反方向的换算；其结果随范围单调增长，因此可以二分查找。
pub(super) fn source_offset(rendered: &RenderedText, position: usize) -> Option<usize> {
    let source = rendered.source();
    let floor = |mut offset: usize| {
        while !source.is_char_boundary(offset) {
            offset -= 1;
        }
        offset
    };
    let reaches = |end: usize| {
        rendered
            .range_for_source(0..end)
            .is_some_and(|range| range.end > position)
    };
    if !reaches(source.len()) {
        return None;
    }
    let (mut low, mut high) = (0, source.len());
    loop {
        let middle = floor(low + (high - low) / 2);
        if middle == low {
            let next = source[low..].chars().next().map_or(1, char::len_utf8);
            if low + next >= high || reaches(low + next) {
                return Some(low);
            }
            low += next;
        } else if reaches(middle) {
            high = middle;
        } else {
            low = middle;
        }
    }
}

impl Reader {
    fn viewpoint(&self, cx: &App) -> Option<Viewpoint> {
        if !self.is_ready(cx) {
            return None;
        }
        let text = self.text.read(cx);
        let viewport = text.list_state().viewport_bounds();
        let top = |offset| {
            let top = self.top_of(offset, cx)?;
            Some(Viewpoint { offset, top })
        };
        self.target
            .and_then(top)
            .filter(|target| target.top >= Pixels::ZERO && target.top < viewport.size.height)
            .or_else(|| {
                let origin = viewport.origin + point(px(1.), px(1.));
                top(text.source_offset_for_point(origin)?.offset())
            })
    }

    /// 显示文本中 `offset` 处与视口顶部的距离；没有绘制时返回 `None`。
    pub fn top_of(&self, offset: usize, cx: &App) -> Option<Pixels> {
        let text = self.text.read(cx);
        let bounds = text.bounds_for_source_offset(offset, CaretAffinity::Downstream)?;
        Some(bounds.top() - text.list_state().viewport_bounds().top())
    }

    /// 当前的阅读位置；正文尚未显示时返回 `None`。
    pub fn place(&self, cx: &App) -> Option<Place> {
        let Viewpoint { offset, top } = self.viewpoint(cx)?;
        let source = self.document.source_range(offset..offset).start;
        let anchor = TextAnchor::line(&self.document, source)?;
        Some(Place {
            column: source.saturating_sub(anchor.range().start),
            anchor,
            top,
        })
    }

    /// 回到之前的阅读位置；正文仍在解析时，解析完成后再恢复。
    pub fn restore(&mut self, place: Place, cx: &mut Context<Self>) {
        self.cancel_scroll();
        self.pending_place = Some(place);
        cx.notify();
    }

    /// 用户滚动或发起新的跳转后，放弃尚未完成的滚动。
    pub(super) fn cancel_scroll(&mut self) {
        self.pending_heading = None;
        self.pending_place = None;
        self.restoring = None;
        self.locating = Task::ready(());
    }

    /// 在渲染前调用：版面将变化时记下位置，并安排恢复。
    pub(super) fn keep_place(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let key = LayoutKey {
            width: self.available_width,
            outline: self.outline_visible && !self.outline_floats(),
            style: ReadingStyle::global(cx).revision(),
        };
        if self
            .layout
            .replace(key)
            .is_some_and(|previous| previous != key)
            && self.pending_heading.is_none()
            && self.pending_place.is_none()
        {
            match &mut self.restoring {
                // 连续调整宽度时始终以最初的位置为准，避免误差累积。
                Some(restore) => restore.settled = false,
                None => {
                    self.restoring = self.viewpoint(cx).map(|target| Restore {
                        target,
                        frames: 0,
                        settled: false,
                    });
                }
            }
        }
        if self.pending_place.is_some() && self.is_ready(cx) {
            cx.on_next_frame(window, Self::locate_place);
        } else if self.restoring.is_some() {
            cx.on_next_frame(window, |this, _, cx| this.continue_restoring(cx));
        }
    }

    fn locate_place(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_ready(cx) {
            return;
        }
        let Some(place) = self.pending_place.take() else {
            return;
        };
        let document = self.document.clone();
        if place.anchor.is_current(&document) {
            let located = place.anchor.locate(&document);
            return self.finish_locating(&place, located, window, cx);
        }
        self.locating = cx.spawn_in(window, async move |this, cx| {
            let (located, place, revision) = cx
                .background_spawn(async move {
                    (place.anchor.locate(&document), place, document.revision)
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.document.revision == revision {
                    this.finish_locating(&place, located, window, cx);
                }
            });
        });
    }

    fn finish_locating(
        &mut self,
        place: &Place,
        located: Located,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match located {
            Located::Found(range) => {
                let source = (range.start + place.column).min(range.end);
                self.restoring = Some(Restore {
                    target: Viewpoint {
                        offset: self.document.display_offset(source),
                        top: place.top,
                    },
                    frames: 0,
                    settled: false,
                });
                cx.notify();
            }
            Located::Ambiguous => window.push_notification(
                Notification::info("文件已修改，且有多处相同内容，未恢复之前的阅读位置"),
                cx,
            ),
            Located::Missing => {}
        }
    }

    fn continue_restoring(&mut self, cx: &mut Context<Self>) {
        let Some(restore) = &mut self.restoring else {
            return;
        };
        let text = self.text.read(cx);
        let list = text.list_state();
        if restore.settled || restore.frames > RESTORE_FRAMES || list.is_scrollbar_dragging() {
            self.restoring = None;
            return;
        }
        restore.frames += 1;
        let Viewpoint { offset, top } = restore.target;
        if let Some(bounds) = text.bounds_for_source_offset(offset, CaretAffinity::Downstream) {
            let viewport = list.viewport_bounds();
            let visible = VISIBLE_HEIGHT.min(bounds.size.height);
            // 块变矮或窗口变小时，目标仍须可见。
            let top = top
                .min(viewport.size.height - visible)
                .max(visible - bounds.size.height);
            list.scroll_by(bounds.top() - viewport.top() - top);
            restore.settled = true;
            self.text.update(cx, |_, cx| cx.notify());
        } else if restore.frames == 1 {
            let rendered = text.rendered_text();
            let end = self.document.display[offset..]
                .find('\n')
                .map_or(self.document.display.len(), |index| offset + index);
            match rendered.range_for_source(offset..end) {
                Some(range) => self.scroll_into_view(range.start..range.start, cx),
                None => self.restoring = None,
            }
        }
        cx.notify();
    }

    /// 得知用户滚动。须先于正文绘制，正文会在捕获阶段截住滚动事件。
    pub(super) fn scroll_monitor(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let reader = cx.weak_entity();
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                window.on_mouse_event(move |event: &ScrollEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture && bounds.contains(&event.position) {
                        let _ = reader.update(cx, |reader, _| reader.cancel_scroll());
                    }
                });
            },
        )
        .absolute()
        .inset_0()
    }
}
