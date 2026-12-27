use gpui_kit::{
    component::{
        ActiveTheme as _, Disableable as _, button::ButtonVariants as _, h_flex, radio::Radio,
        v_flex,
    },
    *,
};
use tenon_core::interactive::Quiz;

use super::{
    Progress,
    frame::{Content, Handle},
};
use crate::surface::{self, Tone};

pub(super) fn render(quiz: &Quiz, progress: Progress, handle: &Handle, cx: &App) -> Content {
    let theme = cx.theme();
    let submitted = progress.submitted();
    let options = quiz.options.iter().enumerate().map(|(index, option)| {
        let (choose, title) = (handle.clone(), quiz.title.clone());
        let chosen = progress.chosen == Some(index);
        let (bg, border, badge) = match submitted {
            Some(_) if index == quiz.answer => (
                theme.success.opacity(0.08),
                theme.success.opacity(0.5),
                Some(surface::badge("正确答案", Tone::Success, cx)),
            ),
            Some(picked) if index == picked => (
                theme.danger.opacity(0.08),
                theme.danger.opacity(0.45),
                Some(surface::badge("你的选择", Tone::Danger, cx)),
            ),
            Some(_) => (theme.background, theme.border, None),
            None if chosen => (theme.selection, theme.primary, None),
            None => (theme.background, theme.border, None),
        };
        h_flex()
            .w_full()
            .px_3()
            .py_2()
            .items_center()
            .gap(px(8.))
            .rounded(px(4.))
            .border_1()
            .border_color(border)
            .bg(bg)
            .child(
                div()
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(if chosen {
                        theme.primary
                    } else {
                        theme.muted_foreground
                    })
                    .child(format!("{:02}", index + 1)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .debug_selector(move || format!("{title}/option-{index}"))
                    .child(
                        Radio::new(("option", index))
                            .label(option.text.clone())
                            // 整组由外框获得焦点，用方向键选择。
                            .tab_stop(false)
                            .checked(chosen)
                            .disabled(submitted.is_some())
                            .on_change(move |_, window, cx| {
                                choose.update(|progress| progress.choose(index), window, cx);
                            }),
                    ),
            )
            .children(badge)
    });

    let mut body = vec![
        div()
            .w_full()
            .min_w_0()
            .text_size(px(15.))
            .line_height(px(24.))
            .font_weight(FontWeight::MEDIUM)
            .child(quiz.question.clone())
            .into_any_element(),
        v_flex()
            .w_full()
            .gap_2()
            .children(options)
            .into_any_element(),
    ];
    if let Some(chosen) = submitted {
        let correct = chosen == quiz.answer;
        let accent = if correct {
            theme.success
        } else {
            theme.warning
        };
        body.push(
            v_flex()
                .w_full()
                .gap_1()
                .p_3()
                .rounded(px(4.))
                .border_l_4()
                .border_color(accent)
                .bg(accent.opacity(0.08))
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(accent)
                        .child(if correct {
                            "回答正确"
                        } else {
                            "回答不正确"
                        }),
                )
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .text_sm()
                        .child(quiz.options[chosen].feedback.clone()),
                )
                .into_any_element(),
        );
    }
    let target = handle.clone();
    let button = if submitted.is_some() {
        handle
            .button("retry")
            .outline()
            .label("再试一次")
            .on_click(move |_, window, cx| {
                target.update(|progress| *progress = Progress::default(), window, cx);
            })
    } else {
        handle
            .button("submit")
            .primary()
            .label("提交")
            .disabled(progress.chosen.is_none())
            .on_click(move |_, window, cx| {
                target.update(Progress::submit, window, cx);
            })
    };
    Content {
        status: Some(
            match (submitted, progress.chosen) {
                (Some(index), _) if index == quiz.answer => "回答正确",
                (Some(_), _) => "查看解析",
                (None, Some(_)) => "已选择，尚未提交",
                (None, None) => "请选择一项",
            }
            .into(),
        ),
        body,
        controls: vec![button.into_any_element()],
    }
}
