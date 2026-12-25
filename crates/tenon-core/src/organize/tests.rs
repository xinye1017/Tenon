use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};

use super::*;
use crate::workspace::Workspace;

fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// 整理样本的临时副本。
pub(super) struct Vault {
    directory: tempfile::TempDir,
    pub workspace: Workspace,
    pub scope: Scope,
    pub index: Index,
    pub records: Records,
}

impl Vault {
    pub fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("vault");
        let samples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/organize");
        copy(&samples.join("workspace"), &root);
        let mut scope = Scope::default();
        scope.set_source(Path::new("收件箱"), false);
        scope.add_target(Path::new("算法"));
        scope.add_target(Path::new("计算机网络"));
        let mut vault = Self {
            workspace: Workspace::open(&root, Vec::new()).unwrap(),
            directory,
            scope,
            index: Index::default(),
            records: Records::default(),
        };
        vault.scan();
        vault
    }

    pub fn scan(&mut self) {
        let (workspace, scope) = (&self.workspace, &self.scope);
        let running = AtomicBool::new(false);
        self.index = Index::scan(workspace, scope, &self.index, &running, |_| {}).unwrap();
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.workspace.root().join(name)
    }

    pub fn store(&self) -> Store {
        Store::new(&self.directory.path().join("data"), &self.workspace)
    }

    fn snapshot(&self) -> BTreeMap<PathBuf, (Vec<u8>, std::time::SystemTime)> {
        fn visit(path: &Path, found: &mut BTreeMap<PathBuf, (Vec<u8>, std::time::SystemTime)>) {
            for entry in fs::read_dir(path).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    visit(&path, found);
                } else {
                    let modified = path.metadata().unwrap().modified().unwrap();
                    found.insert(path.clone(), (fs::read(&path).unwrap(), modified));
                }
            }
        }
        let mut found = BTreeMap::new();
        visit(self.workspace.root(), &mut found);
        found
    }
}

fn note(name: &str) -> PathBuf {
    Path::new("收件箱").join(format!("{name}.md"))
}

fn target(name: &str) -> Outcome {
    Outcome::Target(Scope::default().add_target(Path::new(name)))
}

#[test]
fn only_the_authorized_notes_are_indexed() {
    let mut vault = Vault::new();
    let before = vault.snapshot();
    let names: Vec<_> = vault.index.notes.keys().cloned().collect();
    assert_eq!(names, ["T1", "T2", "U1", "U2", "U3", "U4"].map(note));
    assert_eq!(
        vault.index.notes[&note("U1")].headings[0].text,
        "接收窗口与缓冲区"
    );

    // 来源包含目标与排除项时，它们仍不会被读取。
    vault.scope.set_source(Path::new("收件箱"), true);
    vault.scope.excluded.push("收件箱/草稿".into());
    vault.scope.add_target(Path::new("收件箱/归档"));
    for name in ["草稿", "归档", "子目录"] {
        fs::create_dir(vault.path("收件箱").join(name)).unwrap();
        fs::write(vault.path("收件箱").join(name).join("a.md"), "# a").unwrap();
    }
    vault.scan();
    assert_eq!(vault.index.notes.len(), 7);
    assert!(
        vault
            .index
            .notes
            .contains_key(Path::new("收件箱/子目录/a.md"))
    );
    assert!(!vault.scope.allows(Path::new("收件箱/../私人/不应读取.md")));

    let store = vault.store();
    store.save_index(&vault.index).unwrap();
    store.save_records(&vault.records).unwrap();
    store.save_scope(&vault.scope).unwrap();
    for file in fs::read_dir(store.directory()).unwrap() {
        let saved = fs::read_to_string(file.unwrap().path()).unwrap();
        assert!(!saved.contains("SENTINEL") && !saved.contains("不应读取"));
    }
    let after = vault.snapshot();
    assert!(
        before
            .iter()
            .all(|(path, value)| after.get(path) == Some(value))
    );
}

#[test]
fn tags_and_headings_keep_their_source_position() {
    let vault = Vault::new();
    let source = "---\ntitle: x\ntags:\n  - 计算机网络\n  - \"tcp\"\n---\n\n正文 #复习/本周 与 C# 和 #12\n\n\
                  `#代码` [链接](#锚点)\n\n### 小节 `ack`\n";
    fs::write(vault.path("收件箱/T1.md"), source).unwrap();
    let mut index = vault.index.clone();
    assert!(index.update(&vault.workspace, &vault.scope, &note("T1")));
    let found = &index.notes[&note("T1")];
    let tags: Vec<_> = found.tags.iter().map(|tag| tag.text.as_str()).collect();
    assert_eq!(tags, ["计算机网络", "tcp", "复习/本周"]);
    assert_eq!(&source[found.tags[2].range.clone()], "#复习/本周");
    assert_eq!(found.headings[0].text, "小节 ack");
    // 没有改变时不更新。
    assert!(!index.update(&vault.workspace, &vault.scope, &note("T1")));
}

