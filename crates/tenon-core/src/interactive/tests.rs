use super::*;

fn stepper(items: &str, steps: &str) -> String {
    format!(r#"{{"version":1,"type":"stepper","title":"题","items":{items},"steps":[{steps}]}}"#)
}

fn step(range: &str, values: &str) -> String {
    stepper(
        r#"["a","b","b","a"]"#,
        &format!(r#"{{"range":{range},"values":{values},"note":"说明"}}"#),
    )
}

fn read_stepper(code: &str) -> Stepper {
    match parse(code) {
        Ok(Component::Stepper(stepper)) => stepper,
        other => panic!("{other:?}"),
    }
}

fn reason(code: &str) -> String {
    match parse(code) {
        Err(Problem::Invalid(fault)) => fault.to_string(),
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_sample_matches_a_known_answer() {
    let source = include_str!("../../../../fixtures/experience/滑动窗口.md");
    let code = source
        .split_once("```tenon-ui\n")
        .and_then(|(_, rest)| rest.split_once("\n```"))
        .unwrap()
        .0;
    let stepper = read_stepper(code);
    assert_eq!(stepper.items.concat(), "abba");
    // 独立计算最长无重复子串，与样本逐步对照。
    let (mut left, mut best) = (0, 0);
    for (right, step) in stepper.steps.iter().enumerate() {
        while stepper.items[left..right].contains(&stepper.items[right]) {
            left += 1;
        }
        best = best.max(right + 1 - left);
        assert_eq!(step.range, left..right + 1);
        assert_eq!(
            step.values,
            [("left", left), ("right", right), ("best", best)]
                .map(|(name, value)| (name.to_owned(), Value::Integer(value as i64)))
        );
    }
    assert_eq!(stepper.steps.len(), 4);
}

#[test]
fn empty_windows_are_allowed_at_every_position() {
    for (text, range) in [("[0,0]", 0..0), ("[2,2]", 2..2), ("[4,4]", 4..4)] {
        let stepper = read_stepper(&step(text, "{}"));
        assert_eq!(stepper.steps[0].range, range);
        assert!(stepper.steps[0].values.is_empty());
    }
    for range in [
        "[3,2]",
        "[0,5]",
        "[-1,2]",
        "[0,1.0]",
        "[0]",
        "[0,1,2]",
        "[0,18446744073709551615]",
    ] {
        reason(&step(range, "{}"));
    }
}

#[test]
fn duplicate_keys_are_rejected_after_decoding() {
    for values in [r#"{"left":1,"left":2}"#, r#"{"a":1,"\u0061":2}"#] {
        assert!(reason(&step("[0,1]", values)).contains("变量名重复"));
    }
    let twice = r#""title":"一","\u0074itle":"二","#;
    reason(&step("[0,1]", "{}").replace(r#""title":"题","#, twice));
    reason(&step("[0,1]", "{}").replace(r#""note""#, r#""note":"一","note""#));
    reason(&step("[0,1]", "{}").replace(r#""version":1"#, r#""version":1,"version":1"#));
}

#[test]
fn values_keep_their_order_and_limits() {
    let values = |count: usize| {
        let values: Vec<_> = (0..count)
            .map(|index| format!(r#""v{index}":{index}"#))
            .collect();
        format!("{{{}}}", values.join(","))
    };
    let stepper = read_stepper(&step("[0,1]", &values(8)));
    assert_eq!(stepper.steps[0].values[7], ("v7".into(), Value::Integer(7)));
    assert!(reason(&step("[0,1]", &values(9))).contains("8 个变量"));
    parse(&step("[0,1]", r#"{"b":-9223372036854775808,"a":"是"}"#)).unwrap();
    for values in [
        r#"{"a":9223372036854775808}"#,
        r#"{"a":1.5}"#,
        r#"{"a":null}"#,
        r#"{"a":[1]}"#,
        r#"{"":1}"#,
    ] {
        reason(&step("[0,1]", values));
    }
}

#[test]
fn every_limit_rejects_one_past_the_end() {
    let one = r#"{"range":[0,0],"values":{},"note":"说"}"#;
    let list = |item: &str, count: usize| vec![item; count].join(",");
    let items = |count| format!("[{}]", list(r#""榫""#, count));
    parse(&stepper(&items(64), &list(one, 128))).unwrap();
    for code in [
        stepper(&items(0), one),
        stepper(&items(65), one),
        stepper(&items(1), ""),
        stepper(&items(1), &list(one, 129)),
        stepper(&format!(r#"["{}"]"#, "榫".repeat(33)), one),
        stepper(&items(1), &one.replace('说', &"说".repeat(301))),
        stepper(&items(1), one).replace('题', &"题".repeat(81)),
        stepper(&items(1), one).replace('题', ""),
    ] {
        reason(&code);
    }
    let code = stepper(&items(1), one);
    let padded = |length: usize| code.clone() + &" ".repeat(length - code.len());
    parse(&padded(MAX_BYTES)).unwrap();
    assert!(reason(&padded(MAX_BYTES + 1)).contains("64 KiB"));
}

#[test]
fn only_one_strict_object_is_accepted() {
    let valid = step("[0,1]", "{}");
    for code in [
        String::new(),
        "[]".into(),
        format!("{valid}{valid}"),
        valid.replace(r#""title""#, r#""extra":1,"title""#),
        valid.replace(r#""note""#, r#""script":"","note""#),
        valid.replace(r#""note":"说明""#, r#""none":1"#),
        stepper(r#"["a"]"#, r#"[[0,1],{},"说明"]"#),
        r#"[1,"stepper","题",["a"],[]]"#.into(),
    ] {
        reason(&code);
    }
    for code in [
        valid.replace(r#""version":1"#, r#""version":2,"later":true"#),
        valid.replace("stepper", "chart"),
        r#"{"component":"card"}"#.into(),
    ] {
        assert!(matches!(parse(&code), Err(Problem::Unsupported(_))));
    }
}

#[test]
fn fences_must_be_closed() {
    for closed in [
        "```tenon-ui\n{}\n```",
        "~~~~ tenon-ui\n{}\n~~~~~ ",
        "```tenon-ui\n> {}\n> ```",
    ] {
        assert!(is_closed(closed), "{closed}");
    }
    for open in [
        "```tenon-ui",
        "```tenon-ui\n{}",
        "````tenon-ui\n{}\n```",
        "```tenon-ui\n{} ```",
        "    {}",
    ] {
        assert!(!is_closed(open), "{open}");
    }
}

const SAMPLES: &str = include_str!("../../../../fixtures/experience/两条规则.md");

fn sample(index: usize) -> String {
    fences(SAMPLES).remove(index).code
}

/// 第 `index` 个样本把 `from` 换成 `to` 后被拒绝的原因。
fn changed(index: usize, from: &str, to: &str) -> String {
    let code = sample(index);
    assert!(code.contains(from), "{from}");
    reason(&code.replacen(from, to, 1))
}

/// 独立枚举全部子串。
fn longest(text: &str, legal: impl Fn(&[char]) -> bool) -> usize {
    let text: Vec<_> = text.chars().collect();
    (0..text.len())
        .flat_map(|start| (start + 1..=text.len()).map(move |end| start..end))
        .filter(|range| legal(&text[range.clone()]))
        .map(|range| range.len())
        .max()
        .unwrap()
}

fn kinds(text: &[char]) -> usize {
    text.iter().collect::<std::collections::HashSet<_>>().len()
}

#[test]
fn compare_sample_matches_a_known_answer() {
    let Component::Compare(compare) = parse(&sample(0)).unwrap() else {
        panic!()
    };
    let unique = longest("abba", |text| kinds(text) == text.len());
    let two = longest("abba", |text| kinds(text) <= 2);
    assert_eq!(
        compare.rows[2].cells,
        [unique, two].map(|length| length.to_string())
    );
    assert_eq!(compare.visible_rows(true).count(), 3);
    assert!(compare.text(false).ends_with("是否连续\t是\t是"));
    assert!(!compare.text(true).contains("是否连续"));
}

#[test]
fn compare_rejects_mismatched_tables() {
    assert!(changed(0, r#", "至多 2 种字符"]"#, "]").contains("columns"));
    assert!(changed(0, "至多 2 种字符", "无重复字符").contains("重复"));
    assert!(changed(0, "无重复字符", " ").contains("空白"));
    assert!(changed(0, "最大长度", "约束").contains("rows[2].label"));
    assert!(changed(0, r#"["2", "4"]"#, r#"["2"]"#).contains("rows[2].cells"));
    assert!(changed(0, r#"["2", "4"]"#, r#"["2", ""]"#).contains("rows[2].cells[1]"));
    // 不归并空白。
    let code = sample(0).replace(r#"["是", "是"]"#, r#"["是", "是 "]"#);
    let Ok(Component::Compare(compare)) = parse(&code) else {
        panic!()
    };
    assert_eq!(compare.visible_rows(true).count(), 4);
}

#[test]
fn explorer_samples_match_known_answers() {
    let Component::Explorer(explorer) = parse(&sample(1)).unwrap() else {
        panic!()
    };
    let text = explorer.items.concat();
    for (index, sample) in explorer.samples.iter().enumerate() {
        let limit = index + 1;
        assert_eq!(sample.at, Position::Number(limit as f64));
        assert_eq!(
            sample.value,
            longest(&text, |text| kinds(text) <= limit) as f64
        );
        let window: Vec<_> = text[sample.range.clone().unwrap()].chars().collect();
        assert_eq!((window.len() as f64, kinds(&window)), (sample.value, limit));
    }
    assert!(
        explorer
            .text(1)
            .contains("K = 2\n最长长度：4\n范围 [2, 6)：a c c c\n")
    );

    let Component::Explorer(rates) = parse(&sample(3)).unwrap() else {
        panic!()
    };
    assert!(rates.text(1).contains("学习率 = 0.01\n准确率：92.4%\n"));
    let Component::Explorer(cache) = parse(&sample(4)).unwrap() else {
        panic!()
    };
    let labels: Vec<_> = cache
        .samples
        .iter()
        .map(|sample| sample.at.to_string())
        .collect();
    assert_eq!(labels, ["冷启动", "预热中", "热缓存"]);
    assert_eq!(cache.value_text(&cache.samples[2]), "1.5 ms");
}

#[test]
fn explorer_rejects_ambiguous_positions_and_values() {
    for (from, to) in [
        ("0.01", "0.001"),
        ("0.01", "0.0001"),
        ("0.01", r#""0.01""#),
        ("0.01", "null"),
        ("0.01", "1e999"),
        ("92.4", "-1"),
        ("92.4", "NaN"),
        ("92.4", "1e999"),
        ("92.4", r#""92.4""#),
        (r#""%""#, r#"" ""#),
        (r#""%""#, "null"),
        (r#""value": 92.4"#, r#""value": 92.4, "range": [0, 1]"#),
    ] {
        changed(3, from, to);
    }
    changed(4, "预热中", " 冷启动 ");
    changed(4, "预热中", " ");
    changed(1, r#", "range": [2, 6]"#, "");
    changed(1, "[2, 6]", "[2, 7]");
    changed(1, r#""at": 2"#, r#""at": 1.0"#);

    let accepted = |from: &str, to: &str| parse(&sample(3).replacen(from, to, 1)).unwrap();
    accepted("0.001", "-5");
    accepted("90.8", "0");
    let empty = sample(1).replacen("[3, 6]", "[6, 6]", 1);
    assert!(
        parse(&empty)
            .unwrap()
            .initial_text()
            .contains("范围 [6, 6)：")
    );
}

#[test]
fn numbers_stay_distinguishable() {
    for (value, text) in [
        (0.1, "0.1"),
        (1., "1"),
        (0.30000000000000004, "0.30000000000000004"),
        (0.0001, "0.0001"),
        (0.00001, "1e-5"),
        (1e20, "1e20"),
        (-2.5, "-2.5"),
        (0., "0"),
    ] {
        assert_eq!(format_number(value), text);
        assert_eq!(text.parse::<f64>().unwrap(), value);
    }
}

#[test]
fn quizzes_reveal_the_answer_only_after_submission() {
    let component = parse(&sample(2)).unwrap();
    let Component::Quiz(quiz) = &component else {
        panic!()
    };
    let answer = longest("aab", |text| kinds(text) <= 2).to_string();
    assert_eq!(quiz.options[quiz.answer].text, answer);
    for text in [
        quiz.text(None),
        component.initial_text(),
        component.searchable_text(),
    ] {
        assert!(text.contains("aab 中至多"));
        assert!(!text.contains("正确答案"));
        assert!(
            quiz.options
                .iter()
                .all(|option| !text.contains(&option.feedback))
        );
    }
    let text = quiz.text(Some(1));
    assert!(text.contains("已选：2\n你可能套用了") && text.ends_with("正确答案：3"));
    assert!(!text.contains("整个 aab"));

    assert!(changed(2, r#""answer": 2"#, r#""answer": 3"#).contains("answer"));
    changed(2, r#""answer": 2"#, r#""answer": "2""#);
    changed(2, r#""text": "2""#, r#""text": "1""#);
    changed(2, "整个 aab 只包含 a 和 b，三位全部合法。", "");
}

#[test]
fn quoted_text_replaces_components_but_not_other_code() {
    let document = Document::prepare(
        format!("前。\n\n{SAMPLES}\n~~~\n```tenon-ui\n{{}}\n```\n~~~\n\n```tenon-ui\n{{}}\n```\n"),
        |_| Err(""),
    );
    let all = 0..document.source.len();
    let text = visible_text(&document, all.clone(), |_| None);
    assert!(text.starts_with("前。\n") && text.contains("aab 中至多"));
    assert!(!text.contains("feedback") && !text.contains("你可能套用了"));
    assert_eq!(text.matches("```tenon-ui\n{}\n```").count(), 2);
    let text = visible_text(&document, all, |fence| {
        fence.code.contains("quiz").then(|| "已替换".to_owned())
    });
    assert!(text.contains("## 自测\n\n已替换\n\n答错时"));
}

#[test]
fn only_the_first_blocks_are_displayed() {
    let block = "```tenon-ui\n{}\n```\n";
    assert_eq!(display_limit(&block.repeat(MAX_BLOCKS)), usize::MAX);
    assert_eq!(
        display_limit(&block.repeat(MAX_BLOCKS + 1)),
        block.len() * MAX_BLOCKS
    );
    let large = format!("```tenon-ui\n{}\n```\n", " ".repeat(MAX_BYTES - 1) + "x");
    assert_eq!(display_limit(&large.repeat(8)), usize::MAX);
    assert_eq!(display_limit(&large.repeat(9)), large.len() * 8);

    // 改写双链后，上限仍指向显示文本中的同一个围栏。
    let source = format!(
        "[[另一篇笔记]]

{}",
        block.repeat(MAX_BLOCKS + 1)
    );
    let document = Document::prepare(source, |_| Err(""));
    assert_ne!(document.source, document.display);
    assert_eq!(
        document.interactive_limit,
        Some(display_limit(&document.display))
    );
}

#[test]
fn diagnoses_locate_the_field_without_quoting_content() {
    let quiz = |answer: &str| {
        format!(
            "```tenon-ui\n{{\"version\":1,\"type\":\"quiz\",\"title\":\"题\",\"question\":\"问\",\n\
             \"options\":[{{\"text\":\"甲\",\"feedback\":\"一\"}},{{\"text\":\"乙\",\"feedback\":\"二\"}}],\n\
             \"answer\":{answer}}}\n```\n"
        )
    };
    let source = format!("{}\n{}\n{}", quiz("1"), quiz("2"), quiz("\"机密\""));
    let found = diagnose(&source);
    let faults: Vec<_> = found
        .iter()
        .map(|diagnosis| match &diagnosis.problem {
            Some(Problem::Invalid(fault)) => (diagnosis.number, fault.clone()),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(faults[0].0, 2);
    assert_eq!(faults[0].1.path.as_deref(), Some("answer"));
    assert_eq!((faults[1].0, faults[1].1.line), (3, Some(3)));
    assert!(!faults[1].1.to_string().contains("机密"));
    assert!(source[found[0].range.clone()].starts_with("```tenon-ui"));

    let many = quiz("1").repeat(MAX_BLOCKS + 1);
    let found = diagnose(&many);
    assert_eq!((found.len(), found[0].number), (1, MAX_BLOCKS + 1));
    assert_eq!(found[0].problem, None);
}

#[test]
fn wrapped_json_survives_backticks() {
    let code = r#"{"version":1,"type":"quiz","title":"````","question":"问","options":[
        {"text":"甲","feedback":"一"},{"text":"乙","feedback":"二"}],"answer":0}"#;
    let source = wrap(code).unwrap();
    assert_eq!(fences(&source)[0].code, code);
    assert!(diagnose(&source).is_empty());
    assert_eq!(wrap(r#"{"version":2,"type":"quiz"}"#), None);
    assert_eq!(wrap(r#"{"name":"普通 JSON"}"#), None);
}

#[test]
fn syntax_errors_say_how_to_fix_them() {
    let valid = r#"{"version":1,"type":"compare","title":"题","columns":["甲","乙"],"rows":[{"label":"行","cells":["1","2"]}]}"#;
    let reason = |from: &str, to: &str| match parse(&valid.replacen(from, to, 1)) {
        Err(Problem::Invalid(fault)) => fault.reason,
        other => panic!("{other:?}"),
    };
    for (from, to, expected) in [
        (r#""2"]}]}"#, r#""2"]"#, "JSON 不完整"),
        (r#""甲","乙""#, r#""甲" "乙""#, "缺少逗号"),
        (r#""甲","乙""#, r#""甲",,"乙""#, "多了一个逗号"),
        (r#""2"]"#, r#""2",]"#, "多了一个逗号"),
        (r#""rows""#, "rows", "双引号"),
        (r#""rows""#, r#""row""#, "没有字段 row"),
        (r#""title":"题","#, "", "缺少字段 title"),
        (
            r#""title":"题""#,
            r#""title":"题","title":"题""#,
            "字段 title 重复",
        ),
        (r#""题""#, "1", "类型不符，需要字符串"),
    ] {
        let found = reason(from, to);
        assert!(found.contains(expected), "{found}");
    }
    let point = r#"{"version":1,"type":"explorer","title":"题","parameter":"x","samples":[{"at":1,"value":"一"}]}"#;
    assert!(parse(point).unwrap_err().to_string().contains("需要数字"));
    assert_eq!(declared(point).unwrap().label, "参数图解");
    assert!(declared(r#"{"type":"video"}"#).is_none());
}

#[test]
fn panels_bind_selection_without_running_expressions() {
    let source = include_str!("../../../../skills/tenon-markdown/examples/panel.md");
    let code = &fences(source)[0].code;
    let Component::Panel(panel) = parse(code).unwrap() else {
        panic!()
    };
    assert_eq!(panel.result(0), "已选合计 0");
    assert_eq!(panel.result(3), "已选合计 70");
    assert!(parse(&code.replace("sum", "fetch('https://example.invalid')")).is_err());
    assert!(parse(&code.replace("25", "1000001")).is_err());
    let text = crate::editor::edit_property(
        source,
        source.find("columns").unwrap(),
        "/title",
        "学习计划",
    )
    .unwrap();
    assert_eq!(parse(&fences(&text)[0].code).unwrap().title(), "学习计划");
    assert!(text.starts_with("# 本周阅读"));
}
