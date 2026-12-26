use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

use serde_json::Value;

const ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

fn tenon(arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_tenon"))
        .args(arguments)
        .current_dir(ROOT)
        .output()
        .unwrap()
}

fn json(output: &Output) -> Value {
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn exit_codes_distinguish_problems_from_failures() {
    let run = |file: &str| tenon(&["markdown", "check", file, "--json"]).status.code();
    // 其中的 tenon-ui 围栏没有声明版本，不能算作已校验。
    assert_eq!(run("fixtures/markdown/mixed.md"), Some(1));
    assert_eq!(run("fixtures/markdown/headings.md"), Some(0));
    assert_eq!(run("fixtures/markdown/links.md"), Some(1));
    assert_eq!(run("fixtures/markdown/interactive.md"), Some(1));
    assert_eq!(run("fixtures/experience/两条规则.md"), Some(0));
    assert_eq!(run("fixtures/markdown/no-such-file.md"), Some(2));
    assert_eq!(tenon(&["unknown"]).status.code(), Some(2));
}

#[test]
fn failures_are_json_when_requested() {
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("gbk.md");
    fs::write(&file, [0xc4, 0xe3]).unwrap();
    let file = file.to_str().unwrap();
    for arguments in [
        &["markdown", "check", "no-such-file.md", "--json"][..],
        &["markdown", "check", file, "--json"],
        &["theme", "validate", "no-such-file.toml", "--json"],
        &["markdown", "check", "--json"],
    ] {
        let output = tenon(arguments);
        assert_eq!(output.status.code(), Some(2));
        assert_eq!(json(&output)["code"], 2);
        assert!(!json(&output)["error"].as_str().unwrap().is_empty());
        assert!(output.stderr.is_empty());
    }
    let text = tenon(&["markdown", "check", "no-such-file.md"]);
    assert!(text.stdout.is_empty() && !text.stderr.is_empty());
    assert_eq!(tenon(&["--help", "--json"]).status.code(), Some(0));
}

#[test]
fn validates_themes() {
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("theme.toml");
    fs::write(&file, "schema_version = 1\n[app]\naccent = \"red\"\n").unwrap();
    let output = tenon(&["theme", "validate", file.to_str().unwrap(), "--json"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(json(&output)["error"].as_str().unwrap().contains("line 3"));
}

#[test]
fn bundled_skill_examples_are_valid() {
    let output = tenon(&["skills", "path"]);
    let skill = String::from_utf8(output.stdout).unwrap();
    let examples = Path::new(skill.trim()).join("examples");
    let example = |name: &str| examples.join(name).to_str().unwrap().to_owned();
    for name in ["research-note.md", "stepper.md"] {
        let note = tenon(&["markdown", "check", &example(name), "--json"]);
        assert_eq!(json(&note)["issues"], serde_json::json!([]));
    }
    let theme = tenon(&["theme", "validate", &example("paper.toml"), "--json"]);
    assert_eq!(json(&theme)["valid"], true);
}

#[test]
fn every_supported_component_has_a_bundled_example() {
    let report = json(&tenon(&["ui", "capabilities", "--json"]));
    assert_eq!(report["limits"]["block_bytes"], 65536);
    let components = report["components"].as_array().unwrap();
    let names: Vec<_> = components
        .iter()
        .map(|component| &component["type"])
        .collect();
    assert_eq!(names, ["stepper", "compare", "explorer", "quiz", "panel"]);
    for component in components {
        let file = component["example"].as_str().unwrap();
        let source = fs::read_to_string(file).unwrap();
        assert!(source.contains(&format!("\"type\": {}", component["type"])));
        let note = tenon(&["markdown", "check", file, "--json"]);
        assert_eq!(json(&note)["issues"], serde_json::json!([]), "{file}");
    }
}

#[test]
fn rules_are_evaluated_on_an_independent_holdout() {
    let evaluate =
        |rules: &str, cases: &str| tenon(&["rules", "evaluate", rules, "--cases", cases, "--json"]);
    let cases = "fixtures/organize/cases.json";
    let passed = evaluate("fixtures/organize/rules-r2.json", cases);
    assert_eq!(passed.status.code(), Some(0));
    assert_eq!(json(&passed)["holdout"]["suggested"], 3);
    // 只输出编号与计数。
    assert!(!String::from_utf8_lossy(&passed.stdout).contains("子串"));
    let failed = evaluate("fixtures/organize/rules-overreach.json", cases);
    assert_eq!(failed.status.code(), Some(1));
    assert_eq!(json(&failed)["holdout"]["wrong"], 1);

    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("cases.json");
    let mut value: Value =
        serde_json::from_str(&fs::read_to_string(Path::new(ROOT).join(cases)).unwrap()).unwrap();
    value["holdout"] = serde_json::json!([]);
    fs::write(&file, value.to_string()).unwrap();
    let missing = evaluate("fixtures/organize/rules-r2.json", file.to_str().unwrap());
    assert_eq!(missing.status.code(), Some(2));
    assert!(
        json(&missing)["error"]
            .as_str()
            .unwrap()
            .contains("holdout")
    );

    let invalid = tenon(&["rules", "validate", cases, "--json"]);
    assert_eq!(invalid.status.code(), Some(1));
    assert_eq!(json(&invalid)["valid"], false);
}

#[test]
fn the_organize_skill_ships_working_examples() {
    let output = tenon(&["skills", "path", "tenon-organize"]);
    let skill = String::from_utf8(output.stdout).unwrap();
    let examples = Path::new(skill.trim()).join("examples");
    let example = |name: &str| examples.join(name).to_str().unwrap().to_owned();
    let output = tenon(&[
        "rules",
        "evaluate",
        &example("rules.json"),
        "--cases",
        &example("cases.json"),
        "--json",
    ]);
    assert_eq!(output.status.code(), Some(0));
}

#[test]
fn import_preview_and_interaction_share_the_panel_example() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("sample.md");
    let dest = file.to_str().unwrap();
    let args = [
        "markdown",
        "import",
        "skills/tenon-markdown/examples/panel.md",
        "--output",
        dest,
    ];
    assert!(tenon(&args).status.success());
    assert!(!tenon(&args).status.success());
    let preview = tenon(&["markdown", "preview", dest]);
    assert!(String::from_utf8_lossy(&preview.stdout).contains("已选合计 0"));
    let demo = tenon(&["ui", "interact", dest, "--state", "3"]);
    assert!(String::from_utf8_lossy(&demo.stdout).contains("已选合计 70"));
    assert!(
        !tenon(&["ui", "interact", dest, "--state", "16"])
            .status
            .success()
    );
}
