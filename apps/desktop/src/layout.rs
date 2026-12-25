use std::ops::Range;

use gpui_kit::{Pixels, px};
use tenon_core::settings::Settings;

/// 正文与一侧面板并排时，中栏至少保留的宽度，含内边距。
pub const READING_MIN: Pixels = px(560.);
pub const TREE_RANGE: Range<Pixels> = px(180.)..px(520.);
pub const ASSISTANT_RANGE: Range<Pixels> = px(260.)..px(640.);
const DIVIDER: Pixels = px(1.);
/// 窗口窄于此宽度时，试验区与整理页暂不显示文件树。
const TREE_STOWED_BELOW: Pixels = px(1440.);
/// 窗口窄于此宽度时，试验区暂不显示 AI 侧栏。
const ASSISTANT_STOWED_BELOW: Pixels = px(1100.);

/// 占据中栏的内容。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum View {
    #[default]
    Reading,
    Playground,
    Organizer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Panel {
    Tree,
    Assistant,
}

impl Panel {
    /// 用户偏好的宽度。
    pub fn width(self, settings: &Settings) -> Pixels {
        let (width, range) = match self {
            Self::Tree => (settings.tree_width, TREE_RANGE),
            Self::Assistant => (settings.assistant_width, ASSISTANT_RANGE),
        };
        px(width).clamp(range.start, range.end)
    }

    fn preferred(self, settings: &Settings) -> bool {
        match self {
            Self::Tree => settings.tree_visible,
            Self::Assistant => settings.assistant_visible,
        }
    }

