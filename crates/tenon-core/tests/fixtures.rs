use std::{collections::BTreeMap, fs, path::Path};

use tenon_core::{
    markdown::Document,
    workspace::{EntryKind, Workspace},
};

fn snapshot(directory: &Path, files: &mut BTreeMap<String, Vec<u8>>) {
    for entry in fs::read_dir(directory).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            snapshot(&path, files);
        } else {
            files.insert(path.display().to_string(), fs::read(&path).unwrap());
        }
    }
}

#[test]
fn every_fixture_loads_without_modification() {
    for (name, minimum) in [("markdown", 6), ("experience", 2)] {
        loads_without_modification(name, minimum);
    }
}

fn loads_without_modification(name: &str, minimum: usize) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures")
        .join(name);
    let workspace = Workspace::open(&root, Vec::new()).unwrap();
    let mut before = BTreeMap::new();
    snapshot(workspace.root(), &mut before);
    let mut loaded = 0;
    for entry in workspace.list(workspace.root()).unwrap() {
        if entry.kind != EntryKind::Markdown {
            continue;
        }
        let document = Document::load(&workspace, &entry.path).unwrap();
        assert_eq!(document.source.as_bytes(), fs::read(&entry.path).unwrap());
        for heading in &document.headings {
            assert!(document.display.get(heading.range.clone()).is_some());
        }
        for (offset, _) in document.display.char_indices() {
            let range = document.source_range(0..offset);
            assert!(document.source.get(range).is_some(), "{}", entry.name);
        }
        loaded += 1;
    }
    assert!(loaded >= minimum);
    let mut after = BTreeMap::new();
    snapshot(workspace.root(), &mut after);
    assert_eq!(before, after);
}

#[test]
fn unsafe_images_never_reach_the_renderer() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/markdown");
    let workspace = Workspace::open(&root, Vec::new()).unwrap();
    let document = Document::load(&workspace, &workspace.root().join("links.md")).unwrap();
    assert_eq!(document.images.len(), 1);
    assert!(
        document
            .images
            .values()
            .all(|path| path.starts_with(workspace.root()))
    );
    assert!(
        !document
            .display
            .contains("](https://example.com/tracker.png)")
    );
    assert!(!document.display.contains("secret.png)"));
}
