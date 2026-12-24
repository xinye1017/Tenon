use std::{
    fs,
    path::{Path, PathBuf},
};

use gpui_kit::{
    AppContext as _, Entity, Focusable as _, ScrollDelta, ScrollEvent, TestAppContext,
    VisualTestContext, base::Root, point, px, size,
};
use tenon_core::{settings::Settings, watcher::Changes};

use super::{Display, History, Panel, Quote, Tenon, Visit, rename_path};

/// 用合成样本的副本打开应用的完整视图。设置写入临时目录，并禁止启动本机安装的 Agent。
struct App<'a> {
    data: tempfile::TempDir,
    view: Entity<Tenon>,
    cx: &'a mut VisualTestContext,
}

impl<'a> App<'a> {
    fn open(width: f32, cx: &'a mut TestAppContext) -> Self {
        let data = tempfile::tempdir().unwrap();
        fs::write(
            data.path().join("settings.toml"),
            "tree_width = 240.0\nassistant_width = 360.0\n\
             [executables]\ncodex = \"missing\"\nclaude = \"missing\"\n",
        )
        .unwrap();
        let sample = data.path().join("vault");
        fs::create_dir(&sample).unwrap();
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/experience");
        for name in ["滑动窗口.md", "双指针.md"] {
            fs::copy(fixtures.join(name), sample.join(name)).unwrap();
        }
        cx.update(|cx| {
            gpui_kit::init(cx);
            tenon_ui::file_tree::init(cx);
            tenon_ui::reader::init(cx);
            super::init(cx);
        });
        let mut view = None;
        let window = cx.open_window(size(px(width), px(800.)), |window, cx| {
            let content = cx.new(|cx| Tenon::new(data.path().to_owned(), Some(sample), window, cx));
            view = Some(content.clone());
            Root::new(content, window, cx)
        });
        let cx = VisualTestContext::from_window(window.into(), cx).into_mut();
        cx.run_until_parked();
        let mut app = Self {
            data,
            view: view.unwrap(),
            cx,
        };
        app.navigate("滑动窗口.md");
        app
    }

    fn navigate(&mut self, name: &str) {
        self.view.update(self.cx, |view, cx| {
            let path = view.session.as_ref().unwrap().workspace.root().join(name);
            view.navigate(path, None, cx);
        });
        self.cx.run_until_parked();
    }

    fn resize(&mut self, width: f32) {
        self.cx.simulate_resize(size(px(width), px(800.)));
        self.cx.run_until_parked();
    }

    fn press(&mut self, keys: &str) {
        self.cx.simulate_keystrokes(keys);
        self.cx.run_until_parked();
    }

    fn shown(&self) -> (Display, Display) {
        self.view.read_with(self.cx, |view, _| {
            let shown = view.layout.arrange(view.width, &view.settings);
            (shown.tree, shown.assistant)
        })
    }

    fn in_use(&mut self, panel: Panel) -> bool {
        self.view
            .clone()
            .update_in(self.cx, |view, window, cx| view.in_use(panel, window, cx))
    }

    fn reading(&mut self) -> bool {
        self.view.clone().update_in(self.cx, |view, window, cx| {
            view.reader()
                .is_some_and(|reader| reader.focus_handle(cx).is_focused(window))
        })
    }

    fn saved(&self) -> Settings {
        Settings::load(self.data.path()).unwrap()
    }
}

#[gpui_kit::test]
fn covering_panels_take_and_return_focus(cx: &mut TestAppContext) {
    let mut app = App::open(720., cx);
    app.press("f11 f11");
    assert!(app.reading());
    assert_eq!(app.shown(), (Display::Hidden, Display::Hidden));

    app.press("ctrl-j");
    assert_eq!(app.shown(), (Display::Hidden, Display::Covering));
    assert!(app.in_use(Panel::Assistant));
    app.press("tab tab tab tab tab tab tab");
    assert!(app.in_use(Panel::Assistant));

    app.press("escape");
    assert_eq!(app.shown(), (Display::Hidden, Display::Hidden));
    assert!(app.reading());

    app.press("ctrl-j ctrl-b");
    assert_eq!(app.shown(), (Display::Covering, Display::Hidden));
    assert!(app.in_use(Panel::Tree));
    app.press("ctrl-b");
    assert!(app.reading());
    let saved = app.saved();
    assert!(saved.tree_visible && saved.assistant_visible);
}

