use gpui_kit::{
    component::{
        ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, h_flex, radio::Radio,
        v_flex,
    },
    *,
};
use tenon_core::interactive::Quiz;

use super::{
    Progress,
    frame::{Content, Handle},
};

pub(super) fn render(quiz: &Quiz, progress: Progress, handle: &Handle, cx: &App) -> Content {
    let theme = cx.theme();
    let submitted = progress.submitted();
    let mark = |icon: IconName, label: &'static str| {
        h_flex()
            .flex_none()
            .gap_1()
            .text_sm()
            .child(Icon::new(icon).small())
            .child(label)
    };
    let options = quiz.options.iter().enumerate().map(|(index, option)| {
        let (choose, title) = (handle.clone(), quiz.title.clone());
        h_flex()
            .w_full()
            .items_start()
            .gap_3()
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
                            .checked(progress.chosen == Some(index))
                            .disabled(submitted.is_some())
                            .on_change(move |_, window, cx| {
                                choose.update(|progress| progress.choose(index), window, cx);
                            }),
                    ),
            )
            .children(submitted.and_then(|chosen| {
                if index == quiz.answer {
                    Some(mark(IconName::CircleCheck, "正确答案"))
                } else if index == chosen {
                    Some(mark(IconName::CircleX, "你的选择"))
                } else {
                    None
                }
            }))
    });

    let mut body = vec![
        div()
            .w_full()
            .min_w_0()
            .child(quiz.question.clone())
            .into_any_element(),
        v_flex()
            .w_full()
            .gap_2()
            .children(options)
            .into_any_element(),
    ];
    if let Some(chosen) = submitted {
        body.push(
            v_flex()
                .w_full()
                .gap_1()
                .pl_3()
                .border_l_2()
                .border_color(theme.primary)
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(if chosen == quiz.answer {
                            "回答正确"
                        } else {
                            "回答不正确"
                        }),
                )
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .child(quiz.options[chosen].feedback.clone()),
                )
                .into_any_element(),
        );
    }
    let target = handle.clone();
    let button = if submitted.is_some() {
        handle
            .button("retry")
            .label("重试")
            .on_click(move |_, window, cx| {
                target.update(|progress| *progress = Progress::default(), window, cx);
            })
    } else {
        handle
            .button("submit")
            .label("提交")
            .disabled(progress.chosen.is_none())
            .on_click(move |_, window, cx| {
                target.update(Progress::submit, window, cx);
            })
    };
    Content {
        status: Some(
            match (submitted, progress.chosen) {
                (Some(_), _) => "已提交",
                (None, Some(_)) => "已选择，尚未提交",
                (None, None) => "请选择一项",
            }
            .into(),
        ),
        body,
        controls: vec![button.into_any_element()],
    }
}
