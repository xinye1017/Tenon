//! 标签页。每个标签是一份独立的历史；只有当前标签的文档保留在内存中。

use std::path::Path;

use gpui_kit::{
    component::{
        ActiveTheme as _, Icon, IconName, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
    },
    prelude::FluentBuilder as _,
    *,
};

use super::{History, Tenon};

const MAX_TABS: usize = 12;
const HEIGHT: Pixels = px(34.);

actions!(tenon, [CloseTab, NextTab, PreviousTab]);

pub(super) struct Tabs {
    items: Vec<History>,
    active: usize,
}

impl Default for Tabs {
    fn default() -> Self {
        Self {
            items: vec![History::default()],
            active: 0,
        }
    }
}

impl Tabs {
    pub fn history(&self) -> &History {
        &self.items[self.active]
    }

    pub fn history_mut(&mut self) -> &mut History {
        &mut self.items[self.active]
    }

    pub fn rename(&mut self, from: &Path, to: &Path, root: &Path) {
        for history in &mut self.items {
            history.rename(from, to, root);
        }
    }

    /// 在当前标签之后新建一个并切换过去。已达上限时返回 `false`。
    fn add(&mut self) -> bool {
        if self.items.len() >= MAX_TABS {
            return false;
        }
        self.active += 1;
        self.items.insert(self.active, History::default());
        true
    }

    /// 关闭标签；关闭最后一个时留下一个空的。
    fn close(&mut self, index: usize) {
        self.items.remove(index);
        if index < self.active || self.active == self.items.len() {
            self.active = self.active.saturating_sub(1);
        }
        if self.items.is_empty() {
            *self = Self::default();
        }
    }
}

impl Tenon {
    /// 之后打开的文档放入新标签。当前标签为空或标签已满时沿用当前标签。
    pub(super) fn add_tab(&mut self, cx: &mut Context<Self>) {
        self.leave_place(cx);
        let Some(session) = &mut self.session else {
            return;
        };
        if session.tabs.history().current().is_none() {
            return;
        }
        if session.tabs.add() {
            session.document = None;
        }
    }

    fn select_tab(&mut self, index: usize, cx: &mut Context<Self>) {
        self.leave_place(cx);
        if let Some(session) = &mut self.session
            && index < session.tabs.items.len()
        {
            session.tabs.active = index;
            self.show_active_tab(cx);
        }
    }

    fn show_active_tab(&mut self, cx: &mut Context<Self>) {
        let Some(session) = &mut self.session else {
            return;
        };
        let visit = session.tabs.history().current();
        match visit.map(|visit| (visit.path.clone(), visit.place.clone())) {
            Some((path, place)) => self.show_document(path, None, place, cx),
            None => {
                session.document = None;
                session.tree.update(cx, |tree, cx| tree.select(None, cx));
                self.assistant
                    .update(cx, |assistant, cx| assistant.set_document(None, cx));
                cx.notify();
            }
        }
    }

    fn close_tab(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(session) = &mut self.session else {
            return;
        };
        if index != session.tabs.active {
            session.tabs.close(index);
            return cx.notify();
        }
        session.tabs.close(index);
        self.show_active_tab(cx);
    }

    /// 正在阅读时才响应标签快捷键。
    fn active_tab(&self) -> Option<(usize, usize)> {
        let session = self.session.as_ref()?;
        let reading = !self.on_home() && !self.playground_visible && !self.organizing;
        reading.then_some((session.tabs.active, session.tabs.items.len()))
    }

    pub(super) fn close_active_tab(
        &mut self,
        _: &CloseTab,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((active, _)) = self.active_tab() {
            self.close_tab(active, cx);
        }
    }

    pub(super) fn next_tab(&mut self, _: &NextTab, _: &mut Window, cx: &mut Context<Self>) {
        if let Some((active, count)) = self.active_tab()
            && count > 1
        {
            self.select_tab((active + 1) % count, cx);
        }
    }

    pub(super) fn previous_tab(&mut self, _: &PreviousTab, _: &mut Window, cx: &mut Context<Self>) {
        if let Some((active, count)) = self.active_tab()
            && count > 1
        {
            self.select_tab((active + count - 1) % count, cx);
        }
    }

    /// 只有一个标签时不显示。
    pub(super) fn render_tabs(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let tabs = &self.session.as_ref()?.tabs;
        if tabs.items.len() < 2 || self.layout.focused_reading {
            return None;
        }
        let items = tabs.items.iter().enumerate().map(|(index, history)| {
            let name: SharedString = history
                .current()
                .and_then(|visit| visit.path.file_stem())
                .map_or("新标签".into(), |name| {
                    name.to_string_lossy().into_owned().into()
                });
            let theme = cx.theme();
            let active = index == tabs.active;
            h_flex()
                .id(index)
                .relative()
                .debug_selector(|| format!("tab-{index}"))
                .h_full()
                .flex_none()
                .max_w(px(210.))
                .pl_3()
                .pr_1p5()
                .gap_1p5()
                .items_center()
                .border_r_1()
                .border_color(theme.border.opacity(0.6))
                .map(|this| {
                    if active {
                        this.bg(theme.background)
                            .text_color(theme.foreground)
                            .font_weight(FontWeight::MEDIUM)
                            .child(
                                div()
                                    .absolute()
                                    .left_0()
                                    .right_0()
                                    .bottom_0()
                                    .h(px(2.))
                                    .bg(theme.primary),
                            )
                    } else {
                        this.text_color(theme.muted_foreground).hover(|style| {
                            style
                                .bg(theme.foreground.opacity(0.04))
                                .text_color(theme.foreground)
                        })
                    }
                })
                .child(
                    Icon::new(IconName::FileText)
                        .xsmall()
                        .flex_none()
                        .text_color(if active {
                            theme.primary
                        } else {
                            theme.muted_foreground.opacity(0.75)
                        }),
                )
                .child(div().min_w_0().truncate().text_sm().child(name))
                .child(
                    Button::new("close")
                        .ghost()
                        .xsmall()
                        .icon(IconName::Close)
                        .tooltip("关闭标签（Ctrl+W）")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.close_tab(index, cx);
                        })),
                )
                .on_click(cx.listener(move |this, _, _, cx| this.select_tab(index, cx)))
                .on_mouse_down(
                    MouseButton::Middle,
                    cx.listener(move |this, _, _, cx| this.close_tab(index, cx)),
                )
        });
        Some(
            h_flex()
                .id("tabs")
                .debug_selector(|| "tabs".into())
                .w_full()
                .h(HEIGHT)
                .flex_none()
                .overflow_x_scroll()
                .bg(cx.theme().title_bar.opacity(0.6))
                .border_b_1()
                .border_color(cx.theme().border)
                .children(items),
        )
    }
}
