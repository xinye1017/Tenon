use std::path::{Path, PathBuf};

use gpui_kit::{
    component::{
        ActiveTheme as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex, v_flex,
    },
    *,
};
use tenon_core::organize::{Outcome, SuspectedRename};

use super::{Organizer, action, section};

/// 每组最多显示的行数；筛选请使用集合。
const MAX_ROWS: usize = 200;

impl Organizer {
    pub(super) fn render_notes(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let (confirmed, waiting): (Vec<_>, Vec<_>) = self
            .index
            .notes
            .keys()
            .partition(|path| self.records.outcome(path).is_some());
        let suspected = self.records.suspected_renames(&self.workspace, &self.index);
        let lost: Vec<_> = self
            .records
            .lost(&self.index)
            .filter(|path| suspected.iter().all(|item| item.from != *path))
            .map(Path::to_owned)
            .collect();
        let mut content = v_flex().w_full().gap_1().child(self.render_progress(cx));
        // 扫描未完成时，尚未读到的笔记不能算作丢失。
        if self.progress.is_none() {
            if !suspected.is_empty() {
                content = content
                    .child(section("疑似重命名"))
                    .children(suspected.iter().map(|item| self.render_suspected(item, cx)));
            }
            if !lost.is_empty() {
                content = content
                    .child(section(format!("来源失效 {}", lost.len())))
                    .children(lost.into_iter().map(|path| self.render_lost(path, cx)));
            }
        }
        for (title, paths) in [("待判断", waiting), ("已确认", confirmed)] {
            let hidden = paths.len().saturating_sub(MAX_ROWS);
            content = content
                .child(section(format!("{title} {}", paths.len())))
                .children(
                    paths
                        .into_iter()
                        .take(MAX_ROWS)
                        .map(|path| self.render_note(path, cx)),
                )
                .children((hidden > 0).then(|| format!("另有 {hidden} 篇，可用集合筛选")));
        }
        content
    }

    pub(super) fn render_note(&self, path: &Path, cx: &mut Context<Self>) -> AnyElement {
        let text = path.display().to_string();
        let button = |name: &str, label: String| {
            let selector = format!("organizer/{name}/{text}");
            Button::new(SharedString::from(format!("{name}-{text}")))
                .ghost()
                .xsmall()
                .debug_selector(move || selector.clone())
                .label(label)
        };
        let decide = |name: &str, label: String, outcome: Outcome, cx: &mut Context<Self>| {
            let path = path.to_owned();
            button(name, label).on_click(cx.listener(move |this, _, _, cx| {
                this.confirm(&path, outcome.clone(), cx);
            }))
        };
        let actions: Vec<AnyElement> = match self.records.outcome(path) {
            Some(outcome) => {
                let path = path.to_owned();
                vec![
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(self.outcome_text(outcome))
                        .into_any_element(),
                    button("withdraw", "撤回".into())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.records.withdraw(&path);
                            this.save_records(cx);
                        }))
                        .into_any_element(),
                ]
            }
            None => {
                let targets = self.scope.targets.iter().map(|target| {
                    let outcome = Outcome::Target(target.id.clone());
                    (target.name.as_str(), target.name.clone(), outcome)
                });
                targets
                    .chain([("keep", "保留原处".to_owned(), Outcome::Keep)])
                    .map(|(name, label, outcome)| {
                        decide(name, label, outcome, cx).into_any_element()
                    })
                    .collect()
            }
        };
        let heading = self
            .index
            .notes
            .get(path)
            .and_then(|note| note.headings.first())
            .cloned();
        let target = path.to_owned();
        let range = heading.as_ref().map(|heading| heading.range.clone());
        h_flex()
            .w_full()
            .gap_2()
            .py_1()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div().flex().child(
                            button(
                                "open",
                                heading.map_or_else(|| text.clone(), |heading| heading.text),
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.open(&target, range.clone(), cx);
                                },
                            )),
                        ),
                    )
                    .child(
                        div()
                            .px_2()
                            .text_xs()
                            .truncate()
                            .text_color(cx.theme().muted_foreground)
                            .child(format!("当前位置 {text}")),
                    ),
            )
            .child(h_flex().flex_none().gap_1().children(actions))
            .into_any_element()
    }

    fn render_suspected(&self, item: &SuspectedRename, cx: &mut Context<Self>) -> AnyElement {
        let single = item.to.len() == 1;
        let candidates = item.to.iter().enumerate().map(|(index, to)| {
            let (item, to) = (item.clone(), to.clone());
            h_flex()
                .gap_2()
                .text_sm()
                .child(format!("→ {}", to.display()))
                .child(
                    Button::new(SharedString::from(format!(
                        "link-{}-{index}",
                        item.from.display()
                    )))
                    .xsmall()
                    .label("关联")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.records.link(&item, &to);
                        this.save_records(cx);
                    })),
                )
        });
        let separate = item.clone();
        v_flex()
            .w_full()
            .gap_1()
            .py_1()
            .child(format!("{} 已不在原处", item.from.display()))
            .children((!single).then_some("有多份内容相同的笔记，请核对后选择"))
            .children(candidates)
            .child(
                h_flex().child(action("separate", "独立保留").on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.records.keep_separate(separate.clone());
                        this.save_records(cx);
                    },
                ))),
            )
            .into_any_element()
    }

    fn render_lost(&self, path: PathBuf, cx: &mut Context<Self>) -> AnyElement {
        let text = path.display().to_string();
        h_flex()
            .w_full()
            .gap_2()
            .text_sm()
            .child(div().flex_1().min_w_0().child(text.clone()))
            .child(
                Button::new(SharedString::from(format!("forget-{text}")))
                    .ghost()
                    .xsmall()
                    .label("删除记录")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.records.withdraw(&path);
                        this.save_records(cx);
                    })),
            )
            .into_any_element()
    }
}