#[gpui_kit::test]
fn resizing_keeps_preferences_and_the_panel_in_use(cx: &mut TestAppContext) {
    let mut app = App::open(1280., cx);
    assert_eq!(app.shown(), (Display::Docked, Display::Docked));
    app.press("f11 f11");
    for width in [1000., 800., 720.] {
        app.resize(width);
    }
    assert_eq!(app.shown(), (Display::Hidden, Display::Hidden));
    assert!(app.reading());
    app.resize(1280.);
    assert_eq!(app.shown(), (Display::Docked, Display::Docked));

    app.view.clone().update_in(app.cx, |view, window, cx| {
        view.focus_panel(Panel::Assistant, window, cx);
    });
    app.resize(800.);
    assert_eq!(app.shown(), (Display::Hidden, Display::Covering));
    assert!(app.in_use(Panel::Assistant));
    app.press("escape");
    assert!(app.reading());
    app.resize(1280.);
    let saved = app.saved();
    assert_eq!((saved.tree_width, saved.assistant_width), (240., 360.));
}

#[gpui_kit::test]
fn escape_closes_one_layer_at_a_time(cx: &mut TestAppContext) {
    let mut app = App::open(1280., cx);
    app.press("f11");
    assert_eq!(app.shown(), (Display::Hidden, Display::Hidden));
    app.press("ctrl-f escape");
    assert!(
        app.view
            .read_with(app.cx, |view, _| view.layout.focused_reading)
    );
    app.press("escape");
    assert_eq!(app.shown(), (Display::Docked, Display::Docked));
    assert!(app.reading());
}

#[gpui_kit::test]
fn asking_in_a_narrow_window_covers_the_text(cx: &mut TestAppContext) {
    let mut app = App::open(720., cx);
    app.press("ctrl-l");
    assert_eq!(app.shown(), (Display::Hidden, Display::Covering));
    assert!(app.in_use(Panel::Assistant));
    app.press("escape");
    assert!(app.reading());
}

#[gpui_kit::test]
fn opening_a_file_from_the_covering_tree_returns_to_reading(cx: &mut TestAppContext) {
    let mut app = App::open(720., cx);
    app.press("ctrl-b down enter");
    assert_eq!(app.shown(), (Display::Hidden, Display::Hidden));
    // 快捷键仍然有效。
    app.press("ctrl-j");
    assert_eq!(app.shown(), (Display::Hidden, Display::Covering));
}

#[test]
fn history_discards_the_forward_branch() {
    let mut history = History::default();
    let path = |visit: Option<&Visit>| visit.map(|visit| visit.path.display().to_string());
    for name in ["a", "b", "c"] {
        history.visit(name.into());
    }
    assert_eq!(path(history.step(-1)).as_deref(), Some("b"));
    history.visit("d".into());
    assert!(!history.can_step(1));
    assert_eq!(path(history.step(-1)).as_deref(), Some("b"));
    assert_eq!(path(history.step(-1)).as_deref(), Some("a"));
    assert!(history.step(-1).is_none());
    assert_eq!(path(history.step(1)).as_deref(), Some("b"));
}

#[test]
fn renames_files_and_parent_directories() {
    let renamed =
        |from: &str, to: &str| rename_path(Path::new("v/a/n.md"), Path::new(from), Path::new(to));
    assert_eq!(renamed("v/a/n.md", "v/m.md"), Some(PathBuf::from("v/m.md")));
    assert_eq!(renamed("v/a", "v/b"), Some(PathBuf::from("v/b/n.md")));
    assert_eq!(renamed("v/other", "v/b"), None);
}

