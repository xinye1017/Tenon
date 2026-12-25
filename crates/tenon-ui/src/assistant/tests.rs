// `super::*` 带入了 GPUI 的同名属性宏。
use core::prelude::v1::test;
use std::sync::{
    Mutex,
    mpsc::{Receiver, sync_channel},
};

use gpui_kit::{TestAppContext, VisualTestContext, base::Root};
use tenon_ai::provider::{Capabilities, Command, Input, Result};
use tenon_core::{anchor::DocumentId, markdown::Document};

use super::*;
use crate::quote::Quote;

/// 由测试驱动的提供方：记录收到的请求，并按测试给出的顺序返回事件。
#[derive(Default)]
struct Script {
    sessions: Mutex<Vec<(Receiver<Input>, async_channel::Sender<Event>)>>,
}

struct Scripted(&'static str, Arc<Script>);

impl AgentProvider for Scripted {
    fn id(&self) -> &'static str {
        self.0
    }

    fn name(&self) -> &'static str {
        self.0
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::default()
    }

    fn detect(&self) -> Detection {
        Detection {
            availability: Availability::Ready,
            version: None,
            executable: None,
            connection: None,
        }
    }

    fn start_session(&self, _: SessionConfig) -> Result<Session> {
        let (input, inputs) = sync_channel(16);
        let (events, receiver) = async_channel::bounded(16);
        self.1.sessions.lock().unwrap().push((inputs, events));
        Ok(Session::new(input, receiver))
    }
}

struct Panel<'a> {
    script: Arc<Script>,
    view: Entity<Assistant>,
    cx: &'a mut VisualTestContext,
    _data: tempfile::TempDir,
}

impl<'a> Panel<'a> {
    fn open(cx: &'a mut TestAppContext) -> Self {
        let data = tempfile::tempdir().unwrap();
        let script = Arc::new(Script::default());
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::blocks::init(cx);
            crate::theme::apply(&Default::default(), cx);
        });
        let providers: Vec<Arc<dyn AgentProvider>> = vec![
            Arc::new(Scripted("甲", script.clone())),
            Arc::new(Scripted("乙", script.clone())),
        ];
        let mut view = None;
        let window = cx.open_window(size(px(360.), px(800.)), |window, cx| {
            let content =
                cx.new(|cx| Assistant::new(providers, "甲", data.path().to_owned(), window, cx));
            view = Some(content.clone());
            Root::new(content, window, cx)
        });
        let cx = VisualTestContext::from_window(window.into(), cx).into_mut();
        cx.run_until_parked();
        Self {
            script,
            view: view.unwrap(),
            cx,
            _data: data,
        }
    }

    fn update<R>(
        &mut self,
        update: impl FnOnce(&mut Assistant, &mut Window, &mut Context<Assistant>) -> R,
    ) -> R {
        let result = self.view.clone().update_in(self.cx, update);
        self.cx.run_until_parked();
        result
    }

    fn quote(&mut self, document: &Arc<Document>, text: &str) {
        let start = document.source.find(text).unwrap();
        let quote = Quote::new(document, start..start + text.len());
        let document = document.clone();
        self.update(|view, _, cx| view.attach(document, quote, cx));
    }

    fn type_text(&mut self, text: &str) {
        let text = text.to_owned();
        self.update(|view, window, cx| {
            view.input
                .update(cx, |input, cx| input.set_value(text, window, cx));
            view.draft_changed(cx);
        });
    }

    fn send(&mut self) {
        self.update(|view, window, cx| view.send(window, cx));
    }

    fn confirm(&mut self) {
        self.update(|view, window, cx| {
            assert!(view.draft.is_confirming());
            view.send_now(window, cx);
        });
    }

    /// 至今收到的全部请求。
    fn requests(&self) -> Vec<String> {
        let sessions = self.script.sessions.lock().unwrap();
        sessions
            .iter()
            .flat_map(|(inputs, _)| inputs.try_iter())
            .filter_map(|input| match input {
                Input::Command(Command::Send(prompt)) => Some(prompt),
                _ => None,
            })
            .collect()
    }

    fn emit(&mut self, session: usize, event: Event) {
        let events = self.script.sessions.lock().unwrap()[session].1.clone();
        let _ = events.try_send(event);
        self.cx.executor().advance_clock(REFRESH_INTERVAL * 2);
        self.cx.run_until_parked();
    }

    fn replies(&self) -> Vec<String> {
        self.view.read_with(self.cx, |view, _| {
            view.conversation
                .items
                .iter()
                .filter_map(|item| match item {
                    Item::Assistant { text, .. } => Some(text.clone()),
                    _ => None,
                })
                .collect()
        })
    }
}