#[test]
fn a_verified_rename_keeps_the_decision() {
    let mut vault = Vault::new();
    let (from, to) = (note("T1"), note("改名"));
    assert!(vault.records.confirm(&vault.index, &from, target("算法")));
    fs::rename(vault.path("收件箱/T1.md"), vault.path("收件箱/改名.md")).unwrap();
    assert!(
        vault
            .records
            .follow_rename(&vault.workspace, &vault.index, &from, &to)
    );
    vault.scan();
    assert_eq!(vault.records.outcome(&to), Some(&target("算法")));

    // 同名重建的文件不是原来的那一篇。
    fs::remove_file(vault.path("收件箱/改名.md")).unwrap();
    fs::write(vault.path("收件箱/新建.md"), "# 最长无重复子串\n").unwrap();
    assert!(
        !vault
            .records
            .follow_rename(&vault.workspace, &vault.index, &to, &note("新建"))
    );
}

#[test]
fn an_offline_rename_needs_confirmation() {
    let mut vault = Vault::new();
    vault
        .records
        .confirm(&vault.index, &note("T1"), target("算法"));
    // 原文件仍在时，副本是独立的笔记。
    fs::copy(vault.path("收件箱/T1.md"), vault.path("收件箱/副本.md")).unwrap();
    vault.scan();
    let suspected = |vault: &Vault| {
        vault
            .records
            .suspected_renames(&vault.workspace, &vault.index)
    };
    assert_eq!(suspected(&vault), []);
    assert_eq!(vault.records.outcome(&note("副本")), None);

    fs::remove_file(vault.path("收件箱/T1.md")).unwrap();
    vault.scan();
    let found = suspected(&vault);
    assert_eq!(found[0].to, [note("副本")]);
    assert_eq!(vault.records.outcome(&note("副本")), None);
    let mut linked = vault.records.clone();
    linked.link(&found[0], &note("副本"));
    assert_eq!(linked.outcome(&note("副本")), Some(&target("算法")));

    // 独立保留后不再询问；候选改变才重新列出。
    vault.records.keep_separate(found[0].clone());
    assert_eq!(suspected(&vault), []);
    fs::copy(vault.path("收件箱/副本.md"), vault.path("收件箱/另一份.md")).unwrap();
    vault.scan();
    assert_eq!(suspected(&vault)[0].to.len(), 2);
    assert_eq!(vault.records.lost(&vault.index).count(), 1);
}