impl App<'_> {
    /// 原文 `text` 首次出现处与视口顶部的距离；未绘制时为 `None`。
    fn top_of(&self, text: &str) -> Option<f32> {
        self.view.read_with(self.cx, |view, cx| {
            let reader = view.reader()?;
            let reader = reader.read(cx);
            let offset = reader.document().display.find(text)?;
            reader.top_of(offset, cx).map(f32::from)
        })
    }

    #[track_caller]
    fn assert_visible(&self, text: &str) -> f32 {
        let top = self.top_of(text);
        assert!(
            top.is_some_and(|top| (0. ..720.).contains(&top)),
            "{text}: {top:?}"
        );
        top.unwrap()
    }

    #[track_caller]
    fn assert_top(&self, text: &str, expected: f32) {
        let top = self.top_of(text);
        assert!(
            top.is_some_and(|top| (top - expected).abs() < 2.),
            "{text}: {top:?}，应为 {expected}"
        );
    }

    /// 执行若干帧，等待跳转与恢复完成。
    fn settle(&mut self) {
        for _ in 0..8 {
            self.cx.update(|window, cx| {
                window.simulate_next_frame(cx);
            });
            self.cx.run_until_parked();
        }
    }

    fn jump(&mut self, heading: &str) {
        let reader = self
            .view
            .read_with(self.cx, |view, _| view.reader().unwrap());
        assert!(reader.update(self.cx, |reader, cx| reader.jump_to_heading(heading, cx)));
        self.settle();
    }

    fn scroll(&mut self, distance: f32) {
        self.cx.simulate_event(ScrollEvent {
            position: point(px(500.), px(400.)),
            delta: ScrollDelta::Pixels(point(px(0.), px(-distance))),
            ..Default::default()
        });
        self.settle();
    }
}

const EXAMPLE: &str = "字符串 `abba` 很短";

#[gpui_kit::test]
fn reflowing_keeps_the_first_visible_line(cx: &mut TestAppContext) {
    let mut app = App::open(1280., cx);
    app.settle();
    app.jump("例子：abba");
    app.scroll(150.);
    let line = "读到最后一个";
    let top = app.assert_visible(line);
    for width in [900., 760., 720., 1000., 1280.] {
        app.resize(width);
    }
    app.settle();
    app.assert_top(line, top);
}

#[gpui_kit::test]
fn a_found_match_stays_in_place(cx: &mut TestAppContext) {
    let mut app = App::open(1280., cx);
    app.settle();
    app.press("ctrl-f");
    app.cx.simulate_input("很短，却同时");
    app.settle();
    let top = app.assert_visible(EXAMPLE);
    for keys in ["ctrl-shift-o", "ctrl-shift-o", "ctrl-b", "ctrl-j", "f11"] {
        app.press(keys);
        app.settle();
        app.assert_top(EXAMPLE, top);
    }
    for theme in ["dark", "light", "paper"] {
        app.view.clone().update(app.cx, |view, cx| {
            view.themes
                .update(cx, |themes, cx| themes.select(theme.into(), cx));
        });
        app.settle();
        app.assert_top(EXAMPLE, top);
    }
    app.press("alt-left");
    app.settle();
    app.assert_visible("逐个枚举子串");
}

#[gpui_kit::test]
fn history_returns_to_the_place_before_each_jump(cx: &mut TestAppContext) {
    let mut app = App::open(1280., cx);
    app.settle();
    app.jump("复杂度");
    app.scroll(60.);
    let line = "与枚举方法相比";
    let top = app.assert_visible(line);
    app.jump("思路");
    assert_ne!(app.top_of(line), Some(top));
    app.press("alt-left");
    app.settle();
    app.assert_top(line, top);

    app.navigate("双指针.md");
    app.settle();
    app.press("alt-left");
    app.settle();
    app.assert_top(line, top);
    app.press("alt-right");
    app.settle();
    app.assert_visible("两个指针从左到右移动");
}