    fn set_preferred(self, settings: &mut Settings, visible: bool) {
        match self {
            Self::Tree => settings.tree_visible = visible,
            Self::Assistant => settings.assistant_visible = visible,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Display {
    #[default]
    Hidden,
    /// 与正文并排。
    Docked,
    /// 临时盖在正文上。
    Covering,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Arrangement {
    pub tree: Display,
    pub assistant: Display,
}

impl Arrangement {
    pub fn get(&self, panel: Panel) -> Display {
        match panel {
            Panel::Tree => self.tree,
            Panel::Assistant => self.assistant,
        }
    }

    fn with(mut self, panel: Panel, display: Display) -> Self {
        match panel {
            Panel::Tree => self.tree = display,
            Panel::Assistant => self.assistant = display,
        }
        self
    }

    pub fn covering(&self) -> Option<Panel> {
        [Panel::Tree, Panel::Assistant]
            .into_iter()
            .find(|panel| self.get(*panel) == Display::Covering)
    }

    /// 正文可用的宽度；覆盖不占用正文空间。
    pub fn reading_width(&self, width: Pixels, settings: &Settings) -> Pixels {
        [Panel::Tree, Panel::Assistant]
            .into_iter()
            .filter(|panel| self.get(*panel) == Display::Docked)
            .fold(width, |width, panel| {
                width - panel.width(settings) - DIVIDER
            })
    }
}

/// 只属于本次视图的布局状态；偏好保存在 `Settings`，两者互不覆盖。
#[derive(Debug)]
pub struct Layout {
    /// 空间只够一侧面板时，优先显示用户最近请求的那个。
    recent: Panel,
    cover: Option<Panel>,
    view: View,
    /// 进入 `view` 后用户自己打开过的面板，不再暂时收起。
    reopened: Vec<Panel>,
    pub focused_reading: bool,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            recent: Panel::Assistant,
            cover: None,
            view: View::default(),
            reopened: Vec::new(),
            focused_reading: false,
        }
    }
}

impl Layout {
    /// 切换中栏内容；回到阅读后，暂时收起的面板恢复显示。
    pub fn enter(&mut self, view: View) {
        if self.view != view {
            self.view = view;
            self.reopened.clear();
        }
    }

    fn stowed(&self, panel: Panel, width: Pixels) -> bool {
        let below = match (panel, self.view) {
            (_, View::Reading) | (Panel::Assistant, View::Organizer) => return false,
            (Panel::Tree, _) => TREE_STOWED_BELOW,
            (Panel::Assistant, View::Playground) => ASSISTANT_STOWED_BELOW,
        };
        width < below && !self.reopened.contains(&panel)
    }

    pub fn arrange(&self, width: Pixels, settings: &Settings) -> Arrangement {
        let hidden = Arrangement::default();
        if self.focused_reading {
            return hidden;
        }
        let wanted = |panel: Panel| panel.preferred(settings) && !self.stowed(panel, width);
        if wanted(Panel::Tree) && wanted(Panel::Assistant) {
            let docked = Arrangement {
                tree: Display::Docked,
                assistant: Display::Docked,
            };
            if docked.reading_width(width, settings) >= READING_MIN {
                return docked;
            }
        }
        if let Some(panel) = self.cover
            && !fits(panel, width, settings)
        {
            return hidden.with(panel, Display::Covering);
        }
        [self.recent, other(self.recent)]
            .into_iter()
            .find(|panel| wanted(*panel))
            .filter(|panel| fits(*panel, width, settings))
            .map_or(hidden, |panel| hidden.with(panel, Display::Docked))
    }

    /// 显示面板。只有并排显示才写入偏好；返回偏好是否变化。
    pub fn show(&mut self, panel: Panel, width: Pixels, settings: &mut Settings) -> bool {
        self.focused_reading = false;
        self.recent = panel;
        if self.stowed(panel, width) {
            self.reopened.push(panel);
        }
        if !fits(panel, width, settings) {
            self.cover = Some(panel);
            return false;
        }
        self.cover = None;
        let changed = !panel.preferred(settings);
        panel.set_preferred(settings, true);
        changed
    }

    /// 切换面板；返回偏好是否变化。
    pub fn toggle(&mut self, panel: Panel, width: Pixels, settings: &mut Settings) -> bool {
        match self.arrange(width, settings).get(panel) {
            Display::Hidden => self.show(panel, width, settings),
            Display::Covering => {
                self.cover = None;
                false
            }
            Display::Docked => {
                panel.set_preferred(settings, false);
                true
            }
        }
    }

    pub fn close_cover(&mut self) {
        self.cover = None;
    }

    /// 窗口宽度改变。并排的面板放不下时，仅在用户正在使用它时转为覆盖，否则收起，
    /// 以免缩窄窗口时遮住正在读的内容。
    pub fn resize(
        &mut self,
        from: Pixels,
        to: Pixels,
        settings: &Settings,
        in_use: impl Fn(Panel) -> bool,
    ) {
        let before = self.arrange(from, settings);
        if self.cover.is_some_and(|panel| fits(panel, to, settings)) {
            self.cover = None;
        }
        if self.focused_reading {
            return;
        }
        for panel in [Panel::Tree, Panel::Assistant] {
            if before.get(panel) == Display::Docked && !fits(panel, to, settings) && in_use(panel) {
                self.cover = Some(panel);
                self.recent = panel;
            }
        }
    }
}

fn other(panel: Panel) -> Panel {
    match panel {
        Panel::Tree => Panel::Assistant,
        Panel::Assistant => Panel::Tree,
    }
}

fn fits(panel: Panel, width: Pixels, settings: &Settings) -> bool {
    width - panel.width(settings) - DIVIDER >= READING_MIN
}

#[cfg(test)]
mod tests {
    use super::*;
    use Display::{Covering, Docked, Hidden};

    fn settings() -> Settings {
        Settings {
            tree_width: 240.,
            assistant_width: 360.,
            ..Settings::default()
        }
    }

    fn shown(layout: &Layout, width: f32, settings: &Settings) -> (Display, Display) {
        let arrangement = layout.arrange(px(width), settings);
        (arrangement.tree, arrangement.assistant)
    }

    #[test]
    fn thresholds_follow_the_panel_widths() {
        let mut settings = settings();
        let mut layout = Layout::default();
        assert_eq!(shown(&layout, 1162., &settings), (Docked, Docked));
        assert_eq!(shown(&layout, 1161., &settings), (Hidden, Docked));
        assert_eq!(shown(&layout, 921., &settings), (Hidden, Docked));
        layout.resize(px(921.), px(920.), &settings, |panel| {
            panel == Panel::Assistant
        });
        assert_eq!(shown(&layout, 920., &settings), (Hidden, Covering));

        settings.tree_width = 300.;
        settings.assistant_width = 300.;
        let layout = Layout::default();
        assert_eq!(shown(&layout, 1162., &settings), (Docked, Docked));
        assert_eq!(shown(&layout, 1161., &settings), (Hidden, Docked));
        assert_eq!(shown(&layout, 861., &settings), (Hidden, Docked));
        assert_eq!(shown(&layout, 860., &settings), (Hidden, Hidden));
    }

    #[test]
    fn narrowing_does_not_cover_the_text_being_read() {
        let settings = settings();
        let mut layout = Layout::default();
        layout.resize(px(1280.), px(800.), &settings, |_| false);
        assert_eq!(shown(&layout, 800., &settings), (Hidden, Hidden));
        layout.resize(px(800.), px(1280.), &settings, |_| false);
        assert_eq!(shown(&layout, 1280., &settings), (Docked, Docked));
    }

    #[test]
    fn the_latest_request_wins_when_one_panel_fits() {
        let mut settings = settings();
        let mut layout = Layout::default();
        assert!(!layout.toggle(Panel::Tree, px(1000.), &mut settings));
        assert_eq!(shown(&layout, 1000., &settings), (Docked, Hidden));
        assert!(!layout.toggle(Panel::Assistant, px(1000.), &mut settings));
        assert_eq!(shown(&layout, 1000., &settings), (Hidden, Docked));
        assert_eq!(shown(&layout, 1280., &settings), (Docked, Docked));
    }

    #[test]
    fn covering_never_changes_preferences() {
        let mut settings = settings();
        settings.assistant_visible = false;
        let before = settings.clone();
        let mut layout = Layout::default();
        assert!(!layout.toggle(Panel::Assistant, px(720.), &mut settings));
        assert_eq!(shown(&layout, 720., &settings), (Hidden, Covering));
        assert!(!layout.toggle(Panel::Tree, px(720.), &mut settings));
        assert_eq!(shown(&layout, 720., &settings), (Covering, Hidden));
        assert!(!layout.toggle(Panel::Tree, px(720.), &mut settings));
        assert_eq!(shown(&layout, 720., &settings), (Hidden, Hidden));
        layout.toggle(Panel::Assistant, px(720.), &mut settings);
        assert_eq!(settings, before);
        // 放宽后不重新打开用户关闭的面板。
        layout.resize(px(720.), px(1280.), &settings, |_| true);
        assert_eq!(shown(&layout, 1280., &settings), (Docked, Hidden));
    }

    #[test]
    fn narrow_windows_stow_panels_without_changing_preferences() {
        let mut settings = settings();
        let before = settings.clone();
        let mut layout = Layout::default();
        layout.enter(View::Organizer);
        assert_eq!(shown(&layout, 1280., &settings), (Hidden, Docked));
        assert_eq!(shown(&layout, 1440., &settings), (Docked, Docked));
        layout.enter(View::Playground);
        assert_eq!(shown(&layout, 1280., &settings), (Hidden, Docked));
        assert_eq!(shown(&layout, 1099., &settings), (Hidden, Hidden));
        // 用户仍可打开，离开后恢复进入前的状态。
        assert!(!layout.toggle(Panel::Tree, px(1280.), &mut settings));
        assert_eq!(shown(&layout, 1280., &settings), (Docked, Docked));
        layout.enter(View::Reading);
        assert_eq!(shown(&layout, 1280., &settings), (Docked, Docked));
        assert_eq!(settings, before);
    }

    #[test]
    fn focused_reading_restores_the_latest_preferences() {
        let mut settings = settings();
        settings.tree_visible = false;
        let mut layout = Layout {
            focused_reading: true,
            ..Layout::default()
        };
        assert_eq!(shown(&layout, 1280., &settings), (Hidden, Hidden));
        layout.resize(px(1280.), px(720.), &settings, |_| true);
        layout.resize(px(720.), px(1280.), &settings, |_| true);
        layout.focused_reading = false;
        assert_eq!(shown(&layout, 1280., &settings), (Hidden, Docked));

        layout.focused_reading = true;
        assert!(layout.show(Panel::Tree, px(1280.), &mut settings));
        assert_eq!(shown(&layout, 1280., &settings), (Docked, Docked));
    }

    #[test]
    fn toggling_a_docked_panel_is_remembered() {
        let mut settings = settings();
        let mut layout = Layout::default();
        assert!(layout.toggle(Panel::Tree, px(1280.), &mut settings));
        assert!(!settings.tree_visible);
        assert_eq!(shown(&layout, 1280., &settings), (Hidden, Docked));
    }

    #[test]
    fn reading_width_excludes_docked_panels_only() {
        let settings = settings();
        let layout = Layout::default();
        let width = |width| {
            layout
                .arrange(px(width), &settings)
                .reading_width(px(width), &settings)
        };
        assert_eq!(width(1162.), px(560.));
        assert_eq!(width(921.), px(560.));
        assert_eq!(width(720.), px(720.));
    }
}
