//! 核对整理样本与任务书第 5.1 节的预期。判断逻辑独立编写，不调用产品代码。

use std::{collections::BTreeSet, fs, path::PathBuf};

use serde_json::Value;

const NOTES: [&str; 6] = ["T1", "T2", "U1", "U2", "U3", "U4"];

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/organize")
}

fn json(name: &str) -> Value {
    serde_json::from_str(&fs::read_to_string(root().join(name)).unwrap()).unwrap()
}

fn list(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

/// 命中唯一目标时返回它。
fn judge(rules: &Value, headings: &[String]) -> Option<String> {
    let mut targets = BTreeSet::new();
    for rule in list(&rules["rules"]) {
        if rule["field"] != "heading" {
            continue;
        }
        let matches = headings.iter().any(|heading| {
            let has = |word: &Value| {
                heading
                    .to_lowercase()
                    .contains(&word.as_str().unwrap().to_lowercase())
            };
            list(&rule["all"]).iter().all(has) && !list(&rule["exclude"]).iter().any(has)
        });
        if matches {
            targets.insert(rule["target"].as_str().unwrap().to_owned());
        }
    }
    (targets.len() == 1).then(|| targets.pop_first().unwrap())
}

fn headings(item: &Value) -> Vec<String> {
    list(&item["headings"])
        .iter()
        .map(|heading| heading.as_str().unwrap().to_owned())
        .collect()
}

/// 工作区中一篇样本的标题。
fn note(name: &str) -> Vec<String> {
    fs::read_to_string(root().join(format!("workspace/收件箱/{name}.md")))
        .unwrap()
        .lines()
        .filter_map(|line| Some(line.trim_start_matches('#').strip_prefix(' ')?.to_owned()))
        .collect()
}

#[test]
fn holdout_results_match_the_plan() {
    let cases = json("cases.json");
    // 给出建议、其中正确、误分、待判断。
    let count = |rules: &str| {
        let rules = json(rules);
        let mut counts = (0, 0, 0, 0);
        for item in list(&cases["holdout"]) {
            match judge(&rules, &headings(item)) {
                None => counts.3 += 1,
                Some(target) => {
                    counts.0 += 1;
                    if item["target"] == target.as_str() {
                        counts.1 += 1;
                    } else {
                        counts.2 += 1;
                    }
                }
            }
        }
        counts
    };
    assert_eq!(count("rules-r1.json"), (2, 2, 0, 3));
    assert_eq!(count("rules-r2.json"), (3, 3, 0, 2));
    assert_eq!(count("rules-overreach.json"), (4, 3, 1, 1));
}

#[test]
fn workspace_notes_match_the_plan() {
    let judged = |rules: &str| {
        let rules = json(rules);
        NOTES.map(|name| judge(&rules, &note(name)).unwrap_or_default())
    };
    assert_eq!(judged("rules-r1.json"), ["algo", "net", "", "", "", ""]);
    assert_eq!(
        judged("rules-r2.json"),
        ["algo", "net", "net", "net", "", ""]
    );
    let combined = json("rules-combined.json");
    let judge = |heading: &str| judge(&combined, &[heading.to_owned()]);
    assert_eq!(judge("TCP 滑动窗口").as_deref(), Some("net"));
    assert_eq!(judge("TCP 滑动窗口题解"), None);
}

#[test]
fn holdout_notes_are_absent_from_the_workspace() {
    let cases = json("cases.json");
    let known: Vec<_> = NOTES.into_iter().flat_map(note).collect();
    for item in list(&cases["examples"]) {
        assert!(headings(item).iter().all(|heading| known.contains(heading)));
    }
    for item in list(&cases["holdout"]) {
        assert!(!headings(item).iter().any(|heading| known.contains(heading)));
    }
}