fn document(source: &str) -> Arc<Document> {
    let mut document = Document::prepare(source.to_owned(), |_| Err("不支持的图片地址"));
    document.id = DocumentId {
        workspace: "vault".into(),
        path: "笔记.md".into(),
    };
    document.into()
}

#[gpui_kit::test]
fn opening_a_draft_sends_nothing(cx: &mut TestAppContext) {
    let mut panel = Panel::open(cx);
    let notes = document("# 题\n\n第一段。\n\n第二段。\n");
    panel.quote(&notes, "第一段。");
    panel.quote(&notes, "第一段。");
    panel.quote(&notes, "第二段。");
    assert_eq!(panel.update(|view, _, _| view.draft.attachments.len()), 2);
    assert!(panel.script.sessions.lock().unwrap().is_empty());

    panel.type_text("解释");
    panel.send();
    let requests = panel.requests();
    assert_eq!(requests.len(), 1);
    assert!(requests[0].contains("```markdown\n第一段。\n```"));
    assert!(requests[0].contains("```markdown\n第二段。\n```"));
    assert!(requests[0].ends_with("用户的问题：\n解释"));
    assert!(panel.update(|view, _, _| view.draft.attachments.is_empty()));
}

#[gpui_kit::test]
fn large_quotes_are_sent_whole_only_after_confirmation(cx: &mut TestAppContext) {
    let mut panel = Panel::open(cx);
    let text = "榫".repeat(2_730) + "ab";
    assert_eq!(text.len(), 8 * 1024);
    let exact = document(&text);
    panel.quote(&exact, &text);
    panel.type_text("问");
    panel.send();
    assert_eq!(panel.requests().len(), 1);
    panel.emit(0, Event::SessionReady);
    panel.emit(0, Event::TurnCompleted);

    let text = text + "c";
    let over = document(&text);
    panel.quote(&over, &text);
    panel.type_text("问");
    panel.send();
    assert!(panel.requests().is_empty());
    // 修改问题、换提供方后须重新确认。
    panel.type_text("再问");
    assert!(!panel.update(|view, _, _| view.draft.is_confirming()));
    panel.send();
    panel.confirm();
    let requests = panel.requests();
    assert_eq!(requests.len(), 1);
    assert!(requests[0].contains(&text));
}

#[gpui_kit::test]
fn nothing_is_sent_above_the_limit(cx: &mut TestAppContext) {
    let mut panel = Panel::open(cx);
    let (first, second) = ("甲".repeat(5_461), "b".repeat(16 * 1024 + 1));
    let notes = document(&format!("{first}\n\n{second}c\n"));
    panel.quote(&notes, &first);
    panel.quote(&notes, &second);
    assert_eq!(first.len() + second.len(), 32 * 1024);
    panel.type_text("问");
    panel.send();
    assert!(panel.update(|view, _, _| view.draft.is_confirming()));

    panel.update(|view, _, cx| view.remove_attachment(1, cx));
    panel.quote(&notes, &format!("{second}c"));
    panel.send();
    assert!(!panel.update(|view, _, _| view.draft.is_confirming()));
    assert!(panel.requests().is_empty());
    assert!(panel.script.sessions.lock().unwrap().is_empty());

    // 明确改为只引用预览片段后，按新范围重新检查。
    panel.update(|view, _, cx| view.quote_preview_only(1, cx));
    panel.send();
    assert!(panel.requests().is_empty());
    panel.confirm();
    let request = panel.requests().remove(0);
    assert!(request.contains(&format!("\n{}\n", "b".repeat(200))));
    assert!(!request.contains(&"b".repeat(201)));
}

#[gpui_kit::test]
fn stale_quotes_wait_for_a_decision(cx: &mut TestAppContext) {
    let mut panel = Panel::open(cx);
    let old = document("# 题\n\n目标段落。\n");
    let moved = document("# 题\n\n新增。\n\n目标段落。\n");
    panel.quote(&old, "目标段落。");
    panel.type_text("问");
    panel.update(|view, _, cx| view.document_changed(&moved, cx));
    panel.send();
    assert!(panel.requests().is_empty());
    panel.update(|view, _, cx| view.update_quote(0, cx));
    let start =
        panel.update(|view, _, _| view.draft.attachments[0].anchor().unwrap().range().start);
    assert_eq!(start, moved.source.find("目标").unwrap());

    let deleted = document("# 题\n\n改写了。\n");
    panel.update(|view, _, cx| view.document_changed(&deleted, cx));
    panel.update(|view, _, cx| view.update_quote(0, cx));
    panel.send();
    assert!(panel.requests().is_empty());
    panel.update(|view, _, cx| view.keep_quote(0, cx));
    panel.update(|view, _, cx| view.document_changed(&deleted, cx));
    panel.send();
    assert!(panel.requests().remove(0).contains("目标段落。"));
}

