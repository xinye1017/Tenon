use std::{
    fs,
    path::{Path, PathBuf},
};

use gpui_kit::{
    AppContext as _, Entity, Focusable as _, TestAppContext, VisualTestContext, base::Root, px,
    size,
};
use tenon_core::settings::Settings;

use super::{Display, History, Panel, Tenon, rename_path};

/// 用合成样本打开应用的完整视图。设置写入临时目录，并禁止启动本机安装的 Agent。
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
        let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/experience");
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
    for name in ["a", "b", "c"] {
        history.visit(name.into());
    }
    assert_eq!(history.step(-1), Some("b".into()));
    history.visit("d".into());
    assert!(!history.can_step(1));
    assert_eq!(history.step(-1), Some("b".into()));
    assert_eq!(history.step(-1), Some("a".into()));
    assert_eq!(history.step(-1), None);
    assert_eq!(history.step(1), Some("b".into()));
}

#[test]
fn renames_files_and_parent_directories() {
    let renamed =
        |from: &str, to: &str| rename_path(Path::new("v/a/n.md"), Path::new(from), Path::new(to));
    assert_eq!(renamed("v/a/n.md", "v/m.md"), Some(PathBuf::from("v/m.md")));
    assert_eq!(renamed("v/a", "v/b"), Some(PathBuf::from("v/b/n.md")));
    assert_eq!(renamed("v/other", "v/b"), None);
}