#[gpui_kit::test]
fn external_edits_keep_the_line_being_read(cx: &mut TestAppContext) {
    let mut app = App::open(1280., cx);
    app.settle();
    app.jump("复杂度");
    let line = "与枚举方法相比";
    let top = app.assert_visible(line);
    let path = app.data.path().join("vault/滑动窗口.md");
    let source = fs::read_to_string(&path).unwrap();
    let inserted = "新增的段落 🙂，见[[双指针|左右指针]]。\n\n".repeat(30);
    fs::write(
        &path,
        source.replace("## 思路\n", &format!("## 思路\n\n{inserted}")),
    )
    .unwrap();
    app.reload();
    app.assert_top(line, top);
}

#[gpui_kit::test]
fn scrolling_discards_a_pending_restore(cx: &mut TestAppContext) {
    let mut app = App::open(1280., cx);
    app.settle();
    app.jump("复杂度");
    let place = app.view.read_with(app.cx, |view, cx| {
        view.reader().unwrap().read(cx).place(cx).unwrap()
    });
    app.jump("思路");
    let top = app.assert_visible("字符不在窗口中");
    app.view.clone().update(app.cx, |view, cx| {
        let reader = view.reader().unwrap();
        reader.update(cx, |reader, cx| reader.restore(place, cx));
    });
    app.scroll(40.);
    app.assert_top("字符不在窗口中", top - 40.);
}

impl App<'_> {
    fn quote(&self, text: &str) -> Quote {
        self.view.read_with(self.cx, |view, cx| {
            let reader = view.reader().unwrap();
            let document = reader.read(cx).document().clone();
            let start = document.source.find(text).unwrap();
            Quote::new(&document, start..start + text.len()).unwrap()
        })
    }

    fn open_reference(&mut self, quote: &Quote) {
        let anchor = quote.anchor().unwrap().clone();
        self.view.clone().update_in(self.cx, |view, window, cx| {
            view.open_reference(anchor, window, cx);
        });
        self.settle();
    }
}

#[gpui_kit::test]
fn a_reference_returns_to_its_text_and_back(cx: &mut TestAppContext) {
    let mut app = App::open(720., cx);
    app.settle();
    let line = "时间复杂度为 O(n)";
    let quote = app.quote(line);
    let title = app.assert_visible("逐个枚举子串");
    app.press("ctrl-j");
    app.open_reference(&quote);
    assert_eq!(app.shown(), (Display::Hidden, Display::Hidden));
    assert!(app.reading());
    app.assert_visible(line);
    app.press("alt-left");
    app.settle();
    app.assert_top("逐个枚举子串", title);

    app.navigate("双指针.md");
    app.settle();
    app.open_reference(&quote);
    app.assert_visible(line);
}

#[gpui_kit::test]
fn a_reference_from_another_workspace_is_refused(cx: &mut TestAppContext) {
    let mut app = App::open(1280., cx);
    app.settle();
    let mut document = app.view.read_with(app.cx, |view, cx| {
        (**view.reader().unwrap().read(cx).document()).clone()
    });
    for (workspace, path) in [("elsewhere", "滑动窗口.md"), ("", "../../outside.md")] {
        if workspace.is_empty() {
            document.id.workspace = app.data.path().join("vault");
        } else {
            document.id.workspace = workspace.into();
        }
        document.id.path = path.into();
        let quote = Quote::new(&document, 0..document.source.find('\n').unwrap()).unwrap();
        let before = app.view.read_with(app.cx, |view, _| view.breadcrumb());
        app.open_reference(&quote);
        app.view.read_with(app.cx, |view, _| {
            assert!(view.notice.is_some());
            assert_eq!(view.breadcrumb(), before);
        });
    }
}

impl App<'_> {
    /// 直接触发重新读取，不依赖文件监听的时间。
    fn reload(&mut self) {
        self.view.clone().update(self.cx, |view, cx| {
            let changes = Changes {
                rescan: true,
                ..Changes::default()
            };
            view.apply_changes(&changes, cx);
        });
        self.cx.run_until_parked();
        self.settle();
    }
}
