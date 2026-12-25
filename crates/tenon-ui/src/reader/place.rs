use std::{path::Path, time::Duration};

use gpui_kit::{
    base::text::{CaretAffinity, RenderedText},
    component::{WindowExt as _, notification::Notification},
    *,
};
use tenon_core::anchor::{Located, TextAnchor};

use super::{Reader, ReaderEvent, plain};
use crate::theme::ReadingStyle;

/// 目标至少有这么高的一部分留在视口内。
const VISIBLE_HEIGHT: Pixels = px(24.);
/// 等待目标完成布局的帧数。
pub(super) const RESTORE_FRAMES: usize = 30;
const MARK_DURATION: Duration = Duration::from_secs(2);
/// 回跳后，引用显示在视口的这个高度，上方留出少量前文。
const REFERENCE_TOP: f32 = 0.2;
/// 查找结果显示在视口的上三分之一处。
pub(super) const MATCH_TOP: f32 = 0.3;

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

/// 正文就绪后要定位的目标。
pub(super) enum Pending {
    Restore(Place),
    Reference {
        anchor: TextAnchor,
        /// 跳转前的位置进入历史记录。
        record: bool,
    },
}

impl Pending {
    fn anchor(&self) -> &TextAnchor {
        match self {
            Self::Restore(place) => &place.anchor,
            Self::Reference { anchor, .. } => anchor,
        }
    }

    pub fn rename(&mut self, path: &Path) {
        match self {
            Self::Restore(place) => place.rename(path),
            Self::Reference { anchor, .. } => anchor.rename(path),
        }
    }
}

/// 显示文本中的一个位置，以及它与视口顶部的距离。
#[derive(Clone, Copy)]
pub(super) struct Viewpoint {
    pub offset: usize,
    pub top: Pixels,
}

pub(super) struct Restore {
    pub target: Viewpoint,
    pub frames: usize,
    /// 已校正一次，等待绘制生效。
    pub settled: bool,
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
    /// 让 `offset` 处停在视口的 `ratio` 高度。
    pub(super) fn place_at(&mut self, offset: usize, ratio: f32, cx: &mut Context<Self>) {
        self.restoring = Some(Restore {
            target: Viewpoint {
                offset,
                top: self.viewport_height(cx) * ratio,
            },
            frames: 0,
            settled: false,
        });
        cx.notify();
    }

    pub(super) fn heading_at_top(&self, cx: &App) -> Option<usize> {
        if self.plain.is_some() || self.document.headings.len() < 2 {
            return None;
        }
        let text = self.text.read(cx);
        let origin = text.list_state().viewport_bounds().origin + point(px(1.), px(32.));
        let offset = text.source_offset_for_point(origin)?.offset();
        self.document
            .headings
            .partition_point(|heading| heading.range.start <= offset)
            .checked_sub(1)
    }

    fn viewpoint(&self, cx: &App) -> Option<Viewpoint> {
        if !self.is_ready(cx) {
            return None;
        }
        if let Some(plain) = &self.plain {
            return self.plain_viewpoint(plain.read(cx));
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
        if let Some(plain) = &self.plain {
            return plain::top_of(plain.read(cx), offset);
        }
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
        self.pending_place = Some(Pending::Restore(place));
        cx.notify();
    }

    /// 回到引用的原文并短暂标记。`record` 表示把当前位置记入历史。
    pub fn reveal_reference(&mut self, anchor: TextAnchor, record: bool, cx: &mut Context<Self>) {
        self.cancel_scroll();
        self.pending_place = Some(Pending::Reference { anchor, record });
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
        if place.anchor().is_current(&document) {
            let located = place.anchor().locate(&document);
            return self.finish_locating(&place, located, window, cx);
        }
        self.locating = cx.spawn_in(window, async move |this, cx| {
            let (located, place, revision) = cx
                .background_spawn(async move {
                    (place.anchor().locate(&document), place, document.revision)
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
        place: &Pending,
        located: Located,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = match located {
            Located::Found(range) => range,
            Located::Ambiguous => {
                return self.report(
                    match place {
                        Pending::Restore(_) => "文件已修改，且有多处相同内容，未恢复之前的阅读位置",
                        Pending::Reference { .. } => {
                            "文件已修改，且有多处相同内容，无法确认引用的是哪一处"
                        }
                    },
                    window,
                    cx,
                );
            }
            Located::Missing => {
                if let Pending::Reference { .. } = place {
                    self.report("引用的原文已改写或删除，无法定位", window, cx);
                }
                return;
            }
        };
        let target = match place {
            Pending::Restore(place) => Viewpoint {
                offset: self
                    .document
                    .display_offset((range.start + place.column).min(range.end)),
                top: place.top,
            },
            Pending::Reference { record, .. } => {
                if *record && let Some(place) = self.place(cx) {
                    cx.emit(ReaderEvent::Jumped(place.into()));
                }
                let height = self.viewport_height(cx);
                let shown = self.document.display_offset(range.start)
                    ..self.document.display_offset(range.end);
                self.target = Some(shown.start);
                let offset = shown.start;
                self.mark(shown, window, cx);
                Viewpoint {
                    offset,
                    top: height * REFERENCE_TOP,
                }
            }
        };
        self.restoring = Some(Restore {
            target,
            frames: 0,
            settled: false,
        });
        cx.notify();
    }

    pub(super) fn report(
        &self,
        message: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.push_notification(Notification::info(message), cx);
    }

    fn mark(
        &mut self,
        display: std::ops::Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.marked = if self.document.plain {
            Some(display)
        } else {
            self.text.read(cx).rendered_text().range_for_source(display)
        };
        self.highlight(cx);
        self._marking = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(MARK_DURATION).await;
            let _ = this.update(cx, |this, cx| {
                this.marked = None;
                this.highlight(cx);
            });
        });
    }

    fn viewport_height(&self, cx: &App) -> Pixels {
        let bounds = match &self.plain {
            Some(plain) => plain.read(cx).input_bounds(),
            None => self.text.read(cx).list_state().viewport_bounds(),
        };
        bounds.size.height
    }

    fn continue_restoring(&mut self, cx: &mut Context<Self>) {
        if self.plain.is_some() {
            return self.continue_restoring_plain(cx);
        }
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
                window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture && bounds.contains(&event.position) {
                        let _ = reader.update(cx, |reader, cx| {
                            reader.cancel_scroll();
                            reader.scrolled_selection = reader.selected_source_range(cx);
                            cx.on_next_frame(window, |reader, _, cx| {
                                if reader.current_heading != reader.heading_at_top(cx)
                                    || reader.scrolled_selection.is_some()
                                {
                                    cx.notify();
                                }
                            });
                        });
                    }
                });
            },
        )
        .absolute()
        .inset_0()
    }
}
