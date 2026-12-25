// `super::*` 带入了 GPUI 的同名属性宏。
use core::prelude::v1::test;
use std::fs;

use gpui_kit::TestAppContext;

use super::*;

struct Fixture {
    _directory: tempfile::TempDir,
    root: PathBuf,
    view: Entity<FileTreeView>,
}

impl Fixture {
    /// 工作区中有 `a/旧.md`，根目录已读取。
    fn open(cx: &mut TestAppContext) -> Self {
        let directory = tempfile::tempdir().unwrap();
        fs::create_dir(directory.path().join("a")).unwrap();
        fs::write(directory.path().join("a/旧.md"), "").unwrap();
        let workspace = Workspace::open(directory.path(), Vec::new()).unwrap();
        let root = workspace.root().to_owned();
        let view = cx.new(|cx| FileTreeView::new(workspace, cx));
        cx.run_until_parked();
        Self {
            _directory: directory,
            root,
            view,
        }
    }

    fn names(&self, cx: &TestAppContext) -> Vec<String> {
        self.view.read_with(cx, |view, _| {
            let rows = view.tree.rows().iter();
            rows.map(|row| row.entry.name.clone()).collect()
        })
    }
}

#[gpui_kit::test]
fn a_late_listing_does_not_replace_a_newer_one(cx: &mut TestAppContext) {
    let fixture = Fixture::open(cx);
    let root = &fixture.root;
    fixture.view.update(cx, |view, cx| {
        let first = view.begin_load(root);
        let old = view.workspace.list(root);
        fs::write(root.join("新.md"), "").unwrap();
        let second = view.begin_load(root);
        let new = view.workspace.list(root);
        view.finish_load(root, second, new, cx);
        view.finish_load(root, first, old, cx);
    });
    assert_eq!(fixture.names(cx), ["a", "新.md"]);
}

#[gpui_kit::test]
fn a_late_failure_does_not_remove_a_recreated_directory(cx: &mut TestAppContext) {
    let fixture = Fixture::open(cx);
    let a = fixture.root.join("a");
    fixture.view.update(cx, |view, cx| {
        view.tree.expand(&a);
        let first = view.begin_load(&a);
        let missing = view.workspace.list(&fixture.root.join("不存在"));
        let second = view.begin_load(&a);
        let new = view.workspace.list(&a);
        view.finish_load(&a, second, new, cx);
        view.finish_load(&a, first, missing, cx);
    });
    assert_eq!(fixture.names(cx), ["a", "旧.md"]);
}

#[gpui_kit::test]
fn changes_during_the_first_listing_are_kept(cx: &mut TestAppContext) {
    let fixture = Fixture::open(cx);
    let a = fixture.root.join("a");
    fixture.view.update(cx, |view, cx| {
        view.tree.expand(&a);
        let first = view.begin_load(&a);
        let old = view.workspace.list(&a);
        let added = a.join("新.md");
        fs::write(&added, "").unwrap();
        let changes = Changes {
            paths: [added].into(),
            ..Default::default()
        };
        view.apply_changes(&changes, cx);
        view.finish_load(&a, first, old, cx);
    });
    cx.run_until_parked();
    let mut names = fixture.names(cx);
    names.sort();
    assert_eq!(names, ["a", "新.md", "旧.md"]);
}
