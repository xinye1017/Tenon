use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use gpui_kit::{
    component::{
        ActiveTheme as _, Disableable as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex, v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use tenon_core::organize::{
    Change, Guidance, Judgment, Outcome, Proposal, Review, Rule, RuleSet,
    classify::{self, Answer, Candidate},
};

use super::{Organizer, action, model::Outgoing, section};

/// 每次最多显示的变化条数；总数始终完整。
const MAX_ROWS: usize = 200;

/// 尚未启用的分类说明。真实核对通过后才能启用。
pub(super) struct GuidanceDraft {
    text: String,
    verified: Option<Guidance>,
}

impl Organizer {
    pub(super) fn propose(&mut self, mut proposal: Proposal) {
        self.guidance = proposal.guidance.take().map(|text| GuidanceDraft {
            text,
            verified: None,
        });
        self.proposal = Some(proposal);
        self.review_updated = false;
        self.refresh_review();
    }

    /// 笔记或归类改变后，更新预览。
    pub(super) fn refresh_review(&mut self) {
        if let Some(proposal) = &self.proposal {
            self.review = Review::new(
                &self.index,
                &self.records,
                self.policy.rules.current(),
                proposal,
                &self.scope,
            );
        }
    }

    fn enable(&mut self, shown: &Review, cx: &mut Context<Self>) {
        self.refresh_review();
        let Some(proposal) = &self.proposal else {
            return;
        };
        // 用户确认的内容必须与当前结果一致。
        if self.review != *shown || !self.review.is_passed() {
            self.review_updated = true;
            return cx.notify();
        }
        if !proposal.is_current(&self.records, self.policy.rules.current(), &self.scope) {
            self.proposal = None;
            return cx.notify();
        }
        self.policy
            .enable_rules(proposal.rules.clone(), &self.records);
        self.proposal = None;
        self.judgments
            .refresh(&self.index, self.policy.rules.current(), &self.scope);
        self.refresh_question();
        self.save_policy(cx);
    }

    fn save_policy(&mut self, cx: &mut Context<Self>) {
        let (store, policy) = (self.store.clone(), self.policy.clone());
        self.save(move || store.save_policy(&policy), cx);
    }

    fn withdraw_rules(&mut self, rules: RuleSet, cx: &mut Context<Self>) {
        let proposal = Proposal::withdraw(
            rules,
            &self.records,
            self.policy.rules.current(),
            &self.scope,
        );
        self.propose(proposal);
        cx.notify();
    }

    pub(super) fn verify_guidance(
        &mut self,
        text: &str,
        provider: &str,
        revisions: &str,
        answers: &BTreeMap<PathBuf, Candidate>,
    ) -> Result<(), String> {
        let mut correct = 0;
        for (path, candidate) in answers {
            if !candidate.is_current(&self.index, &self.scope, path) {
                return Err("等待期间笔记或范围已改变，请重新核对".into());
            }
            let Some(outcome) = self.records.outcome(path) else {
                return Err("等待期间归类已改变，请重新核对".into());
            };
            match (&candidate.answer, outcome) {
                (Answer::Suggest { target, .. }, Outcome::Target(id)) if target == id => {
                    correct += 1;
                }
                (Answer::Abstain, Outcome::Keep) => correct += 1,
                (Answer::Abstain, _) => {}
                (Answer::Suggest { .. } | Answer::Refused, _) => {
                    return Err(format!(
                        "说明未通过核对：{} 与已确认的归类不符",
                        path.display()
                    ));
                }
            }
        }
        if correct == 0 {
            return Err("说明未通过核对：没有一篇得到正确判断".into());
        }
        if let Some(draft) = self.guidance.as_mut().filter(|draft| draft.text == text) {
            draft.verified = Some(Guidance {
                text: text.to_owned(),
                provider: provider.to_owned(),
                checked: revisions.to_owned(),
            });
        }
        Ok(())
    }

    pub(super) fn render_rule(&self, rule: &Rule, cx: &mut Context<Self>) -> AnyElement {
        let id = rule.id.clone();
        let selector = format!("organizer/disable/{id}");
        h_flex()
            .w_full()
            .gap_2()
            .text_sm()
            .child(div().flex_1().min_w_0().child(self.describe(rule)))
            .child(
                Button::new(SharedString::from(selector.clone()))
                    .ghost()
                    .xsmall()
                    .debug_selector(move || selector.clone())
                    .label("停用…")
                    .tooltip("先查看停用后的变化")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let mut rules = this.policy.rules.current().clone();
                        rules.rules.retain(|rule| rule.id != id);
                        this.withdraw_rules(rules, cx);
                    })),
            )
            .into_any_element()
    }

    pub(super) fn render_versions(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let previous = self.policy.rules.previous()?.clone();
        let muted = cx.theme().muted_foreground;
        let withdrawn = self.policy.examples_withdrawn(&self.records);
        Some(
            v_flex()
                .w_full()
                .gap_1()
                .text_sm()
                .text_color(muted)
                .child(
                    h_flex()
                        .gap_2()
                        .child(format!("第 {} 版", self.policy.rules.revision()))
                        .child(
                            action("rollback", "回退到上一版…")
                                .tooltip("先查看回退后的变化")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.withdraw_rules(previous.clone(), cx);
                                })),
                        ),
                )
                .when(withdrawn, |this| {
                    this.child(
                        h_flex()
                            .debug_selector(|| "organizer/examples-changed".into())
                            .gap_2()
                            .child("学习示例已变化，可复核。现行规则没有改变。")
                            .child(action("acknowledge", "忽略").on_click(cx.listener(
                                |this, _, _, cx| {
                                    this.policy.acknowledge(&this.records);
                                    this.save_policy(cx);
                                },
                            ))),
                    )
                })
                .into_any_element(),
        )
    }

    fn judgment_text(&self, judgment: &Judgment) -> String {
        match judgment {
            Judgment::Suggest { target, .. } => self
                .scope
                .target(target)
                .map_or("已移除的目标", |target| target.name.as_str())
                .to_owned(),
            Judgment::Conflict(_) => "冲突，待判断".into(),
            Judgment::Unknown => "待判断".into(),
        }
    }

    pub(super) fn render_proposal(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let proposal = self.proposal.as_ref()?;
        let rules = self.policy.rules.current();
        let line = |text: String| div().text_sm().child(text);
        let unchanged = proposal.rules == *rules;
        let shown = self.review.clone();
        let content = v_flex()
            .debug_selector(|| "organizer/proposal".into())
            .w_full()
            .gap_1()
            .child(section("规则草稿"))
            .when(unchanged && proposal.unresolved.is_empty(), |this| {
                this.child(line("现有规则已能解释全部示例，没有修改。".into()))
            })
            .children(
                proposal
                    .added(rules)
                    .map(|rule| line(format!("新增：{}", self.describe(rule)))),
            )
            .children(
                proposal
                    .removed(rules)
                    .map(|rule| line(format!("移除：{}", self.describe(rule)))),
            )
            .when(!proposal.question.is_empty(), |this| {
                this.child(line(format!("需要您确认：{}", proposal.question)))
            })
            .children(proposal.unresolved.iter().map(|path| {
                line(format!(
                    "未能得出规则：{}，会与其他已确认的归类冲突",
                    path.display()
                ))
            }))
            .when(!unchanged, |this| this.child(self.render_review(cx)))
            .child(
                h_flex()
                    .pt_2()
                    .gap_2()
                    .when(!unchanged, |this| {
                        this.child(
                            action("enable", "启用")
                                .primary()
                                .disabled(!shown.is_passed())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.enable(&shown, cx);
                                })),
                        )
                    })
                    .child(
                        action("discard", "不采用").on_click(cx.listener(|this, _, _, cx| {
                            this.proposal = None;
                            cx.notify();
                        })),
                    ),
            );
        Some(content.into_any_element())
    }

    fn render_review(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let review = &self.review;
        let danger = cx.theme().danger;
        // 冲突与改变去向的条目在前。
        let mut changes: Vec<&Change> = review.changes.iter().collect();
        changes.sort_by_key(|change| (change.before == Judgment::Unknown, change.path.clone()));
        let hidden = changes.len().saturating_sub(MAX_ROWS);
        let rows: Vec<_> = changes
            .into_iter()
            .take(MAX_ROWS)
            .map(|change| {
                let text = format!(
                    "{} → {}",
                    self.judgment_text(&change.before),
                    self.judgment_text(&change.after)
                );
                self.render_change(&change.path, text, cx)
            })
            .collect();
        let regressions: Vec<_> = review
            .regressions
            .iter()
            .take(MAX_ROWS)
            .map(|item| {
                let text = format!(
                    "{}，草稿会改为{}",
                    self.outcome_text(&item.decided),
                    self.judgment_text(&item.judgment)
                );
                self.render_change(&item.path, text, cx)
            })
            .collect();
        v_flex()
            .debug_selector(|| "organizer/review".into())
            .w_full()
            .pt_2()
            .gap_1()
            .child(div().text_sm().child(self.review_summary()))
            .when(self.review_updated, |this| {
                this.child(
                    div()
                        .text_sm()
                        .child("笔记或归类已改变，请核对更新后的结果。"),
                )
            })
            .when(!review.regressions.is_empty(), |this| {
                this.child(div().text_sm().text_color(danger).child(format!(
                    "与 {} 篇已确认的归类冲突，不能启用：",
                    review.regressions.len()
                )))
                .children(regressions)
            })
            .children(review.unverifiable.iter().map(|path| {
                div()
                    .text_sm()
                    .text_color(danger)
                    .child(format!("无法读取已确认的 {}，不能启用", path.display()))
            }))
            .children(rows)
            .children((hidden > 0).then(|| format!("另有 {hidden} 篇")))
    }

    fn review_summary(&self) -> String {
        let review = &self.review;
        let mut parts = Vec::new();
        let mut added: BTreeMap<&str, usize> = BTreeMap::new();
        let (mut moved, mut pending) = (0, 0);
        for change in &review.changes {
            match (change.before.target(), change.after.target()) {
                (None, Some(target)) => *added.entry(target).or_default() += 1,
                (Some(_), Some(_)) => moved += 1,
                (_, None) => pending += 1,
            }
        }
        for (target, count) in added {
            let name = self
                .scope
                .target(target)
                .map_or("未知目标", |target| target.name.as_str());
            parts.push(format!("新增 {count} 篇{name}建议"));
        }
        if moved > 0 {
            parts.push(format!("{moved} 篇改变去向"));
        }
        if pending > 0 {
            parts.push(format!("{pending} 篇需要人工判断"));
        }
        if parts.is_empty() {
            parts.push("待确认的笔记没有变化".into());
        }
        parts.push(match review.checked {
            0 => "尚无已确认的归类可核对".into(),
            count => format!("已确认的 {count} 篇保持原样"),
        });
        format!("{}，不会移动文件。", parts.join("，"))
    }

    fn render_change(&self, path: &Path, text: String, cx: &mut Context<Self>) -> AnyElement {
        let target = path.to_owned();
        let selector = format!("organizer/change/{}", path.display());
        h_flex()
            .w_full()
            .gap_2()
            .text_sm()
            .child(
                Button::new(SharedString::from(selector.clone()))
                    .link()
                    .xsmall()
                    .debug_selector(move || selector.clone())
                    .label(path.display().to_string())
                    .on_click(cx.listener(move |this, _, _, cx| this.open(&target, None, cx))),
            )
            .child(
                div()
                    .min_w_0()
                    .text_color(cx.theme().muted_foreground)
                    .child(text),
            )
            .into_any_element()
    }

    pub(super) fn render_guidance(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let current = &self.policy.guidance.current().text;
        if self.guidance.is_none()
            && current.is_empty()
            && self.policy.guidance.previous().is_none()
        {
            return None;
        }
        let muted = cx.theme().muted_foreground;
        let content = v_flex()
            .w_full()
            .gap_1()
            .child(section("分类说明"))
            .child(
                div()
                    .text_sm()
                    .text_color(muted)
                    .child(if current.is_empty() {
                        "没有使用中的说明".to_owned()
                    } else {
                        current.clone()
                    }),
            )
            .children(self.policy.guidance.previous().cloned().map(|previous| {
                h_flex()
                    .gap_2()
                    .text_sm()
                    .text_color(muted)
                    .child(format!("第 {} 版", self.policy.guidance.revision()))
                    .child(
                        action("rollback-guidance", "回退到上一版说明…")
                            .tooltip("先查看回退后的变化")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.guidance = Some(GuidanceDraft {
                                    text: previous.text.clone(),
                                    verified: Some(previous.clone()),
                                });
                                cx.notify();
                            })),
                    )
            }))
            .children(self.guidance.as_ref().map(|draft| {
                let verified = draft.verified.clone();
                let text = draft.text.clone();
                let (removed, added) = self.policy.guidance.current().changes(&draft.text);
                let checked = match self.records.holdout(&self.index).count() {
                    0 => "没有留出的笔记，只能用学习示例核对，结果不能说明对新笔记的效果。确认归类时取消“同时作为学习示例”，即可留出。".to_owned(),
                    count => format!("用 {} 篇从未用于学习的笔记核对。启用后不会改变已确认的归类。", count.min(classify::MAX_ITEMS)),
                };
                v_flex()
                    .debug_selector(|| "organizer/guidance".into())
                    .w_full()
                    .gap_1()
                    .text_sm()
                    .child(if text.is_empty() {
                        "草稿：不使用说明".to_owned()
                    } else {
                        format!("草稿：{text}")
                    })
                    .children(removed.into_iter().map(|text| {
                        div()
                            .text_color(cx.theme().danger)
                            .child(format!("移除：{text}"))
                    }))
                    .children(added.into_iter().map(|text| {
                        div()
                            .text_color(cx.theme().success)
                            .child(format!("新增：{text}"))
                    }))
                    .child(div().text_color(muted).child(checked))
                    .child(
                        h_flex()
                            .gap_2()
                            .map(|this| match verified {
                                Some(guidance) => this.child(
                                    action("enable-guidance", "启用说明").primary().on_click(
                                        cx.listener(move |this, _, _, cx| {
                                            this.policy.guidance.enable(guidance.clone());
                                            this.guidance = None;
                                            // 按旧说明得到的回答不再适用。
                                            this.candidates.clear();
                                            this.save_policy(cx);
                                        }),
                                    ),
                                ),
                                None => this.child(
                                    action(
                                        "verify-guidance",
                                        format!("请 {} 核对…", self.provider_name(cx)),
                                    )
                                    .tooltip("用已确认的笔记核对，通过后才能启用")
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            let mut paths: Vec<_> =
                                                this.records.holdout(&this.index).collect();
                                            if paths.is_empty() {
                                                paths.extend(
                                                    this.records.decisions.keys().map(PathBuf::as_path),
                                                );
                                            }
                                            paths.truncate(classify::MAX_ITEMS);
                                            let request = classify::Request::new(
                                                &this.index,
                                                &this.scope,
                                                &this.recall(),
                                                &text,
                                                paths,
                                            );
                                            this.prepare_request(
                                                Outgoing::Verify(request, text.clone()),
                                                cx,
                                            );
                                        },
                                    )),
                                ),
                            })
                            .child(action("discard-guidance", "不采用").on_click(cx.listener(
                                |this, _, _, cx| {
                                    this.guidance = None;
                                    cx.notify();
                                },
                            ))),
                    )
            }));
        Some(content.into_any_element())
    }
}
