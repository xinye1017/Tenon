//! 跨视图共用的表面层级、语义徽标、键帽与空态样式。
//! 所有颜色均派生自 `cx.theme()`，严禁在此写入固定色值。

use gpui_kit::{
    component::{ActiveTheme as _, Icon, IconName, h_flex, v_flex},
    *,
};

/// 语义色调，统一映射到当前主题色板。
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Neutral,
    Primary,
    Success,
    Warning,
    Danger,
}

/// 返回该色调在当前主题下的主色。
pub fn tone_color(tone: Tone, cx: &App) -> Hsla {
    let theme = cx.theme();
    match tone {
        Tone::Neutral => theme.muted_foreground,
        Tone::Primary => theme.primary,
        Tone::Success => theme.success,
        Tone::Warning => theme.warning,
        Tone::Danger => theme.danger,
    }
}

/// 标准内容卡片（实底、圆角 10 px、1 px 描边）。
pub fn card(cx: &App) -> Div {
    let theme = cx.theme();
    v_flex()
        .rounded(px(10.))
        .border_1()
        .border_color(theme.border)
        .bg(theme.background)
}

/// 柔和抬升卡片（基于标题栏底色半透明派生）。
pub fn soft_card(cx: &App) -> Div {
    let theme = cx.theme();
    v_flex()
        .rounded(px(10.))
        .border_1()
        .border_color(theme.border)
        .bg(theme.title_bar.opacity(0.6))
}

/// 紧凑语义徽标（Pill）。
pub fn badge(label: impl Into<SharedString>, tone: Tone, cx: &App) -> Div {
    let theme = cx.theme();
    let (bg, fg) = match tone {
        Tone::Neutral => (theme.muted, theme.muted_foreground),
        _ => {
            let color = tone_color(tone, cx);
            (color.opacity(0.12), color)
        }
    };
    div()
        .flex_none()
        .px_2()
        .py(px(2.))
        .rounded_full()
        .bg(bg)
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .text_color(fg)
        .child(label.into())
}

/// 数量胶囊徽标。
pub fn count_pill(count: usize, tone: Tone, cx: &App) -> Div {
    badge(count.to_string(), tone, cx)
}

/// 快捷键键帽标签。
pub fn kbd(keys: impl Into<SharedString>, cx: &App) -> Div {
    let theme = cx.theme();
    div()
        .flex_none()
        .px_1p5()
        .py(px(1.))
        .rounded(px(4.))
        .border_1()
        .border_color(theme.border)
        .bg(theme.background)
        .text_xs()
        .font_family(theme.mono_font_family.clone())
        .text_color(theme.muted_foreground)
        .child(keys.into())
}

/// 带可选数量胶囊的分区标题行。
pub fn section_heading(
    title: impl Into<SharedString>,
    count: Option<usize>,
    tone: Tone,
    cx: &App,
) -> Div {
    h_flex()
        .w_full()
        .items_center()
        .gap_2()
        .pt_3()
        .pb_1()
        .child(
            div()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(cx.theme().foreground)
                .child(title.into()),
        )
        .children(count.map(|count| count_pill(count, tone, cx)))
}

/// 工具栏内 1 px 竖向分隔线。
pub fn hairline_v(cx: &App) -> Div {
    div()
        .w(px(1.))
        .h(px(16.))
        .mx_1()
        .flex_none()
        .bg(cx.theme().border)
}

/// 居中安静空态。
pub fn empty_state(
    icon: IconName,
    title: impl Into<SharedString>,
    subtitle: impl Into<SharedString>,
    cx: &App,
) -> Div {
    let theme = cx.theme();
    let subtitle: SharedString = subtitle.into();
    v_flex()
        .items_center()
        .justify_center()
        .gap_2p5()
        .p_6()
        .child(
            div()
                .size_10()
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .bg(theme.muted)
                .text_color(theme.muted_foreground)
                .child(Icon::new(icon)),
        )
        .child(
            div()
                .min_w_0()
                .max_w(px(480.))
                .text_sm()
                .font_weight(FontWeight::MEDIUM)
                .text_center()
                .text_color(theme.foreground)
                .child(title.into()),
        )
        .children((!subtitle.is_empty()).then(|| {
            div()
                .min_w_0()
                .max_w(px(360.))
                .text_xs()
                .text_center()
                .text_color(theme.muted_foreground)
                .child(subtitle)
        }))
}

#[cfg(test)]
mod tests {
    use gpui_kit::{TestAppContext, component::ActiveTheme as _};
    use tenon_core::theme::Theme;

    use super::{Tone, tone_color};

    #[gpui_kit::test]
    fn tone_color_tracks_active_theme_across_builtins(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        for source in [
            include_str!("../../../themes/light.toml"),
            include_str!("../../../themes/dark.toml"),
            include_str!("../../../themes/paper.toml"),
        ] {
            let parsed = Theme::parse(source).expect("builtin theme parses");
            cx.update(|cx| {
                crate::theme::apply(&parsed, cx);
                let theme = cx.theme();
                assert_eq!(tone_color(Tone::Neutral, cx), theme.muted_foreground);
                assert_eq!(tone_color(Tone::Primary, cx), theme.primary);
                assert_eq!(tone_color(Tone::Success, cx), theme.success);
                assert_eq!(tone_color(Tone::Warning, cx), theme.warning);
                assert_eq!(tone_color(Tone::Danger, cx), theme.danger);
            });
        }
    }
}
