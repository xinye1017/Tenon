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
        .next(&vault.index, &vault.records, &judgments)
        .unwrap();
    assert_eq!(question.path, note("U1"));
    assert_eq!(question.related, [note("U2")]);
    assert_eq!(question.shared.as_deref(), Some("接收窗口"));

    // 只确认 U1，不替 U2 确认，本轮也不再问 U2。
    vault.records.confirm(&vault.index, &note("U1"), net);
    round.finish(&question);
    assert!(vault.records.outcome(&note("U2")).is_none());
    let next = round
        .next(&vault.index, &vault.records, &judgments)
        .unwrap();
    assert_eq!(next.path, note("U4"));

    // 跳过计入次数；依据没有改变时，重新打开也不再询问。
    let note_u4 = &vault.index.notes[&note("U4")];
    vault
        .records
        .skip(&note("U4"), note_u4, judgments.get(&note("U4")));
    round.finish(&next);
    let last = round
        .next(&vault.index, &vault.records, &judgments)
        .unwrap();
    round.finish(&last);
    assert!(round.is_finished());
    assert_eq!(round.next(&vault.index, &vault.records, &judgments), None);
    let reopened = Round::default()
        .next(&vault.index, &vault.records, &judgments)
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
        .next(&vault.index, &vault.records, &Judgments::default())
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
