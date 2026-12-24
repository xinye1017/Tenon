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
    assert_eq!(names, ["stepper", "compare", "explorer", "quiz"]);
    for component in components {
        let file = component["example"].as_str().unwrap();
        let source = fs::read_to_string(file).unwrap();
        assert!(source.contains(&format!("\"type\": {}", component["type"])));
        let note = tenon(&["markdown", "check", file, "--json"]);
        assert_eq!(json(&note)["issues"], serde_json::json!([]), "{file}");
    }
}
