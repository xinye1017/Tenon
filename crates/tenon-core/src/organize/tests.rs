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

fn apply(index: &mut Index, vault: &Vault, path: &Path) -> bool {
    let touched = index.touch(path, true);
    let found = touched.read(&vault.workspace, &vault.scope).unwrap();
    index.apply(path, found)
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
    assert!(apply(&mut index, &vault, &note("T1")));
    let found = &index.notes[&note("T1")];
    let tags: Vec<_> = found.tags.iter().map(|tag| tag.text.as_str()).collect();
    assert_eq!(tags, ["计算机网络", "tcp", "复习/本周"]);
    assert_eq!(&source[found.tags[2].range.clone()], "#复习/本周");
    assert_eq!(found.headings[0].text, "小节 ack");
    // 没有改变时不更新。
    assert!(!apply(&mut index, &vault, &note("T1")));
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
    let suspected = |vault: &Vault| vault.records.suspected_renames(&vault.index);
    assert_eq!(suspected(&vault), []);
    assert_eq!(vault.records.outcome(&note("副本")), None);

    fs::remove_file(vault.path("收件箱/T1.md")).unwrap();
    vault.scan();
    let found = suspected(&vault);
    assert_eq!(found[0].to, [note("副本")]);
    assert_eq!(vault.records.outcome(&note("副本")), None);
    // 确认之前不对改名后的笔记提问。
    let judgments = Judgments::default();
    let ask = |suspected: &[SuspectedRename]| {
        let mut round = Round::default();
        let mut asked = Vec::new();
        while let Some(question) = round.next(&vault.index, &vault.records, &judgments, suspected) {
            asked.push(question.path.clone());
            asked.extend(question.related.iter().cloned());
            round.finish(&question);
        }
        asked
    };
    assert!(ask(&[]).contains(&note("副本")));
    assert!(!ask(&found).contains(&note("副本")));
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
        &Recall::new(&vault.scope, &RuleSet::default(), &vault.records),
        "",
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

#[test]
fn many_targets_are_narrowed_before_asking_the_model() {
    use classify::{Answer, Request};
    let mut vault = Vault::new();
    for number in 0..200 {
        vault
            .scope
            .add_target(&PathBuf::from(format!("无关 {number}")));
    }
    vault.scan();
    let rules = sample_rules("rules-r2.json");
    let recall = Recall::new(&vault.scope, &rules, &vault.records);
    let paths = [note("U1")];
    let request = Request::new(
        &vault.index,
        &vault.scope,
        &recall,
        "",
        paths.iter().map(PathBuf::as_path),
    );
    let (offered, all) = request.candidates();
    assert_eq!((offered, all), (20, vault.scope.targets.len()));
    let hidden = vault.scope.targets.last().unwrap();
    assert!(!request.prompt().contains(&hidden.id));
    // 没有提供给模型的类别，即使存在也不采用。
    let reply = format!(
        r#"[{{"item": "u1", "decision": "suggest", "target": "{}", "evidence": ["h1"], "reason": ""}}]"#,
        hidden.id
    );
    assert_eq!(
        request.parse(&reply).unwrap()[&paths[0]].answer,
        Answer::Refused
    );
}

#[test]
fn notes_used_for_learning_never_return_to_the_holdout() {
    let mut vault = Vault::new();
    for name in ["U1", "U2", "U3"] {
        vault
            .records
            .confirm(&vault.index, &note(name), target("计算机网络"));
    }
    let holdout = |vault: &Vault| -> Vec<_> {
        let paths = vault.records.holdout(&vault.index);
        paths.map(Path::to_owned).collect()
    };
    assert_eq!(holdout(&vault), [note("U1"), note("U2"), note("U3")]);
    vault.records.learn(&vault.index, &note("U1"), "");
    assert_eq!(holdout(&vault), [note("U2"), note("U3")]);
    // 请求只含示例，不含留出的笔记。
    let request = refine::Request::new(&vault.records, &RuleSet::default(), "", &vault.scope);
    assert_eq!(request.paths().collect::<Vec<_>>(), [note("U1")]);
    let prompt = request.prompt();
    for path in holdout(&vault) {
        for heading in &vault.index.notes[&path].headings {
            assert!(!prompt.contains(&heading.text), "{}", heading.text);
        }
    }
    // 模型已经见过，撤回示例后也不能用来核对。
    vault.records.forget_example(&note("U1"));
    assert_eq!(holdout(&vault), [note("U2"), note("U3")]);
    vault.records.rename(&note("U1"), &note("U2"));
    assert_eq!(holdout(&vault), [note("U3")]);
}

#[test]
fn the_most_representative_note_is_asked_once() {
    let mut vault = Vault::new();
    let net = target("计算机网络");
    vault
        .records
        .confirm(&vault.index, &note("T1"), target("算法"));
    vault
        .records
        .confirm(&vault.index, &note("T2"), net.clone());
    let mut judgments = Judgments::default();
    judgments.refresh(&vault.index, &sample_rules("rules-r1.json"), &vault.scope);
    let mut round = Round::default();
    let question = round
        .next(&vault.index, &vault.records, &judgments, &[])
        .unwrap();
    assert_eq!(question.path, note("U1"));
    assert_eq!(question.related, [note("U2")]);
    assert_eq!(question.shared.as_deref(), Some("接收窗口"));

    // 只确认 U1，不替 U2 确认，本轮也不再问 U2。
    vault.records.confirm(&vault.index, &note("U1"), net);
    round.finish(&question);
    assert!(vault.records.outcome(&note("U2")).is_none());
    let next = round
        .next(&vault.index, &vault.records, &judgments, &[])
        .unwrap();
    assert_eq!(next.path, note("U4"));

    // 跳过计入次数；依据没有改变时，重新打开也不再询问。
    let note_u4 = &vault.index.notes[&note("U4")];
    vault
        .records
        .skip(&note("U4"), note_u4, judgments.get(&note("U4")));
    round.finish(&next);
    let last = round
        .next(&vault.index, &vault.records, &judgments, &[])
        .unwrap();
    round.finish(&last);
    assert!(round.is_finished());
    assert_eq!(
        round.next(&vault.index, &vault.records, &judgments, &[]),
        None
    );
    let reopened = Round::default()
        .next(&vault.index, &vault.records, &judgments, &[])
        .unwrap();
    assert_ne!(reopened.path, note("U4"));
    judgments.refresh(&vault.index, &RuleSet::default(), &vault.scope);
    assert!(
        !vault
            .records
            .is_skipped(&note("U4"), note_u4, judgments.get(&note("U4")))
    );
}

#[test]
fn notes_without_headings_are_grouped_by_name_and_tag() {
    let mut vault = Vault::new();
    for name in ["T1", "T2", "U1", "U2", "U3", "U4"] {
        fs::remove_file(vault.path(&format!("收件箱/{name}.md"))).unwrap();
    }
    for (name, text) in [
        ("编译 cache 一", "正文 #构建"),
        ("cache 二", "正文"),
        ("杂记", "正文"),
    ] {
        fs::write(vault.path(&format!("收件箱/{name}.md")), text).unwrap();
    }
    vault.scan();
    let question = Round::default()
        .next(&vault.index, &vault.records, &Judgments::default(), &[])
        .unwrap();
    assert_eq!(question.path, note("cache 二"));
    assert_eq!(question.shared.as_deref(), Some("cache"));
}

#[test]
fn only_permitted_confirmations_become_examples() {
    let mut vault = Vault::new();
    assert!(!vault.records.learn(&vault.index, &note("T1"), ""));
    vault
        .records
        .confirm(&vault.index, &note("T1"), target("算法"));
    assert!(vault.records.examples.is_empty());
    assert!(vault.records.learn(&vault.index, &note("T1"), ""));
    assert!(vault.records.is_example(&note("T1")));
    vault.records.withdraw(&note("T1"));
    assert!(vault.records.examples.is_empty());
}

#[test]
fn drafts_follow_examples_and_expire_with_them() {
    let mut vault = Vault::new();
    for (name, folder) in [("T1", "算法"), ("T2", "计算机网络"), ("U1", "计算机网络")] {
        vault
            .records
            .confirm(&vault.index, &note(name), target(folder));
        vault.records.learn(&vault.index, &note(name), "");
    }
    let none = RuleSet::default();
    let draft = Proposal::draft(&vault.index, &vault.records, &none, &vault.scope);
    let words: Vec<_> = draft
        .rules
        .rules
        .iter()
        .map(|rule| rule.all.concat())
        .collect();
    assert_eq!(words, ["子串", "ACK", "接收窗口"]);
    assert!(draft.unresolved.is_empty());
    let mut judgments = Judgments::default();
    judgments.refresh(&vault.index, &draft.rules, &vault.scope);
    assert_eq!(
        judgments.get(&note("U2")).target(),
        judgments.get(&note("U1")).target()
    );
    assert_eq!(judgments.get(&note("U3")), &Judgment::Unknown);

    // 已能解释示例时没有变化。
    let again = Proposal::draft(&vault.index, &vault.records, &draft.rules, &vault.scope);
    assert!(again.is_unchanged(&draft.rules));

    assert!(draft.is_current(&vault.records, &none, &vault.scope));
    vault.records.withdraw(&note("U1"));
    assert!(!draft.is_current(&vault.records, &none, &vault.scope));
}

#[test]
fn drafts_never_contradict_confirmed_notes() {
    let mut vault = Vault::new();
    vault
        .records
        .confirm(&vault.index, &note("U4"), Outcome::Keep);
    vault
        .records
        .confirm(&vault.index, &note("T1"), target("算法"));
    vault.records.learn(&vault.index, &note("T1"), "");
    let none = RuleSet::default();
    let draft = Proposal::draft(&vault.index, &vault.records, &none, &vault.scope);
    let mut judgments = Judgments::default();
    judgments.refresh(&vault.index, &draft.rules, &vault.scope);
    assert_eq!(judgments.get(&note("U4")), &Judgment::Unknown);
    assert!(judgments.get(&note("T1")).target().is_some());
}

#[test]
fn refinements_only_change_rules_and_guidance() {
    let mut vault = Vault::new();
    vault
        .records
        .confirm(&vault.index, &note("U1"), target("计算机网络"));
    let rules = sample_rules("rules-r1.json");
    assert!(
        refine::Request::new(&vault.records, &rules, "", &vault.scope)
            .check()
            .is_err()
    );
    vault.records.learn(&vault.index, &note("U1"), "说的是协议");
    let request = refine::Request::new(&vault.records, &rules, "旧说明", &vault.scope);
    let prompt = request.prompt();
    assert!(prompt.contains("接收窗口与缓冲区") && prompt.contains("说的是协议"));
    assert!(prompt.contains("旧说明"));
    assert!(!prompt.contains("收件箱") && !prompt.contains("调整接收窗口"));

    let net = Scope::default().add_target(Path::new("计算机网络"));
    let reply = |target: &str, extra: &str| {
        format!(
            r#"{{"add": [{{"field": "heading", "all": ["接收窗口"], "target": "{target}"}}], "remove": ["r1"], "guidance": "协议归网络", "question": "滑动窗口归哪类？"{extra}}}"#
        )
    };
    let proposal = request.parse(&reply(&net, "")).unwrap();
    assert_eq!(proposal.rules.rules.len(), 2);
    assert_eq!(proposal.guidance.as_deref(), Some("协议归网络"));
    assert_eq!(proposal.question, "滑动窗口归哪类？");
    assert!(proposal.is_current(&vault.records, &rules, &vault.scope));
    assert!(request.parse(&reply("../私人", "")).is_err());
    assert!(request.parse(&reply(&net, r#", "scope": "全部""#)).is_err());
    assert!(request.parse(r#"{"add": [], "remove": ["r9"]}"#).is_err());
}

/// 与样本对应的已确认历史：T1、T2、U1。
fn confirmed_vault() -> Vault {
    let mut vault = Vault::new();
    for (name, folder) in [("T1", "算法"), ("T2", "计算机网络"), ("U1", "计算机网络")] {
        vault
            .records
            .confirm(&vault.index, &note(name), target(folder));
        vault.records.learn(&vault.index, &note(name), "");
    }
    vault
}

fn review(vault: &Vault, before: &RuleSet, after: RuleSet) -> Review {
    let mut proposal = Proposal::draft(&vault.index, &vault.records, before, &vault.scope);
    proposal.rules = after;
    Review::new(
        &vault.index,
        &vault.records,
        before,
        &proposal,
        &vault.scope,
    )
}

#[test]
fn review_lists_every_change_and_passes_without_a_holdout() {
    let vault = confirmed_vault();
    let r1 = sample_rules("rules-r1.json");
    let review = review(&vault, &r1, sample_rules("rules-r2.json"));
    assert!(review.is_passed());
    assert_eq!(review.checked, 3);
    let changed: Vec<_> = review.changes.iter().map(|change| &change.path).collect();
    assert_eq!(changed, [&note("U2")]);
    assert_eq!(review.new_suggestions().count(), 1);
}

#[test]
fn locks_do_not_hide_regressions() {
    let mut vault = confirmed_vault();
    let none = RuleSet::default();
    let r2 = sample_rules("rules-r2.json");
    // 正确的建议退为待判断。
    let lost = review(&vault, &r2, sample_rules("rules-r1.json"));
    assert_eq!(lost.regressions.len(), 1);
    assert_eq!(lost.regressions[0].path, note("U1"));
    // 用户主动停用时可以接受。
    let r1 = sample_rules("rules-r1.json");
    let withdrawal = Proposal::withdraw(r1.clone(), &vault.records, &r2, &vault.scope);
    assert!(Review::new(&vault.index, &vault.records, &r2, &withdrawal, &vault.scope).is_passed());
    // 给保留原处的笔记强推类别。
    vault
        .records
        .confirm(&vault.index, &note("U3"), Outcome::Keep);
    let overreach = review(&vault, &r2, sample_rules("rules-overreach.json"));
    assert_eq!(overreach.regressions[0].path, note("U3"));
    // 已有的同一个错误不算倒退，改为待判断可以接受，改成别的错误不行。
    vault
        .records
        .confirm(&vault.index, &note("T1"), target("计算机网络"));
    assert!(review(&vault, &r1, r1.clone()).is_passed());
    assert!(
        review(&vault, &r1, none.clone())
            .regressions
            .iter()
            .all(|item| item.path != note("T1"))
    );
    assert!(!review(&vault, &none, r1).is_passed());

    // 已确认的笔记读不到时，不能启用。
    fs::write(vault.path("收件箱/T2.md"), [0xff, 0xfe, 0x00]).unwrap();
    vault.scan();
    let review = review(&vault, &none, none.clone());
    assert_eq!(review.unverifiable, [note("T2")]);
    assert!(!review.is_passed());
}

#[test]
fn policies_keep_a_previous_version_and_notice_withdrawn_examples() {
    let mut vault = confirmed_vault();
    let (r1, r2) = (sample_rules("rules-r1.json"), sample_rules("rules-r2.json"));
    let data = tempfile::tempdir().unwrap();
    let store = Store::new(data.path(), &vault.workspace);
    let mut policy = store.policy().unwrap();
    assert!(policy.rules.previous().is_none());
    policy.enable_rules(r1.clone(), &vault.records);
    policy.enable_rules(r2.clone(), &vault.records);
    store.save_policy(&policy).unwrap();
    let mut policy = store.policy().unwrap();
    assert_eq!(policy.rules.current(), &r2);
    assert_eq!(policy.rules.revision(), 2);

    assert!(!policy.examples_withdrawn(&vault.records));
    vault.records.withdraw(&note("U1"));
    assert!(policy.examples_withdrawn(&vault.records));
    assert_eq!(policy.rules.current(), &r2);
    policy.acknowledge(&vault.records);
    assert!(!policy.examples_withdrawn(&vault.records));

    policy.enable_rules(r1.clone(), &vault.records);
    assert_eq!((policy.rules.current(), policy.rules.revision()), (&r1, 1));
    policy.enable_rules(RuleSet::default(), &vault.records);
    assert!(policy.rules.previous().is_none());
    policy.enable_rules(r2, &vault.records);
    assert_eq!(policy.rules.revision(), 3);
}

/// 完全授权的移动样本，另加若干文件。
fn move_vault(extra: &[(&str, &str)]) -> Vault {
    fn copy(from: &Path, to: &Path) {
        for entry in fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            let target = to.join(entry.file_name());
            if entry.path().is_dir() {
                fs::create_dir(&target).unwrap();
                copy(&entry.path(), &target);
            } else {
                fs::copy(entry.path(), target).unwrap();
            }
        }
    }
    let mut vault = Vault::new();
    fs::remove_dir_all(vault.path("收件箱")).unwrap();
    for name in ["算法", "计算机网络", "私人", "主页.md"] {
        let path = vault.path(name);
        if path.is_dir() {
            fs::remove_dir_all(path).unwrap();
        } else {
            let _ = fs::remove_file(path);
        }
    }
    let samples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/organize/move");
    copy(&samples, vault.workspace.root());
    for (name, text) in extra {
        let path = vault.path(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    vault.scan();
    for path in vault.index.notes.keys().cloned().collect::<Vec<_>>() {
        vault.records.confirm(&vault.index, &path, target("算法"));
    }
    vault
}

fn plan(vault: &Vault, permitted: impl Fn(&Path) -> bool) -> Plan {
    plan_without(vault, permitted, &[])
}

fn plan_without(vault: &Vault, permitted: impl Fn(&Path) -> bool, omitted: &[&str]) -> Plan {
    let survey = Survey::scan(&vault.workspace, permitted, &AtomicBool::new(false)).unwrap();
    Plan::new(
        &vault.workspace,
        &vault.index,
        &vault.records,
        &vault.scope,
        &survey,
        &omitted.iter().map(|name| note(name)).collect(),
        &Store::new(&vault.directory.path().join("data"), &vault.workspace)
            .ledger()
            .unwrap(),
    )
}

fn planned<'a>(plan: &'a Plan, name: &str) -> &'a plan::Item {
    plan.items
        .iter()
        .find(|item| item.from == note(name))
        .unwrap()
}

#[test]
fn plans_separate_safe_moves_from_broken_links() {
    let vault = move_vault(&[]);
    let plan = plan(&vault, |_| true);
    let safe = planned(&plan, "无引用");
    assert!(safe.is_movable());
    assert_eq!(safe.to, Path::new("算法").join("无引用.md"));
    let outgoing = &planned(&plan, "示意").problems;
    assert_eq!(outgoing.len(), 1);
    assert_eq!(outgoing[0].place.as_ref().unwrap().0, note("示意"));
    let incoming = &planned(&plan, "摘记").problems;
    let (document, range) = incoming[0].place.clone().unwrap();
    assert_eq!(document, Path::new("主页.md"));
    let source = fs::read_to_string(vault.path("主页.md")).unwrap();
    assert_eq!(&source[range], "[原文](收件箱/摘记.md)");
    assert!(vault.path("收件箱/无引用.md").exists());
    assert!(!vault.path("算法/无引用.md").exists());
}

#[test]
fn plans_stay_blocked_without_a_full_link_check() {
    let vault = move_vault(&[]);
    let scope = vault.scope.clone();
    let plan = plan(&vault, |path| scope.allows(path));
    assert_eq!(plan.unread, 2);
    assert!(plan.items.iter().all(|item| !item.is_movable()));
}

#[test]
fn wiki_links_collisions_and_html_are_checked_in_both_directions() {
    let vault = move_vault(&[
        ("收件箱/唯一.md", "[[二分查找]] [[#自己]]"),
        ("双链.md", "[[唯一]]"),
        ("收件箱/按路径.md", "正文"),
        ("路径.md", "[[收件箱/按路径]]"),
        ("收件箱/重名.md", "正文"),
        ("其他/重名.md", "正文"),
        ("其他/引用.md", "[[重名]]"),
        ("收件箱/旁.md", "[[重名]]"),
        ("算法/碰撞.md", "已有"),
        ("收件箱/碰撞.md", "正文"),
        ("收件箱/网页.md", "<img src=\"图.png\">"),
        ("收件箱/失效.md", "[无](没有.md)"),
    ]);
    let plan = plan(&vault, |_| true);
    let problems = |name: &str| {
        planned(&plan, name)
            .problems
            .iter()
            .map(|problem| problem.message.as_str())
            .collect::<Vec<_>>()
            .join("；")
    };
    assert_eq!(problems("唯一"), "");
    assert_eq!(problems("按路径"), "移动后“收件箱/按路径”会失效");
    // 两篇一起移动后仍在同一文件夹，引用不受影响；只移动一篇则会出现歧义。
    assert_eq!(problems("重名"), "");
    assert_eq!(problems("旁"), "");
    for name in ["重名", "旁"] {
        let alone = planned(&plan, name).again(&vault.workspace, &survey(&vault));
        assert_eq!(alone.problems.len(), 1);
        assert_eq!(alone.problems[0].message, "移动后“重名”会有多个同名文件");
    }
    assert_eq!(problems("碰撞"), "目标文件夹中已有同名文件");
    assert_eq!(problems("网页"), "无法判断 HTML 中的地址");
    assert_eq!(problems("失效"), "“没有.md”现在就无法打开");
}

/// 允许移动的样本，以及“无引用”的计划。
fn ready(extra: &[(&str, &str)]) -> (Vault, Store, plan::Item) {
    let vault = move_vault(extra);
    let store = Store::new(&vault.directory.path().join("data"), &vault.workspace);
    store.allow_moves(true).unwrap();
    let item = planned(&plan(&vault, |_| true), "无引用").clone();
    (vault, store, item)
}

fn survey(vault: &Vault) -> Survey {
    Survey::scan(&vault.workspace, |_| true, &AtomicBool::new(false)).unwrap()
}

fn move_note(vault: &Vault, store: &Store, item: &plan::Item) -> crate::Result<Completed> {
    store.move_note(&vault.workspace, item, None, &vault.records, &survey(vault))
}

fn register(vault: &mut Vault, store: &Store, completed: Completed) {
    vault.records.follow_move(&completed.record);
    store.save_records(&vault.records).unwrap();
    store.finish_move(completed).unwrap();
}

const FROM: &str = "收件箱/无引用.md";
const TO: &str = "算法/无引用.md";

#[test]
fn a_confirmed_note_moves_and_returns_unchanged() {
    let (mut vault, store, item) = ready(&[]);
    let content = fs::read(vault.path(FROM)).unwrap();
    let decision = vault.records.decisions[&note("无引用")].clone();
    let completed = move_note(&vault, &store, &item).unwrap();
    assert!(!vault.path(FROM).exists());
    assert_eq!(fs::read(vault.path(TO)).unwrap(), content);
    let record = completed.record.clone();
    assert!(
        record
            .broken_links(&vault.workspace, &survey(&vault))
            .is_empty()
    );
    register(&mut vault, &store, completed);
    assert!(!store.has_pending_move());
    assert!(!vault.records.decisions.contains_key(&note("无引用")));
    assert_eq!(store.ledger().unwrap().done, std::slice::from_ref(&record));

    let back = record.undo_item(&vault.workspace, &survey(&vault)).unwrap();
    assert!(back.is_movable(), "{:?}", back.problems);
    let completed = store
        .move_note(
            &vault.workspace,
            &back,
            Some(&record),
            &vault.records,
            &survey(&vault),
        )
        .unwrap();
    register(&mut vault, &store, completed);
    assert_eq!(fs::read(vault.path(FROM)).unwrap(), content);
    assert!(!vault.path(TO).exists());
    assert_eq!(vault.records.decisions[&note("无引用")], decision);
    assert!(store.ledger().unwrap().done.is_empty());
}

#[test]
fn nothing_moves_without_permission_or_with_unsafe_links() {
    let (vault, store, item) = ready(&[]);
    let plan = plan(&vault, |_| true);
    for name in ["示意", "摘记"] {
        assert!(move_note(&vault, &store, planned(&plan, name)).is_err());
        assert!(vault.path(&format!("收件箱/{name}.md")).exists());
    }
    store.allow_moves(false).unwrap();
    assert!(move_note(&vault, &store, &item).is_err());
    assert!(vault.path(FROM).exists());
    assert!(!store.has_pending_move());
}

#[test]
fn an_unwritable_record_prevents_the_move() {
    let (vault, store, item) = ready(&[]);
    // 暂存记录的临时文件与正式文件都无法建立。
    let locked = store.directory().to_owned();
    let moved = locked.with_extension("moved");
    let survey = survey(&vault);
    let ledger = fs::read(locked.join("moves.json")).unwrap();
    fs::rename(&locked, &moved).unwrap();
    fs::create_dir(&locked).unwrap();
    fs::write(locked.join("moves.json"), ledger).unwrap();
    let deny = |action: &str| {
        let mut command = std::process::Command::new("icacls");
        command.arg(&locked).args([action, "*S-1-1-0:(WD,AD)"]);
        if action == "/remove:d" {
            command = std::process::Command::new("icacls");
            command.arg(&locked).args([action, "*S-1-1-0"]);
        }
        assert!(command.output().unwrap().status.success());
    };
    deny("/deny");
    let result = store.move_note(&vault.workspace, &item, None, &vault.records, &survey);
    deny("/remove:d");
    assert!(
        matches!(result, Err(crate::Error::Write { .. })),
        "{result:?}"
    );
    assert!(vault.path(FROM).exists());
    assert!(!vault.path(TO).exists());
}

#[test]
fn anything_changed_after_confirmation_stops_the_move() {
    // 目标被抢占。
    let (vault, store, item) = ready(&[]);
    fs::write(vault.path(TO), "竞争者").unwrap();
    assert!(move_note(&vault, &store, &item).is_err());
    assert_eq!(fs::read_to_string(vault.path(TO)).unwrap(), "竞争者");
    assert!(vault.path(FROM).exists());

    // 内容相同，但换成了另一个文件。
    let (vault, store, item) = ready(&[]);
    let content = fs::read(vault.path(FROM)).unwrap();
    fs::rename(vault.path(FROM), vault.path("原件.txt")).unwrap();
    fs::write(vault.path(FROM), &content).unwrap();
    assert!(move_note(&vault, &store, &item).is_err());
    assert!(!vault.path(TO).exists());

    // 内容改变。
    let (vault, store, item) = ready(&[]);
    fs::write(vault.path(FROM), "改动").unwrap();
    assert!(move_note(&vault, &store, &item).is_err());
    assert!(!vault.path(TO).exists());

    // 新增了指向它的引用。
    let (vault, store, item) = ready(&[]);
    fs::write(vault.path("新.md"), "[原文](收件箱/无引用.md)").unwrap();
    assert!(move_note(&vault, &store, &item).is_err());
    assert!(!vault.path(TO).exists());

    // 正被另一个程序写入。
    let (vault, store, item) = ready(&[]);
    let survey = survey(&vault);
    let writer = fs::OpenOptions::new()
        .write(true)
        .open(vault.path(FROM))
        .unwrap();
    let moved = store.move_note(&vault.workspace, &item, None, &vault.records, &survey);
    assert!(moved.is_err());
    drop(writer);
    assert!(vault.path(FROM).exists());
    assert!(!store.has_pending_move());
}

/// 检查之后、系统调用之前才出现的目标，由系统调用拒绝。
#[cfg(windows)]
#[test]
fn the_operating_system_refuses_to_replace_a_late_competitor() {
    let (vault, _, item) = ready(&[]);
    let opened = moves::open_for_test(&vault.workspace, &item.from, &item.to).unwrap();
    // 名称只有大小写不同也算占用。
    fs::write(vault.path("算法/无引用.MD"), "竞争者").unwrap();
    // 句柄存在期间，文件夹不能被换掉，原文件不能被修改。
    assert!(fs::rename(vault.path("算法"), vault.path("别处")).is_err());
    assert!(fs::write(vault.path(FROM), "改动").is_err());
    let error = opened.rename().unwrap_err().to_string();
    assert_eq!(error, "目标已存在，原文件未移动");
    assert_eq!(fs::read_to_string(vault.path(TO)).unwrap(), "竞争者");
    assert!(vault.path(FROM).exists());
}

#[cfg(windows)]
#[test]
fn moves_never_pass_through_a_junction() {
    let (vault, store, item) = ready(&[]);
    let outside = vault.directory.path().join("外部");
    fs::create_dir(&outside).unwrap();
    fs::rename(vault.path("算法"), vault.directory.path().join("原算法")).unwrap();
    let made = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(vault.path("算法"))
        .arg(&outside)
        .output()
        .unwrap();
    assert!(made.status.success());
    assert!(move_note(&vault, &store, &item).is_err());
    assert!(moves::open_for_test(&vault.workspace, &item.from, &item.to).is_err());
    assert!(vault.path(FROM).exists());
    assert_eq!(fs::read_dir(outside).unwrap().count(), 0);
}

#[test]
fn interrupted_moves_are_settled_once_from_what_is_on_disk() {
    // 改名后中断：补登记，不再次移动。
    let (mut vault, store, item) = ready(&[]);
    drop(move_note(&vault, &store, &item).unwrap());
    assert!(store.clear().is_err());
    assert!(move_note(&vault, &store, &item).is_err());
    let Recovery::Moved(completed) = store.recover_move(&vault.workspace).unwrap() else {
        panic!();
    };
    // 登记后、清除前再次中断：重复登记没有影响。
    vault.records.follow_move(&completed.record);
    let records = vault.records.clone();
    drop(completed);
    let Recovery::Moved(completed) = store.recover_move(&vault.workspace).unwrap() else {
        panic!();
    };
    register(&mut vault, &store, *completed);
    assert_eq!(vault.records, records);
    assert_eq!(store.ledger().unwrap().done.len(), 1);
    assert!(matches!(
        store.recover_move(&vault.workspace).unwrap(),
        Recovery::Nothing
    ));

    // 写下记录后、改名前中断：视为没有执行。
    let (vault, store, item) = ready(&[]);
    drop(move_note(&vault, &store, &item).unwrap());
    fs::rename(vault.path(TO), vault.path(FROM)).unwrap();
    assert!(matches!(
        store.recover_move(&vault.workspace).unwrap(),
        Recovery::NotMoved
    ));
    assert!(vault.path(FROM).exists());
    assert!(!store.has_pending_move());
}

#[test]
fn unclear_interruptions_are_left_for_the_user() {
    let held = |store: &Store, vault: &Vault| {
        let recovery = store.recover_move(&vault.workspace).unwrap();
        assert!(matches!(recovery, Recovery::Hold { .. }), "{recovery:?}");
        assert!(store.has_pending_move());
    };
    let interrupted = || {
        let (vault, store, item) = ready(&[]);
        drop(move_note(&vault, &store, &item).unwrap());
        (vault, store, item)
    };
    let (vault, store, item) = interrupted();
    // 没有允许时不核对。
    store.allow_moves(false).unwrap();
    held(&store, &vault);
    store.allow_moves(true).unwrap();
    // 两边都有。
    fs::write(vault.path(FROM), "另一篇").unwrap();
    held(&store, &vault);
    assert!(move_note(&vault, &store, &item).is_err());
    assert_eq!(fs::read_to_string(vault.path(FROM)).unwrap(), "另一篇");
    // 两边都空。
    fs::remove_file(vault.path(FROM)).unwrap();
    fs::remove_file(vault.path(TO)).unwrap();
    held(&store, &vault);
    // 内容改变。
    let (vault, store, _) = interrupted();
    fs::write(vault.path(TO), "改动").unwrap();
    held(&store, &vault);
    assert_eq!(fs::read_to_string(vault.path(TO)).unwrap(), "改动");
    // 记录损坏，或指向工作区以外。
    let path = store.directory().join("pending_move.json");
    let source = fs::read_to_string(&path).unwrap();
    fs::write(&path, source.replace("算法", "..")).unwrap();
    held(&store, &vault);
    fs::write(&path, "{").unwrap();
    held(&store, &vault);
    store.forget_pending_move().unwrap();
    assert!(!store.has_pending_move());
    assert!(vault.path(TO).exists());
}

#[test]
fn undo_stays_put_when_the_place_or_the_note_changed() {
    let (mut vault, store, item) = ready(&[]);
    let completed = move_note(&vault, &store, &item).unwrap();
    let record = completed.record.clone();
    register(&mut vault, &store, completed);
    let problems = |vault: &Vault| {
        let item = record.undo_item(&vault.workspace, &survey(vault)).unwrap();
        assert!(!item.is_movable());
        let moved = store.move_note(
            &vault.workspace,
            &item,
            Some(&record),
            &vault.records,
            &survey(vault),
        );
        assert!(moved.is_err());
        assert!(vault.path(TO).exists());
        item.problems
            .into_iter()
            .map(|problem| problem.message)
            .collect::<Vec<_>>()
    };
    fs::write(vault.path(FROM), "占用").unwrap();
    assert_eq!(problems(&vault), ["目标文件夹中已有同名文件"]);
    assert_eq!(fs::read_to_string(vault.path(FROM)).unwrap(), "占用");
    fs::remove_file(vault.path(FROM)).unwrap();
    fs::write(vault.path("新.md"), "[原文](算法/无引用.md)").unwrap();
    assert_eq!(problems(&vault), ["移动后“算法/无引用.md”会失效"]);
    fs::remove_file(vault.path("新.md")).unwrap();
    fs::write(vault.path(TO), "改动").unwrap();
    assert_eq!(problems(&vault), ["移动之后已被编辑"]);
}

#[test]
fn only_one_window_moves_at_a_time() {
    let (vault, store, item) = ready(&[]);
    let completed = move_note(&vault, &store, &item).unwrap();
    let other = Store::new(&vault.directory.path().join("data"), &vault.workspace);
    assert!(other.recover_move(&vault.workspace).is_err());
    assert!(other.allow_moves(false).is_err());
    drop(completed);
    assert!(other.recover_move(&vault.workspace).is_ok());
}

const LINKED: &[(&str, &str)] = &[
    ("收件箱/甲.md", "[乙](乙.md)"),
    ("收件箱/乙.md", "[甲](甲.md) [丙](丙.md)"),
    ("收件箱/丙.md", "正文"),
];

/// 归入将要新建的“算法/新/深”，已允许移动。
fn batch_vault(extra: &[(&str, &str)]) -> (Vault, Store) {
    let mut vault = move_vault(extra);
    let store = Store::new(&vault.directory.path().join("data"), &vault.workspace);
    store.allow_moves(true).unwrap();
    // 固定样本中有两篇不能移动，这里只看独立的几篇。
    for name in ["示意", "摘记"] {
        vault.records.withdraw(&note(name));
    }
    let workspace = vault.workspace.clone();
    vault
        .scope
        .add_new_target(&workspace, "算法/新/深")
        .unwrap();
    let id = vault.scope.targets.last().unwrap().id.clone();
    for path in vault.records.decisions.keys().cloned().collect::<Vec<_>>() {
        vault
            .records
            .confirm(&vault.index, &path, Outcome::Target(id.clone()));
    }
    (vault, store)
}

fn movable(plan: &Plan) -> Vec<String> {
    plan.movable()
        .map(|item| {
            item.from
                .file_stem()
                .unwrap()
                .to_string_lossy()
                .into_owned()
        })
        .collect()
}

fn run_batch(
    vault: &Vault,
    store: &Store,
    plan: &Plan,
    undoes: Option<&BatchRecord>,
    progress: impl FnMut(usize),
) -> crate::Result<Settled> {
    store.move_batch(
        &vault.workspace,
        plan,
        undoes,
        &vault.records,
        &survey(vault),
        &AtomicBool::new(false),
        progress,
    )
}

fn settle(vault: &mut Vault, store: &Store, settled: Settled) -> BatchRecord {
    let record = settled.record.clone();
    for moved in &record.moves {
        vault.records.follow_move(moved);
    }
    store.save_records(&vault.records).unwrap();
    store.finish_batch(settled).unwrap();
    assert!(!store.has_pending_move());
    record
}

/// 全部文件的相对路径与内容。
fn contents(vault: &Vault) -> BTreeMap<PathBuf, Vec<u8>> {
    fn visit(root: &Path, directory: &Path, found: &mut BTreeMap<PathBuf, Vec<u8>>) {
        for entry in fs::read_dir(directory).unwrap() {
            let path = entry.unwrap().path();
            let name = path.strip_prefix(root).unwrap().to_owned();
            if path.is_dir() {
                found.insert(name, Vec::new());
                visit(root, &path, found);
            } else {
                found.insert(name, fs::read(&path).unwrap());
            }
        }
    }
    let mut found = BTreeMap::new();
    visit(vault.workspace.root(), vault.workspace.root(), &mut found);
    found
}

/// 在完成 `count` 篇后让移动崩溃。
fn crash_after(
    vault: &Vault,
    store: &Store,
    plan: &Plan,
    undoes: Option<&BatchRecord>,
    count: usize,
) {
    let crashed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        run_batch(vault, store, plan, undoes, |done| {
            assert_ne!(done, count, "模拟中断");
        })
    }));
    assert!(crashed.is_err());
}

fn recovered(store: &Store, vault: &Vault) -> Settled {
    match store.recover_batch(&vault.workspace, false).unwrap() {
        BatchRecovery::Settled(settled) => *settled,
        other => panic!("{other:?}"),
    }
}

#[test]
fn linked_notes_move_and_return_as_one_batch() {
    let (mut vault, store) = batch_vault(LINKED);
    let before = contents(&vault);
    let decisions = vault.records.decisions.clone();
    let plan = plan(&vault, |_| true);
    assert_eq!(movable(&plan), ["丙", "乙", "无引用", "甲"]);
    assert_eq!(
        plan.folders,
        [
            Path::new("算法").join("新"),
            Path::new("算法").join("新").join("深")
        ]
    );
    assert_eq!(contents(&vault), before);

    let mut seen = Vec::new();
    let settled = run_batch(&vault, &store, &plan, None, |done| seen.push(done)).unwrap();
    assert_eq!(settled.stopped, None);
    assert_eq!(seen, [1, 2, 3, 4]);
    assert_eq!(
        (settled.stopped.as_ref(), settled.remaining.len()),
        (None, 0)
    );
    let batch = settle(&mut vault, &store, settled);
    assert!(vault.path("算法/新/深/甲.md").exists());
    assert!(vault.records.decisions.is_empty());
    assert!(
        batch
            .broken_links(&vault.workspace, &survey(&vault))
            .is_empty()
    );
    assert_eq!(
        store.ledger().unwrap().batches,
        std::slice::from_ref(&batch)
    );

    let undo = batch.undo_plan(&vault.workspace, &survey(&vault));
    assert_eq!(movable(&undo), ["甲", "无引用", "乙", "丙"]);
    let settled = run_batch(&vault, &store, &undo, Some(&batch), |_| {}).unwrap();
    assert_eq!(settled.removed.len(), 2);
    settle(&mut vault, &store, settled);
    assert_eq!(contents(&vault), before);
    assert_eq!(vault.records.decisions, decisions);
    assert!(store.ledger().unwrap().batches.is_empty());
}

#[test]
fn removing_one_note_rechecks_the_rest() {
    let (vault, store) = batch_vault(LINKED);
    // 甲指向乙，乙指向丙：去掉丙，乙和甲都不能移动。
    let plan = plan_without(&vault, |_| true, &["丙"]);
    assert_eq!(movable(&plan), ["无引用"]);
    // 确认后新增引用，整份计划失效。
    fs::write(vault.path("新.md"), "[原文](收件箱/无引用.md)").unwrap();
    let before = contents(&vault);
    assert!(run_batch(&vault, &store, &plan, None, |_| {}).is_err());
    assert_eq!(contents(&vault), before);
    assert!(!store.has_pending_move());
}

#[test]
fn notes_with_the_same_name_cannot_share_a_target() {
    let mut vault = move_vault(&[("收件箱/子/无引用.md", "另一篇")]);
    vault.scope.set_source(Path::new("收件箱"), true);
    vault.scan();
    let nested = Path::new("收件箱").join("子").join("无引用.md");
    vault.records.confirm(&vault.index, &nested, target("算法"));
    let plan = plan(&vault, |_| true);
    let same: Vec<_> = plan
        .items
        .iter()
        .filter(|item| item.from.ends_with("无引用.md"))
        .collect();
    assert_eq!(same.len(), 2);
    assert!(same.iter().all(|item| !item.is_movable()));
}

#[test]
fn new_folders_need_a_safe_unused_name() {
    let mut vault = move_vault(&[("Notes/a.md", "正文"), ("文件.txt", "")]);
    let workspace = vault.workspace.clone();
    for name in [
        "",
        "..",
        "../外",
        "C:/外",
        "/外",
        "算法",
        "notes/新",
        "CON",
        "算法/NUL.txt",
        "新.",
        "新*",
        ".隐藏",
        "文件.txt/新",
    ] {
        assert!(
            vault.scope.add_new_target(&workspace, name).is_err(),
            "{name}"
        );
    }
    vault.scope.add_new_target(&workspace, "Notes/New").unwrap();
    assert!(vault.scope.add_new_target(&workspace, "Notes/NEW").is_err());
    assert!(vault.scope.targets.last().unwrap().new);
    assert!(!vault.path("Notes/New").exists());
}

#[test]
fn a_failure_stops_the_batch_and_reports_what_moved() {
    let (mut vault, store) = batch_vault(LINKED);
    let before = contents(&vault);
    let plan = plan(&vault, |_| true);
    let late = vault.path("算法/新/深/无引用.md");
    let settled = run_batch(&vault, &store, &plan, None, |done| {
        if done == 2 {
            fs::write(&late, "竞争者").unwrap();
        }
    })
    .unwrap();
    assert!(settled.stopped.as_ref().unwrap().contains("目标已存在"));
    assert_eq!(settled.record.moves.len(), 2);
    assert_eq!(settled.remaining.len(), 2);
    let batch = settle(&mut vault, &store, settled);
    assert_eq!(fs::read_to_string(&late).unwrap(), "竞争者");
    assert!(vault.path("收件箱/无引用.md").exists());

    // 新文件夹中有别人的文件：笔记移回，文件夹保留。
    let undo = batch.undo_plan(&vault.workspace, &survey(&vault));
    let settled = run_batch(&vault, &store, &undo, Some(&batch), |_| {}).unwrap();
    assert!(settled.removed.is_empty());
    settle(&mut vault, &store, settled);
    assert_eq!(fs::read_to_string(&late).unwrap(), "竞争者");
    fs::remove_dir_all(vault.path("算法/新")).unwrap();
    assert_eq!(contents(&vault), before);
}

#[test]
fn stopping_leaves_the_rest_in_place() {
    let (mut vault, store) = batch_vault(LINKED);
    let plan = plan(&vault, |_| true);
    let cancelled = AtomicBool::new(false);
    let settled = store
        .move_batch(
            &vault.workspace,
            &plan,
            None,
            &vault.records,
            &survey(&vault),
            &cancelled,
            |_| cancelled.store(true, std::sync::atomic::Ordering::Relaxed),
        )
        .unwrap();
    assert_eq!(
        (settled.record.moves.len(), settled.remaining.len()),
        (1, 3)
    );
    settle(&mut vault, &store, settled);
    assert_eq!(vault.records.decisions.len(), 3);
}

#[test]
fn interrupted_batches_are_settled_from_the_journal() {
    // 移动到一半：已完成的登记，其余留在原处，不继续执行。
    let (mut vault, store) = batch_vault(LINKED);
    let before = contents(&vault);
    let plan_all = plan(&vault, |_| true);
    crash_after(&vault, &store, &plan_all, None, 2);
    assert!(store.clear().is_err());
    assert!(run_batch(&vault, &store, &plan_all, None, |_| {}).is_err());
    let middle = contents(&vault);
    let settled = recovered(&store, &vault);
    assert_eq!(
        (settled.record.moves.len(), settled.remaining.len()),
        (2, 2)
    );
    // 登记之后、清除之前再次中断，结果相同。
    let records = settled.record.clone();
    drop(settled);
    let settled = recovered(&store, &vault);
    assert_eq!(settled.record, records);
    let batch = settle(&mut vault, &store, settled);
    assert_eq!(contents(&vault), middle);
    // 甲的链接暂时失效，如实报告；其余的仍可以继续移动。
    assert!(
        !batch
            .broken_links(&vault.workspace, &survey(&vault))
            .is_empty()
    );
    assert_eq!(movable(&plan(&vault, |_| true)), ["无引用", "甲"]);

    // 继续移动其余的：没有失效的链接，两次移动作为一批撤销。
    let rest = plan(&vault, |_| true);
    let settled = run_batch(&vault, &store, &rest, None, |_| {}).unwrap();
    settle(&mut vault, &store, settled);
    let batches = store.ledger().unwrap().batches;
    assert_eq!(batches.len(), 1);
    let batch = batches[0].clone();
    assert_eq!(batch.moves.len(), 4);
    assert!(
        batch
            .broken_links(&vault.workspace, &survey(&vault))
            .is_empty()
    );
    assert_eq!(
        movable(&batch.undo_plan(&vault.workspace, &survey(&vault))).len(),
        4
    );

    // 撤销到一半中断：剩下的仍可以撤销，文件夹在最后删除。
    let undo = batch.undo_plan(&vault.workspace, &survey(&vault));
    crash_after(&vault, &store, &undo, Some(&batch), 1);
    let settled = recovered(&store, &vault);
    settle(&mut vault, &store, settled);
    let rest = store.ledger().unwrap().batches[0].clone();
    assert_eq!((rest.moves.len(), rest.folders.len()), (3, 2));
    let undo = rest.undo_plan(&vault.workspace, &survey(&vault));
    let settled = run_batch(&vault, &store, &undo, Some(&rest), |_| {}).unwrap();
    settle(&mut vault, &store, settled);
    assert_eq!(contents(&vault), before);
}

#[test]
fn unlogged_steps_are_judged_by_what_is_on_disk() {
    // 改名后没有写下结果。清单依次为：开始、两个文件夹、即将移动、已移动。
    let (vault, store) = batch_vault(LINKED);
    let plan_all = plan(&vault, |_| true);
    crash_after(&vault, &store, &plan_all, None, 1);
    store.cut_journal(4);
    assert_eq!(recovered(&store, &vault).record.moves.len(), 1);
    // 不能判断时保留现场，由用户决定。
    let moved = vault.path("算法/新/深/丙.md");
    fs::write(&moved, "改动").unwrap();
    assert!(matches!(
        store.recover_batch(&vault.workspace, false).unwrap(),
        BatchRecovery::Hold { paths: Some(_), .. }
    ));
    let BatchRecovery::Settled(settled) = store.recover_batch(&vault.workspace, true).unwrap()
    else {
        panic!();
    };
    assert_eq!(
        (settled.record.moves.len(), settled.remaining.len()),
        (0, 4)
    );
    assert_eq!(fs::read_to_string(&moved).unwrap(), "改动");
    drop(settled);
    store.allow_moves(false).unwrap();
    assert!(matches!(
        store.recover_batch(&vault.workspace, false).unwrap(),
        BatchRecovery::Hold { .. }
    ));

    // 新建文件夹后没有写下：不能证明是自己建的，因此不会删除。
    let (mut vault, store) = batch_vault(&[]);
    let plan_all = plan(&vault, |_| true);
    crash_after(&vault, &store, &plan_all, None, 1);
    store.cut_journal(2);
    fs::rename(vault.path("算法/新/深/无引用.md"), vault.path(FROM)).unwrap();
    let settled = recovered(&store, &vault);
    assert_eq!(settled.record.folders.len(), 1);
    let batch = settle(&mut vault, &store, settled);
    let undo = batch.undo_plan(&vault.workspace, &survey(&vault));
    let settled = run_batch(&vault, &store, &undo, Some(&batch), |_| {}).unwrap();
    settle(&mut vault, &store, settled);
    assert!(vault.path("算法/新/深").exists());
}

#[test]
fn undoing_a_batch_leaves_changed_notes_and_lists_why() {
    let (mut vault, store) = batch_vault(LINKED);
    let plan_all = plan(&vault, |_| true);
    let settled = run_batch(&vault, &store, &plan_all, None, |_| {}).unwrap();
    let batch = settle(&mut vault, &store, settled);
    // 丙被编辑，因此引用它的乙、引用乙的甲也留下；其余照常撤销。
    fs::write(vault.path("算法/新/深/丙.md"), "改动").unwrap();
    let undo = batch.undo_plan(&vault.workspace, &survey(&vault));
    assert_eq!(movable(&undo), ["无引用"]);
    assert!(
        undo.items
            .iter()
            .filter(|item| !item.is_movable())
            .all(|item| !item.problems.is_empty())
    );
    let settled = run_batch(&vault, &store, &undo, Some(&batch), |_| {}).unwrap();
    assert!(settled.removed.is_empty());
    settle(&mut vault, &store, settled);
    assert_eq!(store.ledger().unwrap().batches[0].moves.len(), 3);
    assert_eq!(
        fs::read_to_string(vault.path("算法/新/深/丙.md")).unwrap(),
        "改动"
    );
}

/// 用 `--release -- --ignored --nocapture` 运行。
#[test]
#[ignore = "五百篇整批移动的耗时测量"]
fn five_hundred_notes_in_one_batch() {
    let (mut vault, store) = batch_vault(&[]);
    for number in 0..500 {
        let text = format!(
            "# 第 {number} 篇\n\n[下一篇](第{}.md)\n",
            (number + 1) % 500
        );
        fs::write(vault.path(&format!("收件箱/第{number}.md")), text).unwrap();
    }
    vault.scan();
    let id = vault.scope.targets.last().unwrap().id.clone();
    for path in vault.index.notes.keys().cloned().collect::<Vec<_>>() {
        if path.to_string_lossy().contains('第') {
            vault
                .records
                .confirm(&vault.index, &path, Outcome::Target(id.clone()));
        }
    }
    let start = std::time::Instant::now();
    let plan = plan(&vault, |_| true);
    println!("预览 {} 篇: {:?}", movable(&plan).len(), start.elapsed());
    let start = std::time::Instant::now();
    let settled = run_batch(&vault, &store, &plan, None, |_| {}).unwrap();
    println!("移动: {:?}", start.elapsed());
    assert_eq!(settled.record.moves.len(), 501);
    let start = std::time::Instant::now();
    let batch = settle(&mut vault, &store, settled);
    println!("登记: {:?}", start.elapsed());
    let start = std::time::Instant::now();
    let undo = batch.undo_plan(&vault.workspace, &survey(&vault));
    println!("撤销预览: {:?}", start.elapsed());
    let start = std::time::Instant::now();
    let settled = run_batch(&vault, &store, &undo, Some(&batch), |_| {}).unwrap();
    println!("撤销: {:?}", start.elapsed());
    assert_eq!(
        (settled.record.moves.len(), settled.removed.len()),
        (501, 2)
    );
}

/// 系统把目标路径当作以零结尾的字符串；长度恰好填满缓冲区时也必须正确。
#[cfg(windows)]
#[test]
fn file_names_of_every_length_move() {
    let vault = move_vault(&[]);
    for length in 1..=40 {
        let name = format!("{}.md", "长".repeat(length));
        let (from, to) = (
            Path::new("收件箱").join(&name),
            Path::new("算法").join(&name),
        );
        fs::write(vault.workspace.root().join(&from), "正文").unwrap();
        let opened = moves::open_for_test(&vault.workspace, &from, &to).unwrap();
        opened.rename().unwrap();
        assert!(vault.workspace.root().join(&to).exists(), "{length}");
    }
}

/// 用 `--release -- --ignored --nocapture` 运行，结果记录在 `docs/performance.md`。
#[test]
#[ignore = "一万篇笔记的耗时测量"]
fn ten_thousand_notes() {
    let mut vault = Vault::new();
    for number in 0..10_000 {
        let text = format!("# 第 {number} 篇 接收窗口\n\n[[第 {}]] #网络\n", number + 1);
        fs::write(vault.path(&format!("收件箱/第 {number}.md")), text).unwrap();
    }
    let time = |name: &str, run: &mut dyn FnMut()| {
        let start = std::time::Instant::now();
        run();
        println!("{name}: {:?}", start.elapsed());
    };
    time("首次扫描", &mut || vault.scan());
    assert!(vault.index.notes.len() > 10_000);
    let rules = sample_rules("rules-r2.json");
    let mut judgments = Judgments::default();
    time("首次判断", &mut || {
        judgments.refresh(&vault.index, &rules, &vault.scope);
    });
    fs::write(vault.path("收件箱/第 1.md"), "# 已修改\n").unwrap();
    time("改一篇后扫描", &mut || vault.scan());
    let mut judged = 0;
    time("改一篇后判断", &mut || {
        judged = judgments.refresh(&vault.index, &rules, &vault.scope);
    });
    assert_eq!(judged, 1);
    let cancelled = AtomicBool::new(false);
    let mut seen = 0;
    time("扫描中取消", &mut || {
        let index = Index::scan(
            &vault.workspace,
            &vault.scope,
            &Index::default(),
            &cancelled,
            |progress| {
                seen = progress.scanned;
                if seen >= 100 {
                    cancelled.store(true, std::sync::atomic::Ordering::Relaxed);
                }
            },
        );
        assert!(index.is_none());
    });
    assert!(seen < 10_000);
    for number in 0..100 {
        let path = note(&format!("第 {number}"));
        vault.records.confirm(&vault.index, &path, target("算法"));
    }
    time("一百篇的整理计划", &mut || {
        assert_eq!(plan(&vault, |_| true).items.len(), 100);
    });
    time("选题", &mut || {
        assert!(
            Round::default()
                .next(&vault.index, &vault.records, &judgments, &[])
                .is_some()
        );
    });
    let mut index = vault.index.clone();
    fs::write(vault.path("收件箱/第 2.md"), "# 已修改\n").unwrap();
    time("只更新改动的一篇", &mut || {
        assert!(apply(&mut index, &vault, &note("第 2")));
        judgments.update(&index, &vault.scope, &note("第 2"));
    });
    for number in 0..1000 {
        fs::remove_file(vault.path(&format!("收件箱/第 {number}.md"))).unwrap();
    }
    for number in 0..1000 {
        let path = note(&format!("第 {number}"));
        vault.records.confirm(&vault.index, &path, target("算法"));
    }
    vault.scan();
    time("一千条来源失效时查找重命名", &mut || {
        vault.records.suspected_renames(&vault.index);
    });
}

/// 按监听器的方式更新索引：`entries` 是新建、删除或重命名的路径，另外还会报告其所在文件夹。
/// 结果必须与全量扫描相同。返回是否只靠增量完成。
fn follow(vault: &mut Vault, entries: &[&str], modified: &[&str]) -> bool {
    let native = |path: &&str| Path::new(path).components().collect::<PathBuf>();
    let entries: Vec<_> = entries.iter().map(native).collect();
    let modified: Vec<_> = modified.iter().map(native).collect();
    let mut touched = BTreeMap::new();
    for path in entries.iter().chain(&modified) {
        touched.insert(path.parent().unwrap(), false);
    }
    touched.extend(modified.iter().map(|path| (path.as_path(), false)));
    touched.extend(entries.iter().map(|path| (path.as_path(), true)));
    let mut index = vault.index.clone();
    let mut incremental = true;
    for (path, entry) in touched {
        match index
            .touch(path, entry)
            .read(&vault.workspace, &vault.scope)
        {
            Some(found) => {
                index.apply(path, found);
            }
            None => incremental = false,
        }
    }
    vault.scan();
    if incremental {
        assert_eq!(index, vault.index, "{entries:?} {modified:?}");
    }
    incremental
}

#[test]
fn incremental_updates_match_a_full_scan() {
    let mut vault = Vault::new();
    vault.scope.set_source(Path::new("收件箱"), true);
    vault.scope.set_excluded(Path::new("收件箱/草稿"), true);
    fs::create_dir(vault.path("收件箱/子")).unwrap();
    fs::write(vault.path("收件箱/子/a.md"), "# a").unwrap();
    vault.scan();
    let write = |vault: &Vault, name: &str, text: &str| fs::write(vault.path(name), text).unwrap();
    let rename = |vault: &Vault, from: &str, to: &str| {
        fs::rename(vault.path(from), vault.path(to)).unwrap();
    };

    write(&vault, "收件箱/T1.md", "# 新标题 #标签");
    assert!(follow(&mut vault, &[], &["收件箱/T1.md"]));
    assert_eq!(
        vault.index.notes[&note("T1")].headings[0].text,
        "新标题 #标签"
    );
    write(&vault, "收件箱/子/b.md", "# b");
    assert!(follow(&mut vault, &["收件箱/子/b.md"], &[]));
    // 仅改大小写时只留下新名称。
    rename(&vault, "收件箱/子/b.md", "收件箱/子/B.md");
    assert!(follow(
        &mut vault,
        &["收件箱/子/b.md", "收件箱/子/B.md"],
        &[]
    ));
    assert_eq!(vault.index.notes.len(), 8);
    // 离开范围：隐藏名称、其他类型、目标文件夹、排除的文件夹、无法读取的内容。
    rename(&vault, "收件箱/子/B.md", "收件箱/子/.B.md");
    assert!(follow(
        &mut vault,
        &["收件箱/子/B.md", "收件箱/子/.B.md"],
        &[]
    ));
    rename(&vault, "收件箱/T1.md", "收件箱/T1.txt");
    assert!(follow(&mut vault, &["收件箱/T1.md", "收件箱/T1.txt"], &[]));
    rename(&vault, "收件箱/T2.md", "算法/T2.md");
    assert!(follow(&mut vault, &["收件箱/T2.md", "算法/T2.md"], &[]));
    fs::write(vault.path("收件箱/U1.md"), b"\xff\xfe").unwrap();
    assert!(follow(&mut vault, &[], &["收件箱/U1.md"]));
    assert_eq!(vault.index.skipped.len(), 1);
    write(&vault, "收件箱/U1.md", "# 恢复");
    assert!(follow(&mut vault, &[], &["收件箱/U1.md"]));
    assert_eq!(vault.index.skipped, []);
    fs::remove_file(vault.path("收件箱/U2.md")).unwrap();
    assert!(follow(&mut vault, &["收件箱/U2.md"], &[]));

    // 文件夹的变化需要重新枚举。
    rename(&vault, "收件箱/子", "收件箱/新子");
    assert!(!follow(&mut vault, &["收件箱/子", "收件箱/新子"], &[]));
    fs::remove_dir_all(vault.path("收件箱/新子")).unwrap();
    assert!(!follow(&mut vault, &["收件箱/新子"], &[]));
    // 目标与排除的文件夹不影响索引。
    fs::create_dir(vault.path("收件箱/草稿")).unwrap();
    assert!(follow(&mut vault, &["收件箱/草稿"], &[]));
    rename(&vault, "收件箱", "别处");
    assert!(!follow(&mut vault, &["收件箱", "别处"], &[]));
    assert_eq!(vault.index.skipped.len(), 1);
    rename(&vault, "别处", "收件箱");
    assert!(!follow(&mut vault, &["收件箱", "别处"], &[]));
    assert_eq!(vault.index.skipped, []);
}

/// 大小与修改时间都相同的另一个文件：身份必须更新，否则随后的重命名无法核验。
#[test]
fn an_incremental_update_notices_a_replaced_file() {
    let mut vault = Vault::new();
    let path = vault.path("收件箱/T1.md");
    let modified = fs::metadata(&path).unwrap().modified().unwrap();
    let other = vault.path("另一份");
    fs::copy(&path, &other).unwrap();
    fs::File::options()
        .write(true)
        .open(&other)
        .unwrap()
        .set_modified(modified)
        .unwrap();
    let before = vault.index.notes[&note("T1")].clone();
    fs::rename(&other, &path).unwrap();
    assert!(follow(&mut vault, &["收件箱/T1.md"], &[]));
    let after = &vault.index.notes[&note("T1")];
    assert_eq!(after.revision, before.revision);
    assert_ne!(after.identity, before.identity);
}

#[cfg(windows)]
#[test]
fn incremental_updates_do_not_follow_junctions() {
    let mut vault = Vault::new();
    vault.scope.set_source(Path::new("收件箱"), true);
    let link = |from: &str, to: PathBuf| {
        let to: PathBuf = to.components().collect();
        let made = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .args([to, vault.workspace.root().join(from)])
            .output()
            .unwrap();
        assert!(made.status.success());
    };
    link("私人", vault.path("收件箱/联接"));
    assert!(follow(&mut vault, &["收件箱/联接"], &[]));
    assert_eq!(vault.index.skipped.len(), 1);
    let inside = fs::read_dir(vault.path("私人")).unwrap().next().unwrap();
    let inside = format!("收件箱/联接/{}", inside.unwrap().file_name().display());
    assert!(follow(&mut vault, &["收件箱/联接"], &[&inside]));
    assert_eq!(vault.index.skipped.len(), 1);
    fs::remove_dir(vault.path("收件箱/联接")).unwrap();
    assert!(follow(&mut vault, &["收件箱/联接"], &[]));
    assert_eq!(vault.index.skipped, []);
}

#[test]
fn inbox_preview_is_read_only_scoped_and_requires_unambiguous_evidence() {
    let mut vault = Vault::new();
    let folder = vault.path("收件箱");
    let file = folder.join("T1.md");
    let rule = |n: usize| Rule {
        id: format!("r{n}"),
        field: Field::Heading,
        all: vec!["子串".into()],
        exclude: vec![],
        target: vault.scope.targets[n].id.clone(),
    };
    let mut policy = Policy::default();
    let suggest = |scope: &Scope, policy: &Policy, file: &Path| {
        InboxRules::new(scope, policy).suggest(&vault.workspace, &folder, file)
    };
    let before = vault.snapshot();
    assert!(suggest(&vault.scope, &policy, &file).is_none());
    policy.rules.enable([rule(0)].into_iter().collect());
    let item = suggest(&vault.scope, &policy, &file).unwrap();
    assert_eq!(item.target.name, "算法");
    assert!(item.reason.contains("子串"));
    assert!(suggest(&vault.scope, &policy, &folder.join("T2.md")).is_none());
    assert!(suggest(&vault.scope, &policy, &folder.join("../私人/T1.md")).is_none());
    assert!(
        InboxRules::new(&vault.scope, &policy)
            .suggest(&vault.workspace, &vault.path("私人"), &file)
            .is_none()
    );
    let mut single = Scope::default();
    single.set_source(&note("T1"), false);
    single.add_target(Path::new("算法"));
    assert!(suggest(&single, &policy, &file).is_none());
    policy
        .rules
        .enable([rule(0), rule(1)].into_iter().collect());
    assert!(suggest(&vault.scope, &policy, &file).is_none());
    assert!(!item.current(&vault.scope, &policy, &vault.records));
    policy.rules.enable([rule(0)].into_iter().collect());
    vault.scope.set_excluded(Path::new("收件箱"), true);
    assert!(suggest(&vault.scope, &policy, &file).is_none());
    assert!(!item.current(&vault.scope, &policy, &vault.records));
    assert!(!vault.store().directory().exists());
    assert_eq!(before, vault.snapshot());
}

#[test]
fn verification_hides_answers_and_never_reuses_withdrawn_examples() {
    let mut vault = Vault::new();
    let path = note("T1");
    fs::write(
        vault.workspace.root().join(&path),
        "# 最长无重复子串\n\nBODY_SENTINEL #算法题",
    )
    .unwrap();
    vault.scan();
    let rules = RuleSet::default();
    let verify = |vault: &Vault| {
        classify::Request::verification(
            &vault.index,
            &vault.scope,
            &Recall::new(&vault.scope, &rules, &vault.records),
            "按主题归类",
            &vault.records,
        )
    };
    vault.records.confirm(&vault.index, &path, target("算法"));
    let request = verify(&vault);
    let prompt = request.prompt();
    assert!(prompt.contains("最长无重复子串") && prompt.contains("算法题"));
    assert!(!prompt.contains("BODY_SENTINEL") && !prompt.contains("收件箱"));
    let data: serde_json::Value =
        serde_json::from_str(prompt.split_once("资料：\n").unwrap().1).unwrap();
    let item = &data["items"][0];
    assert_eq!(item.as_object().unwrap().len(), 3);
    assert_eq!(item["item"], "u1");
    assert_eq!(item["snippets"].as_array().unwrap().len(), 3);
    assert_eq!(item["candidates"].as_array().unwrap().len(), 2);
    vault
        .records
        .confirm(&vault.index, &path, target("计算机网络"));
    assert_eq!(verify(&vault).prompt(), prompt);
    assert!(
        refine::Request::new(&vault.records, &rules, "", &vault.scope)
            .check()
            .is_err()
    );
    vault.records.learn(&vault.index, &path, "示例");
    let refine = refine::Request::new(&vault.records, &rules, "", &vault.scope);
    assert!(verify(&vault).check().is_ok());
    vault.records.forget_example(&path);
    assert!(verify(&vault).check().is_err());
    assert!(!refine.is_current(&vault.records, &rules, &vault.scope));
    vault.scope.set_excluded(Path::new("收件箱"), true);
    assert!(!request.is_current(&vault.index, &vault.scope));
}

#[test]
fn a_category_offered_for_another_note_is_not_a_valid_answer() {
    let mut vault = Vault::new();
    for i in 0..25 {
        vault.scope.add_target(Path::new(&format!("无关{i}")));
    }
    let only_second = vault.scope.add_target(Path::new("接收窗口"));
    let rules = sample_rules("rules-r2.json");
    let recall = Recall::new(&vault.scope, &rules, &vault.records);
    let paths = [note("T1"), note("U1")];
    let request = classify::Request::new(
        &vault.index,
        &vault.scope,
        &recall,
        "",
        paths.iter().map(PathBuf::as_path),
    );
    assert!(request.prompt().contains(&only_second));
    let answers = request
        .parse(
            &serde_json::json!([
                {"item":"u1","decision":"suggest","target":only_second,"evidence":["h1"]},
                {"item":"u2","decision":"suggest","target":only_second,"evidence":["h2"]}
            ])
            .to_string(),
        )
        .unwrap();
    assert_eq!(answers[&paths[0]].answer, classify::Answer::Refused);
    assert!(matches!(
        answers[&paths[1]].answer,
        classify::Answer::Suggest { .. }
    ));
}

#[test]
fn guidance_and_rule_rollbacks_are_independent_and_preserve_decisions() {
    let vault = confirmed_vault();
    let store = vault.store();
    let before = vault.snapshot();
    store.save_records(&vault.records).unwrap();
    let mut policy = Policy::default();
    policy.enable_rules(sample_rules("rules-r1.json"), &vault.records);
    let first = Guidance {
        text: "按主题。".into(),
        ..Default::default()
    };
    policy.guidance.enable(first.clone());
    policy.enable_rules(sample_rules("rules-r2.json"), &vault.records);
    policy.guidance.enable(Guidance {
        text: "按用途。".into(),
        ..Default::default()
    });
    store.save_policy(&policy).unwrap();
    let mut restored = store.policy().unwrap();
    assert_eq!(
        restored.guidance.current().changes(&first.text),
        (vec!["按用途。"], vec!["按主题。"])
    );
    restored
        .guidance
        .enable(restored.guidance.previous().unwrap().clone());
    assert_eq!(restored.guidance.current(), &first);
    assert_eq!(restored.rules.revision(), 2);
    restored.enable_rules(restored.rules.previous().unwrap().clone(), &vault.records);
    assert_eq!(restored.rules.revision(), 1);
    assert_eq!(restored.guidance.current(), &first);
    assert_eq!(store.records().unwrap(), vault.records);
    assert_eq!(vault.snapshot(), before);
}

#[test]
fn inbox_decisions_enter_the_plan_only_after_confirmation() {
    let mut vault = Vault::new();
    let store = vault.store();
    let mut policy = Policy::default();
    policy.enable_rules(sample_rules("rules-r2.json"), &vault.records);
    store.save_scope(&vault.scope).unwrap();
    store.save_policy(&policy).unwrap();
    let before = vault.snapshot();
    let rules = InboxRules::load(&store).unwrap();
    let folder = vault.path("收件箱");
    let file = folder.join("T1.md");
    let preview = rules.suggest(&vault.workspace, &folder, &file).unwrap();
    assert!(plan(&vault, |_| true).items.is_empty());
    assert!(preview.record(&store).unwrap());
    assert!(!preview.record(&store).unwrap());
    vault.records = store.records().unwrap();
    let pending = plan(&vault, |_| true);
    assert_eq!(pending.items.len(), 1);
    assert_eq!(planned(&pending, "T1").to, Path::new("算法/T1.md"));
    assert_eq!(before, vault.snapshot());
}

#[test]
fn inbox_agent_proposal_requires_current_scoped_content_and_confirmation() {
    let vault = Vault::new();
    let policy = Policy::default();
    let rules = InboxRules::new(&vault.scope, &policy);
    let folder = vault.path("收件箱");
    let file = folder.join("U1.md");
    let before = vault.snapshot();
    let (path, index) = rules.read_one(&vault.workspace, &folder, &file).unwrap();
    let req = classify::Request::new(
        &index,
        &vault.scope,
        &Recall::new(&vault.scope, policy.rules.current(), &vault.records),
        "",
        [path.as_path()],
    );
    req.check().unwrap();
    assert!(!req.prompt().contains("收件箱"));
    let answer = |target: &str| {
        let data = serde_json::json!([{
            "item":"u1", "decision":"suggest", "evidence":["h2"], "target": target,
            "reason":"接收窗口"
        }]);
        let candidate = req.parse(&data.to_string()).unwrap().remove(&path).unwrap();
        rules.from_candidate(path.clone(), index.clone(), candidate)
    };
    assert!(answer("../私人").is_none());
    let net = Scope::default().add_target(Path::new("计算机网络"));
    let proposal = answer(&net).unwrap();
    assert!(proposal.still_matches(&rules, &vault.workspace, &folder, &file));
    assert_eq!(proposal.target.name, "计算机网络");
    assert!(vault.records.outcome(&path).is_none());
    assert_eq!(before, vault.snapshot());
    std::fs::write(&file, "# changed").unwrap();
    assert!(!proposal.still_matches(&rules, &vault.workspace, &folder, &file));
}