#[gpui_kit::test]
fn switching_providers_keeps_the_draft_and_ignores_late_events(cx: &mut TestAppContext) {
    let mut panel = Panel::open(cx);
    let notes = document("# 题\n\n目标段落。\n");
    panel.type_text("问");
    panel.send();
    panel.emit(0, Event::SessionReady);
    panel.emit(0, Event::TextDelta("旧".into()));
    assert_eq!(panel.replies(), ["旧"]);
    assert_eq!(panel.requests().len(), 1);

    panel.quote(&notes, "目标段落。");
    panel.type_text("新问题");
    panel.update(|view, _, cx| view.select_provider(1, cx));
    assert_eq!(panel.update(|view, _, _| view.draft.attachments.len()), 1);
    assert!(panel.requests().is_empty());
    panel.emit(0, Event::TextDelta("迟到".into()));
    assert!(panel.replies().is_empty());
    panel.send();
    assert_eq!(panel.requests().len(), 1);
}

#[gpui_kit::test]
fn a_failed_question_can_be_checked_and_sent_again(cx: &mut TestAppContext) {
    let mut panel = Panel::open(cx);
    let notes = document("# 题\n\n目标段落。\n");
    panel.quote(&notes, "目标段落。");
    panel.type_text("问");
    panel.send();
    let first = panel.requests();
    panel.emit(0, Event::SessionReady);
    panel.emit(0, Event::Disconnected("网络中断".into()));
    panel.update(|view, window, cx| view.edit_again(0, "问", window, cx));
    assert!(panel.requests().is_empty());
    panel.update(|view, _, cx| view.new_conversation(cx));
    panel.send();
    assert_eq!(panel.requests(), first);
}

#[gpui_kit::test]
fn demonstrations_appear_only_in_finished_replies(cx: &mut TestAppContext) {
    const REPLY: &str = "```tenon-ui
{\"version\":1,\"type\":\"stepper\",\"title\":\"One\",        \"items\":[\"a\"],\"steps\":[{\"range\":[0,1],\"values\":{},\"note\":\"一\"},        {\"range\":[1,1],\"values\":{},\"note\":\"二\"}]}
```";
    let mut panel = Panel::open(cx);
    let ask = |panel: &mut Panel| {
        panel.type_text("演示");
        panel.send();
        assert_eq!(panel.requests().len(), 1);
    };
    ask(&mut panel);
    panel.emit(0, Event::SessionReady);
    panel.emit(0, Event::TextDelta(REPLY.into()));
    assert!(panel.cx.debug_bounds("One/next").is_none());
    panel.emit(0, Event::Cancelled);
    assert!(panel.cx.debug_bounds("One/next").is_none());

    ask(&mut panel);
    panel.emit(0, Event::TextDelta(REPLY.into()));
    panel.emit(0, Event::TurnCompleted);
    let next = panel.cx.debug_bounds("One/next").unwrap();
    panel
        .cx
        .simulate_click(next.center(), gpui_kit::Modifiers::default());
    panel.cx.run_until_parked();
    panel.cx.simulate_keystrokes("left right");
    let text = panel.update(|view, _, cx| {
        let view = view.texts.last().unwrap().as_ref().unwrap();
        crate::blocks::expand(view.state.read(cx).rendered_text().as_str())
    });
    assert_eq!(
        text.trim(),
        "One
二"
    );
    assert!(panel.requests().is_empty());
}

#[gpui_kit::test]
fn attaching_the_document_leaves_out_quiz_answers(cx: &mut TestAppContext) {
    let mut panel = Panel::open(cx);
    let notes = document(include_str!("../../../../fixtures/experience/两条规则.md"));
    panel.update(|view, _, cx| {
        view.attach(notes, None, cx);
    });
    panel.cx.run_until_parked();
    panel.update(|view, _, _| {
        // 只引用而没有附带全文时，不复制整篇。
        assert!(!view.draft.attachments[0].has_computed_full_text());
        view.draft.attachments[0].include_document();
    });
    panel.type_text("总结");
    panel.send();
    let request = panel.requests().remove(0);
    assert!(request.contains("## 自测") && request.contains("aab 中至多"));
    assert!(!request.contains("三位全部合法") && !request.contains("\"answer\""));
}
