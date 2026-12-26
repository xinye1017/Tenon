use std::path::{Path, PathBuf};

use gpui_kit::{
    component::{
        ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex, v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use tenon_ai::task;
use tenon_core::organize::{Recall, classify, refine};

use crate::surface::{Tone, badge, soft_card};

use super::{Organizer, action};

/// 等待用户核对的模型请求。
#[derive(Clone)]
pub(super) enum Outgoing {
    Classify(classify::Request),
    Refine(refine::Request),
    /// 用已确认的笔记核对新的分类说明。
    Verify(classify::Request, String),
}

impl Outgoing {
    fn instructions(&self) -> &'static str {
        match self {
            Self::Classify(_) | Self::Verify(..) => classify::INSTRUCTIONS,
            Self::Refine(_) => refine::INSTRUCTIONS,
        }
    }

    fn prompt(&self) -> String {
        match self {
            Self::Classify(request) | Self::Verify(request, _) => request.prompt(),
            Self::Refine(request) => request.prompt(),
        }
    }

    /// 发送内容的一句话说明。
    fn summary(&self) -> String {
        let size = (self.instructions().len() + self.prompt().len()) as f64 / 1024.;
        let content = match self {
            Self::Classify(_) => format!("{} 篇待整理笔记的文件名、标题与标签", self.paths().len()),
            Self::Refine(_) => format!("{} 条学习示例与使用中的规则", self.paths().len()),
            Self::Verify(..) => format!(
                "{} 篇核对笔记的文件名、标题、标签及新说明，不含正确归类",
                self.paths().len()
            ),
        };
        let narrowed = match self {
            Self::Classify(request) | Self::Verify(request, _) => {
                let (offered, all) = request.candidates();
                (offered < all).then(|| format!("，以及从 {all} 个目标中选出的 {offered} 个候选"))
            }
            Self::Refine(_) => None,
        }
        .unwrap_or_default();
        format!("{content}{narrowed}（共 {size:.1} KiB，不含路径和正文）")
    }

    fn check(&self) -> Result<(), String> {
        match self {
            Self::Classify(request) | Self::Verify(request, _) => request.check(),
            Self::Refine(request) => request.check(),
        }
    }

    fn paths(&self) -> Vec<PathBuf> {
        match self {
            Self::Classify(request) | Self::Verify(request, _) => {
                request.paths().map(Path::to_owned).collect()
            }
            Self::Refine(request) => request.paths().map(Path::to_owned).collect(),
        }
    }

    fn remove(&mut self, path: &Path) {
        match self {
            Self::Classify(request) | Self::Verify(request, _) => request.remove(path),
            Self::Refine(request) => request.remove(path),
        }
    }
}

impl Organizer {
    pub(super) fn recall(&self) -> Recall<'_> {
        Recall::new(&self.scope, self.policy.rules.current(), &self.records)
    }

    pub(super) fn provider_name(&self, cx: &App) -> &'static str {
        self.assistant
            .read(cx)
            .provider()
            .map_or("模型", |provider| provider.name())
    }

    /// 只生成预览，用户核对后才发送。
    pub(super) fn prepare_request(&mut self, request: Outgoing, cx: &mut Context<Self>) {
        self.request_error = None;
        self.asking = None;
        self.raw_shown = false;
        self.request = Some(request);
        cx.notify();
    }

    fn send_request(&mut self, cx: &mut Context<Self>) {
        let Some(request) = self.request.clone() else {
            return;
        };
        let current = match &request {
            Outgoing::Classify(req) => {
                req.is_current(&self.index, &self.scope)
                    && req.paths().all(|path| self.records.outcome(path).is_none())
            }
            Outgoing::Verify(req, text) => {
                let fresh = classify::Request::verification(
                    &self.index,
                    &self.scope,
                    &self.recall(),
                    text,
                    &self.records,
                );
                req.is_current(&self.index, &self.scope)
                    && req
                        .paths()
                        .all(|path| fresh.paths().any(|current| current == path))
            }
            Outgoing::Refine(req) => {
                req.is_current(&self.records, self.policy.rules.current(), &self.scope)
            }
        };
        if !current || request.check().is_err() {
            self.request_error = Some("范围、示例或笔记已变化，请取消并重新预览。".into());
            return cx.notify();
        }
        let Some(provider) = self.assistant.read(cx).provider().cloned() else {
            return;
        };
        self.request_error = None;
        let name = provider.name();
        let data_directory = self.data_directory.clone();
        let reply = cx.background_spawn({
            let (instructions, prompt) = (request.instructions(), request.prompt());
            async move { task::run(&*provider, &data_directory, instructions, prompt).await }
        });
        self.asking = Some(cx.spawn(async move |this, cx| {
            let reply = reply.await;
            let _ = this.update(cx, |this, cx| {
                this.asking = None;
                match reply.and_then(|reply| this.apply_reply(&request, name, &reply)) {
                    Ok(()) => this.request = None,
                    Err(message) => this.request_error = Some(message.into()),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn apply_reply(
        &mut self,
        request: &Outgoing,
        provider: &str,
        reply: &str,
    ) -> Result<(), String> {
        match request {
            Outgoing::Classify(request) => {
                for (path, candidate) in request.parse(reply)? {
                    // 等待期间笔记或范围已改变，回答不再适用。
                    if candidate.is_current(&self.index, &self.scope, &path) {
                        self.candidates.insert(path, candidate);
                    }
                }
            }
            Outgoing::Refine(request) => {
                let proposal = request.parse(reply)?;
                if !proposal.is_current(&self.records, self.policy.rules.current(), &self.scope) {
                    return Err("等待期间示例、规则或范围已改变，请重新提炼".into());
                }
                self.propose(proposal);
            }
            Outgoing::Verify(request, text) => {
                let answers = request.parse(reply)?;
                self.verify_guidance(text, provider, &request.revisions(), &answers)?;
            }
        }
        Ok(())
    }

    /// 待判断一组下的入口；发送前显示全部内容。
    pub(super) fn render_model_entry(
        &self,
        waiting: &[&PathBuf],
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if matches!(self.request, Some(Outgoing::Classify(_))) {
            return None;
        }
        let paths: Vec<_> = waiting
            .iter()
            .filter(|path| !self.candidates.contains_key(**path))
            .take(classify::MAX_ITEMS)
            .map(|path| (*path).clone())
            .collect();
        (!paths.is_empty()).then(|| {
            let label = format!("请 {} 判断 {} 篇…", self.provider_name(cx), paths.len());
            h_flex()
                .py_0p5()
                .child(
                    action("ask-model", label)
                        .outline()
                        .icon(IconName::Bot)
                        .tooltip("先核对要发送的内容")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let paths = paths.iter().map(PathBuf::as_path);
                            let request = classify::Request::new(
                                &this.index,
                                &this.scope,
                                &this.recall(),
                                &this.policy.guidance.current().text,
                                paths,
                            );
                            this.prepare_request(Outgoing::Classify(request), cx);
                        })),
                )
                .into_any_element()
        })
    }

    pub(super) fn render_request(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let request = self.request.as_ref()?;
        let name = self.provider_name(cx);
        let asking = self.asking.is_some();
        let problem = request.check().err();
        let rows: Vec<_> = request
            .paths()
            .iter()
            .map(|path| self.render_item(path, asking, cx))
            .collect();
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let danger = theme.danger;
        let warning = theme.warning;
        let border = theme.border;
        let bg = theme.background;
        let mono = theme.mono_font_family.clone();
        Some(
            soft_card(cx)
                .debug_selector(|| "organizer/request".into())
                .w_full()
                .p_3p5()
                .gap_2p5()
                .my_1()
                .child(
                    h_flex()
                        .w_full()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(badge("发送前核对", Tone::Warning, cx))
                        .child(
                            div()
                                .min_w_0()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_sm()
                                .child(format!("即将发送给 {name}：{}", request.summary())),
                        ),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child("模型没有文件与命令工具，结果仅供参考。"),
                )
                .children(problem.clone().map(|text| {
                    h_flex()
                        .items_center()
                        .gap_2()
                        .px_2p5()
                        .py_1p5()
                        .rounded(px(6.))
                        .bg(warning.opacity(0.10))
                        .border_1()
                        .border_color(warning.opacity(0.35))
                        .text_sm()
                        .child(
                            Icon::new(IconName::TriangleAlert)
                                .xsmall()
                                .flex_none()
                                .text_color(warning),
                        )
                        .child(text)
                }))
                .children(self.request_error.clone().map(|text| {
                    h_flex()
                        .items_center()
                        .gap_2()
                        .px_2p5()
                        .py_1p5()
                        .rounded(px(6.))
                        .bg(danger.opacity(0.08))
                        .border_1()
                        .border_color(danger.opacity(0.35))
                        .text_sm()
                        .text_color(danger)
                        .child(text)
                }))
                .child(
                    h_flex()
                        .gap_2()
                        .child(
                            action(
                                "send-request",
                                if asking {
                                    "正在等待回答"
                                } else {
                                    "发送"
                                },
                            )
                            .primary()
                            .disabled(asking || problem.is_some())
                            .on_click(cx.listener(|this, _, _, cx| this.send_request(cx))),
                        )
                        .child(
                            action("cancel-request", "取消")
                                .outline()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.asking = None;
                                    this.request = None;
                                    this.request_error = None;
                                    cx.notify();
                                })),
                        ),
                )
                .when(!rows.is_empty(), |this| {
                    this.child(
                        v_flex()
                            .w_full()
                            .px_2p5()
                            .py_1()
                            .rounded(px(6.))
                            .border_1()
                            .border_color(border)
                            .bg(bg)
                            .children(rows),
                    )
                })
                .child(
                    h_flex().child(
                        action("request-raw", "查看发送给模型的原始指令与数据")
                            .xsmall()
                            .icon(if self.raw_shown {
                                IconName::ChevronDown
                            } else {
                                IconName::ChevronRight
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.raw_shown = !this.raw_shown;
                                cx.notify();
                            })),
                    ),
                )
                .when(self.raw_shown, |this| {
                    this.child(
                        div()
                            .id("request-text")
                            .debug_selector(|| "organizer/request-text".into())
                            .w_full()
                            .max_h(px(240.))
                            .overflow_y_scroll()
                            .p_2p5()
                            .rounded(px(6.))
                            .border_1()
                            .border_color(border)
                            .bg(bg)
                            .text_xs()
                            .font_family(mono)
                            .child(format!(
                                "{}\n\n{}",
                                request.instructions(),
                                request.prompt()
                            )),
                    )
                })
                .into_any_element(),
        )
    }

    fn render_item(&self, path: &Path, asking: bool, cx: &mut Context<Self>) -> AnyElement {
        let text = path.display().to_string();
        let path = path.to_owned();
        let border = cx.theme().border.opacity(0.5);
        h_flex()
            .w_full()
            .items_center()
            .gap_2()
            .py_1()
            .border_b_1()
            .border_color(border)
            .text_sm()
            .child(div().flex_1().min_w_0().truncate().child(text.clone()))
            .when(!asking, |this| {
                this.child(
                    Button::new(SharedString::from(format!("omit-{text}")))
                        .ghost()
                        .xsmall()
                        .label("不发送")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(request) = &mut this.request {
                                request.remove(&path);
                                cx.notify();
                            }
                        })),
                )
            })
            .into_any_element()
    }
}
