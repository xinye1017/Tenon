// `super::*` 带入了 GPUI 的同名属性宏。
use core::prelude::v1::test;

use gpui_kit::{EntityInputHandler as _, TestAppContext, VisualTestContext, base::Root};

use super::*;

#[gpui_kit::test]
fn composing_text_is_not_reported_as_missing(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        init(cx);
        crate::theme::apply(&Default::default(), cx);
    });
    let mut reader = None;
    let window = cx.add_window(|window, cx| {
        let document = Document::prepare("例子：abba".to_owned(), |_| Err("图片"));
        let content = cx.new(|cx| Reader::new(document, BlockRenderers::new(true), cx));
        reader = Some(content.clone());
        Root::new(content, window, cx)
    });
    let reader = reader.unwrap();
    let cx = &mut VisualTestContext::from_window(window.into(), cx);
    // 正文在下一帧才填充。
    for _ in 0..4 {
        cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.run_until_parked();
    }
    assert!(reader.read_with(cx, |reader, cx| reader.has_content(cx)));
    reader.update_in(cx, Reader::open_find);
    let find = |reader: &Reader, cx: &App| {
        let find = reader.find.as_ref().unwrap();
        (find.matches.len(), find.status(cx))
    };
    let input = reader.read_with(cx, |reader, _| reader.find.as_ref().unwrap().input.clone());

    input.update_in(cx, |input, window, cx| {
        input.replace_and_mark_text_in_range(None, "ab'ba", None, window, cx);
    });
    cx.run_until_parked();
    assert_eq!(reader.read_with(cx, find), (0, String::new()));

    // 上屏后查找。
    input.update_in(cx, |input, window, cx| {
        input.replace_text_in_range(None, "abba", window, cx);
    });
    cx.run_until_parked();
    assert_eq!(reader.read_with(cx, find), (1, "1 / 1".to_owned()));

    input.update_in(cx, |input, window, cx| {
        input.replace_text_in_range(Some(0..4), "没有", window, cx);
    });
    cx.run_until_parked();
    assert_eq!(reader.read_with(cx, find), (0, "无结果".to_owned()));
}
