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
    assert_eq!(run("fixtures/markdown/mixed.md"), Some(0));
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
