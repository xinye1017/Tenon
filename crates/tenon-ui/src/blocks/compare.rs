use gpui_kit::{
    component::{ActiveTheme as _, Sizable as _, checkbox::Checkbox, h_flex, v_flex},
    prelude::FluentBuilder as _,
    *,
};
use tenon_core::interactive::{Compare, Row};

use super::{
    Progress,
    frame::{Content, Handle},
};

/// 每列窄于此宽度时改为逐行堆叠。
const COLUMN_WIDTH: Pixels = px(130.);

pub(super) fn render(compare: &Compare, progress: Progress, handle: &Handle, cx: &App) -> Content {
    let columns = compare.columns.len();
    let stacked = handle.is_narrower_than(COLUMN_WIDTH * (columns + 1) as f32);
    let rows: Vec<_> = compare.visible_rows(progress.differences).collect();
    let changed = compare.visible_rows(true).count();
    let body = if rows.is_empty() {
        div().child("各列完全一致，没有差异").into_any_element()
    } else if stacked {
        render_stacked(compare, &rows, cx).into_any_element()
    } else {
        render_table(compare, &rows, cx).into_any_element()
    };
    let title = compare.title.clone();
    let handle = handle.clone();
    Content {
        status: Some(format!("{} 项差异 · 共 {} 项", changed, compare.rows.len()).into()),
        body: vec![body],
        controls: vec![
            div()
                .px_1()
                .debug_selector(move || format!("{title}/differences"))
                .child(
                    Checkbox::new("differences")
                        .small()
                        .label("仅看差异")
                        .checked(progress.differences)
                        .on_click(move |checked: &bool, window, cx| {
                            let checked = *checked;
                            handle.update(|progress| progress.differences = checked, window, cx);
                        }),
                )
                .into_any_element(),
        ],
    }
}

fn render_table(compare: &Compare, rows: &[&Row], cx: &App) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let cell = || div().flex_1().flex_basis(px(0.)).min_w_0().px_3().py_2();
    let line = || h_flex().w_full().items_start();
    v_flex()
        .w_full()
        .rounded(px(8.))
        .border_1()
        .border_color(theme.border)
        .bg(theme.background)
        .overflow_hidden()
        .text_sm()
        .debug_selector({
            let title = compare.title.clone();
            move || format!("{title}/table")
        })
        .child(
            line()
                .bg(theme.title_bar)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.foreground)
                .child(cell().text_color(theme.muted_foreground).child("比较项"))
                .children(
                    compare
                        .columns
                        .iter()
                        .map(|name| cell().child(name.clone())),
                ),
        )
        .children(rows.iter().enumerate().map(|(index, row)| {
            line()
                .border_t_1()
                .border_color(theme.border)
                .when(index % 2 == 1, |this| this.bg(theme.title_bar.opacity(0.3)))
                .hover(|style| style.bg(theme.list_hover))
                .child(
                    cell()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(if row.differs() {
                            theme.primary
                        } else {
                            theme.muted_foreground
                        })
                        .child(row.label.clone()),
                )
                .children(row.cells.iter().map(|text| cell().child(text.clone())))
        }))
}

/// 列名与内容始终相邻，便于在侧栏中逐行比较。
fn render_stacked(compare: &Compare, rows: &[&Row], cx: &App) -> impl IntoElement + use<> {
    let theme = cx.theme();
    v_flex()
        .w_full()
        .rounded(px(8.))
        .border_1()
        .border_color(theme.border)
        .bg(theme.background)
        .overflow_hidden()
        .text_sm()
        .debug_selector({
            let title = compare.title.clone();
            move || format!("{title}/stacked")
        })
        .children(rows.iter().enumerate().map(|(index, row)| {
            v_flex()
                .w_full()
                .gap_1p5()
                .p_3()
                .when(index > 0, |this| {
                    this.border_t_1().border_color(theme.border)
                })
                .child(
                    div()
                        .w_full()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(if row.differs() {
                            theme.primary
                        } else {
                            theme.foreground
                        })
                        .child(row.label.clone()),
                )
                .children(compare.columns.iter().zip(&row.cells).map(|(name, text)| {
                    v_flex()
                        .w_full()
                        .gap_0p5()
                        .pl_2()
                        .border_l_2()
                        .border_color(theme.border)
                        .child(
                            div()
                                .w_full()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(name.clone()),
                        )
                        .child(div().w_full().child(text.clone()))
                }))
        }))
}