#[test]
fn collections_never_copy_or_delete_files() {
    let mut vault = Vault::new();
    let before = vault.snapshot();
    vault
        .records
        .confirm(&vault.index, &note("T1"), target("算法"));
    let mut windows = Collection {
        name: "滑动窗口".into(),
        filter: Filter {
            heading: "窗口".into(),
            ..Default::default()
        },
        ..Default::default()
    };
    let members = |collection: &Collection| {
        vault
            .index
            .notes
            .iter()
            .filter(|(path, note)| collection.contains(path, note, vault.records.outcome(path)))
            .map(|(path, _)| path.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(members(&windows), ["U1", "U2", "U3"].map(note));
    windows.add(&note("T1"));
    windows.remove(&note("U3"));
    assert_eq!(members(&windows), ["T1", "U1", "U2"].map(note));
    let confirmed = Collection {
        filter: Filter {
            confirmed: Some(true),
            directories: vec!["收件箱".into()],
            ..Default::default()
        },
        ..Default::default()
    };
    assert_eq!(members(&confirmed), [note("T1")]);
    assert_eq!(vault.snapshot(), before);
}

#[test]
fn records_survive_rebuilding_and_damage_is_not_overwritten() {
    let mut vault = Vault::new();
    let store = vault.store();
    vault
        .records
        .confirm(&vault.index, &note("T2"), Outcome::Keep);
    store.save_records(&vault.records).unwrap();
    store.save_scope(&vault.scope).unwrap();
    store.save_index(&vault.index).unwrap();
    fs::write(store.directory().join("index.json"), "{").unwrap();
    assert_eq!(store.index(), Index::default());
    assert_eq!(store.records().unwrap(), vault.records);
    assert_eq!(store.scope().unwrap(), vault.scope);
    assert!(store.export().unwrap().contains("keep"));

    fs::write(store.directory().join("records.json"), "{").unwrap();
    assert!(store.records().is_err());
    store.clear().unwrap();
    assert_eq!(store.records().unwrap(), Records::default());
}

#[test]
fn scanning_can_be_cancelled() {
    let vault = Vault::new();
    let cancelled = AtomicBool::new(true);
    let index = Index::scan(
        &vault.workspace,
        &vault.scope,
        &vault.index,
        &cancelled,
        |_| {},
    );
    assert_eq!(index, None);
}

fn sample_rules(name: &str) -> RuleSet {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/organize");
    let source = fs::read_to_string(path.join(name)).unwrap();
    // 样本使用短名称，应用使用由路径得出的 ID。
    let mut rules = RuleSet::parse(&source).unwrap();
    for rule in &mut rules.rules {
        let name = if rule.target == "algo" {
            "算法"
        } else {
            "计算机网络"
        };
        rule.target = Scope::default().add_target(Path::new(name));
    }
    rules
}

#[test]
fn rules_suggest_or_abstain_with_evidence() {
    let mut vault = Vault::new();
    let mut judgments = Judgments::default();
    assert_eq!(
        judgments.refresh(&vault.index, &sample_rules("rules-r2.json"), &vault.scope),
        6
    );
    let net = Scope::default().add_target(Path::new("计算机网络"));
    for name in ["T2", "U1", "U2"] {
        assert_eq!(judgments.get(&note(name)).target(), Some(net.as_str()));
    }
    assert_eq!(judgments.get(&note("U3")), &Judgment::Unknown);
    assert!(matches!(judgments.get(&note("U4")), Judgment::Conflict(found) if found.len() == 2));
    let evidence = &judgments.get(&note("U1")).evidence()[0];
    let source = fs::read_to_string(vault.path("收件箱/U1.md")).unwrap();
    assert!(source[evidence.range.clone().unwrap()].contains("接收窗口"));

    // 只重算改变的一篇。
    fs::write(vault.path("收件箱/U3.md"), "# 接收窗口与滑动窗口\n").unwrap();
    vault.scan();
    let rules = sample_rules("rules-r2.json");
    assert_eq!(judgments.refresh(&vault.index, &rules, &vault.scope), 1);
    assert_eq!(judgments.get(&note("U3")).target(), Some(net.as_str()));
    // 移除目标后，指向它的规则不再起作用。
    vault.scope.remove_target(&net);
    judgments.refresh(&vault.index, &rules, &vault.scope);
    assert_eq!(judgments.get(&note("U1")), &Judgment::Unknown);
}

#[test]
fn model_answers_are_checked_item_by_item() {
    use classify::{Answer, Request};
    let mut vault = Vault::new();
    let paths = ["U1", "U2", "U3", "U4"].map(note);
    let request = Request::new(
        &vault.index,
        &vault.scope,
        paths.iter().map(PathBuf::as_path),
    );
    let prompt = request.prompt();
    assert!(prompt.contains("接收窗口与缓冲区") && !prompt.contains("收件箱"));
    let net = Scope::default().add_target(Path::new("计算机网络"));
    let reply = format!(
        r#"```json
[
  {{"item": "u1", "decision": "suggest", "target": "{net}", "evidence": ["h2"], "reason": "接收窗口"}},
  {{"item": "u2", "decision": "suggest", "target": "../私人", "evidence": ["h2"], "reason": "x"}},
  {{"item": "u3", "decision": "suggest", "target": "{net}", "evidence": ["h9"], "reason": "x"}},
  {{"item": "u4", "decision": "abstain", "target": null, "evidence": [], "reason": "两类都像"}},
  {{"item": "u7", "decision": "abstain", "target": null}}
]
```"#
    );
    let answers = request.parse(&reply).unwrap();
    assert!(
        matches!(&answers[&paths[0]].answer, Answer::Suggest { evidence, .. }
        if evidence[0].text == "接收窗口与缓冲区")
    );
    assert_eq!(answers[&paths[1]].answer, Answer::Refused);
    assert_eq!(answers[&paths[2]].answer, Answer::Refused);
    assert_eq!(answers[&paths[3]].answer, Answer::Abstain);
    assert_eq!(answers.len(), 4);

    // 重复的回答都不采用，缺失的保持待判断。
    let twice = r#"[{"item": "u1", "decision": "abstain", "target": null}, {"item": "u1", "decision": "abstain", "target": null}]"#;
    let answers = request.parse(twice).unwrap();
    assert!(
        answers
            .values()
            .all(|candidate| candidate.answer == Answer::Refused)
    );
    assert!(request.parse("我认为应该归入网络").is_err());

    assert!(answers[&paths[0]].is_current(&vault.index, &vault.scope, &paths[0]));
    fs::write(vault.path("收件箱/U1.md"), "# 已修改\n").unwrap();
    vault.scan();
    assert!(!answers[&paths[0]].is_current(&vault.index, &vault.scope, &paths[0]));
}
