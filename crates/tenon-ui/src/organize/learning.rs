use std::path::{Path, PathBuf};

use gpui_kit::{
    component::{
        ActiveTheme as _, Disableable as _, IconName, Sizable as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        h_flex,
        input::Input,
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use tenon_core::organize::{Example, Outcome, Proposal, Question, Rule, refine};

use crate::surface::{Tone, badge, card, hairline_v, section_heading};

use super::{Organizer, action, model::Outgoing};

/// 整理页顶部的一条提问。
#[derive(Default)]
pub(super) enum Prompt {
    /// 尚未选出问题，或没有值得询问的笔记。
    #[default]
    Empty,
    Ask(Question),
    /// 已归类，可以另外允许用于学习。
    Answered(PathBuf),
    Skipped,
    Closed,
}

impl Organizer {
    /// 索引改变后重新选题；不打断已经回答或结束的状态。
    pub(super) fn refresh_question(&mut self) {
        if matches!(self.prompt, Prompt::Empty | Prompt::Ask(_)) {
            self.next_question();
        }
    }

    fn next_question(&mut self) {
        self.prompt = self
            .round
            .next(&self.index, &self.records, &self.judgments, &self.suspected)
            .map_or(Prompt::Empty, Prompt::Ask);
    }

    /// 无论从提问还是列表中归类，都算回答了这一题。
    pub(super) fn answer_question(&mut self, path: &Path) {
        if let Prompt::Ask(question) = &self.prompt
            && question.path == path
        {
            self.round.finish(question);
            self.prompt = Prompt::Answered(path.to_owned());
        }
    }

    fn skip_question(&mut self, next: Prompt, cx: &mut Context<Self>) {
        if let Prompt::Ask(question) = &self.prompt {
            if let Some(note) = self.index.notes.get(&question.path) {
                let judgment = self.judgments.get(&question.path);
                self.records.skip(&question.path, note, judgment);
            }
            self.round.finish(question);
        }
        self.prompt = next;
        self.save_records(cx);
    }

    pub(super) fn learn(&mut self, path: &Path, reason: &str, cx: &mut Context<Self>) {
        if self.records.learn(&self.index, path, reason) {
            self.examples_changed(cx);
        }
    }

    fn learn_with_reason(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let reason = self.reason.read(cx).value();
        self.learn(path, &reason, cx);
        self.reason
            .update(cx, |input, cx| input.set_value("", window, cx));
    }

    fn render_reason(&self) -> impl IntoElement + use<> {
        div()
            .debug_selector(|| "organizer/reason".into())
            .flex_1()
            .max_w(px(320.))
            .child(Input::new(&self.reason).small())
    }

    pub(super) fn examples_changed(&mut self, cx: &mut Context<Self>) {
        // 旧示例不能再留在草稿或待发送的内容里。
        if self.proposal.as_ref().is_some_and(|proposal| {
            !proposal.is_current(&self.records, self.policy.rules.current(), &self.scope)
        }) {
            self.proposal = None;
        }
        self.guidance = None;
        self.refresh_review();
        if matches!(
            self.request,
            Some(Outgoing::Refine(_) | Outgoing::Verify(..))
        ) {
            self.request = None;
            self.asking = None;
        }
        self.drafting = Task::ready(());
        self.save_records(cx);
    }

    fn draft(&mut self, cx: &mut Context<Self>) {
        let (index, records) = (self.index.clone(), self.records.clone());
        let (rules, scope) = (self.policy.rules.current().clone(), self.scope.clone());
        let draft =
            cx.background_spawn(async move { Proposal::draft(&index, &records, &rules, &scope) });
        self.drafting = cx.spawn(async move |this, cx| {
            let draft = draft.await;
            let _ = this.update(cx, |this, cx| {
                if draft.is_current(&this.records, this.policy.rules.current(), &this.scope) {
                    this.propose(draft);
                }
                cx.notify();
            });
        });
    }

    pub(super) fn render_question(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let primary_border = theme.primary.opacity(0.32);
        let primary_bg = theme.primary.opacity(0.05);
        let divider_color = theme.border.opacity(0.6);
        let card = v_flex()
            .debug_selector(|| "organizer/question".into())
            .w_full()
            .gap_1p5()
            .mt_1()
            .px_3()
            .py_2()
            .border_1()
            .border_color(primary_border)
            .bg(primary_bg)
            .rounded(px(8.));
        let more = |cx: &mut Context<Self>| {
            action("next-question", "再看一篇")
                .outline()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.next_question();
                    cx.notify();
                }))
        };
        let close = |cx: &mut Context<Self>| {
            action("close-question", "结束")
                .on_click(cx.listener(|this, _, _, cx| this.skip_question(Prompt::Closed, cx)))
        };
        let card = match &self.prompt {
            Prompt::Empty | Prompt::Closed => return None,
            Prompt::Ask(question) => {
                let note = self.index.notes.get(&question.path)?;
                let title = note.headings.first().map_or_else(
                    || question.path.display().to_string(),
                    |heading| heading.text.clone(),
                );
                let hint = match (&question.shared, question.related.len()) {
                    (_, 0) => String::new(),
                    (Some(shared), count) => format!("另有 {count} 篇也提到“{shared}”"),
                    (None, count) => format!("另有 {count} 篇可能相关"),
                };
                let range = note.headings.first().map(|heading| heading.range.clone());
                let path = question.path.clone();
                let choices = self
                    .scope
                    .targets
                    .iter()
                    .map(|target| (target.name.clone(), Outcome::Target(target.id.clone())))
                    .chain([("保留原处".to_owned(), Outcome::Keep)])
                    .map(|(name, outcome)| {
                        let path = path.clone();
                        let selector = format!("organizer/answer/{name}");
                        Button::new(SharedString::from(selector.clone()))
                            .outline()
                            .small()
                            .debug_selector(move || selector.clone())
                            .label(name)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.confirm(&path, outcome.clone(), cx);
                                if this.learning {
                                    this.learn_with_reason(&path, window, cx);
                                }
                            }))
                    });
                let choices: Vec<_> = choices.collect();
                card.child(
                    h_flex()
                        .w_full()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(badge("主动学习", Tone::Primary, cx))
                        .child(
                            div()
                                .min_w_0()
                                .font_weight(FontWeight::MEDIUM)
                                .child(format!("“{title}”应该归到哪里？")),
                        )
                        .child(
                            action("question-source", "看原文")
                                .link()
                                .xsmall()
                                .icon(IconName::FileText)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.open(&path, range.clone(), cx);
                                })),
                        ),
                )
                .when(!hint.is_empty(), |this| {
                    this.child(div().text_sm().text_color(muted).child(hint))
                })
                .child(
                    h_flex()
                        .w_full()
                        .flex_wrap()
                        .items_center()
                        .gap_1p5()
                        .children(choices)
                        .child(hairline_v(cx))
                        .child(action("skip-question", "稍后").on_click(
                            cx.listener(|this, _, _, cx| this.skip_question(Prompt::Skipped, cx)),
                        ))
                        .child(close(cx)),
                )
                .child(
                    h_flex()
                        .w_full()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .pt_1p5()
                        .border_t_1()
                        .border_color(divider_color)
                        .child(
                            div()
                                .debug_selector(|| "organizer/also-learn".into())
                                .child(
                                    Checkbox::new("also-learn")
                                        .small()
                                        .label("同时作为学习示例")
                                        .checked(self.learning)
                                        .on_click(cx.listener(|this, checked: &bool, _, cx| {
                                            this.learning = *checked;
                                            cx.notify();
                                        })),
                                ),
                        )
                        .when(self.learning, |this| this.child(self.render_reason())),
                )
            }
            Prompt::Answered(path) => {
                let outcome = self.records.outcome(path)?;
                let learned = self.records.is_example(path);
                let path = path.clone();
                card.child(
                    h_flex()
                        .items_center()
                        .gap_2()
                        .child(badge("已记录", Tone::Success, cx))
                        .child(
                            div()
                                .font_weight(FontWeight::MEDIUM)
                                .child(self.outcome_text(outcome)),
                        )
                        .when(learned, |this| {
                            this.child(badge("已加入示例", Tone::Primary, cx))
                        }),
                )
                .when(!learned, |this| {
                    this.child(
                        h_flex().w_full().gap_2().child(self.render_reason()).child(
                            action("learn", "用于学习")
                                .outline()
                                .tooltip("把文件名、标题与标签保存为示例，用来改进规则")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.learn_with_reason(&path, window, cx);
                                })),
                        ),
                    )
                })
                .child(
                    h_flex()
                        .gap_2()
                        .when(!self.round.is_finished(), |this| this.child(more(cx)))
                        .child(close(cx)),
                )
            }
            Prompt::Skipped => card
                .child(
                    h_flex()
                        .items_center()
                        .gap_2()
                        .child(badge("已跳过", Tone::Neutral, cx))
                        .child(
                            div()
                                .text_sm()
                                .text_color(muted)
                                .child("内容不变时不再询问"),
                        ),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .when(!self.round.is_finished(), |this| this.child(more(cx)))
                        .child(close(cx)),
                ),
        };
        Some(card.into_any_element())
    }

    pub(super) fn render_rules(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let divider_color = theme.border.opacity(0.6);
        let note = |text: &'static str| div().text_sm().text_color(muted).py_1().child(text);
        let rules = &self.policy.rules.current().rules;
        let examples = &self.records.examples;
        let refine = format!("请 {} 提炼…", self.provider_name(cx));
        let outgoing = matches!(
            self.request,
            Some(Outgoing::Refine(_) | Outgoing::Verify(..))
        );
        v_flex()
            .w_full()
            .gap_2()
            .child(section_heading(
                "使用中的规则",
                Some(rules.len()),
                Tone::Primary,
                cx,
            ))
            .child(
                card(cx)
                    .w_full()
                    .p_3()
                    .gap_1p5()
                    .when(rules.is_empty(), |this| {
                        this.child(note(
                            "还没有规则。归类几篇笔记并选择“用于学习”，再生成草稿。",
                        ))
                    })
                    .children(rules.iter().map(|rule| self.render_rule(rule, cx)))
                    .children(self.render_versions(cx)),
            )
            .child(section_heading(
                "学习示例",
                Some(examples.len()),
                Tone::Neutral,
                cx,
            ))
            .child(
                card(cx)
                    .w_full()
                    .p_3()
                    .gap_1p5()
                    .when(examples.is_empty(), |this| {
                        this.child(note("在“笔记”中归类后，选择“用于学习”。"))
                    })
                    .children(
                        examples
                            .iter()
                            .map(|example| self.render_example(example, cx)),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .flex_wrap()
                            .pt_2()
                            .gap_2()
                            .border_t_1()
                            .border_color(divider_color)
                            .child(
                                action("draft", "在本机生成草稿")
                                    .outline()
                                    .disabled(examples.is_empty())
                                    .on_click(cx.listener(|this, _, _, cx| this.draft(cx))),
                            )
                            .child(
                                action("refine", refine)
                                    .outline()
                                    .icon(IconName::Bot)
                                    .disabled(examples.is_empty() || outgoing)
                                    .tooltip("先核对要发送的内容")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let request = refine::Request::new(
                                            &this.records,
                                            this.policy.rules.current(),
                                            &this.policy.guidance.current().text,
                                            &this.scope,
                                        );
                                        this.prepare_request(Outgoing::Refine(request), cx);
                                    })),
                            ),
                    ),
            )
            .when(outgoing, |this| this.children(self.render_request(cx)))
            .children(self.render_proposal(cx))
            .children(self.render_guidance(cx))
            .child(self.render_metrics(cx))
    }

    pub(super) fn describe(&self, rule: &Rule) -> String {
        let target = self.scope.target(&rule.target);
        rule.describe(target.map_or("已移除的目标", |target| target.name.as_str()))
    }

    fn render_example(&self, example: &Example, cx: &mut Context<Self>) -> AnyElement {
        let snippets: Vec<_> = example
            .snippets
            .iter()
            .map(|(field, text)| format!("{}“{text}”", field.name()))
            .collect();
        let mut detail = snippets.join("，");
        if !example.reason.is_empty() {
            detail += &format!("。理由：{}", example.reason);
        }
        let path = example.path.clone();
        let selector = format!("organizer/forget/{}", path.display());
        let theme = cx.theme();
        let border = theme.border.opacity(0.6);
        let muted = theme.muted_foreground;
        h_flex()
            .w_full()
            .items_start()
            .gap_2()
            .py_2()
            .border_b_1()
            .border_color(border)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .text_sm()
                    .child(h_flex().items_center().gap_2().child(badge(
                        self.outcome_text(&example.outcome),
                        Tone::Neutral,
                        cx,
                    )))
                    .child(div().text_color(muted).child(detail)),
            )
            .child(
                Button::new(SharedString::from(selector.clone()))
                    .ghost()
                    .xsmall()
                    .debug_selector(move || selector.clone())
                    .label("移除示例")
                    .tooltip("只移除示例，归类保持不变")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.records.forget_example(&path);
                        this.examples_changed(cx);
                    })),
            )
            .into_any_element()
    }
}
