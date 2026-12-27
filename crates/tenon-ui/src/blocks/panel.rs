use super::{
    Progress,
    frame::{Content, Handle},
};
use gpui_kit::{
    component::{
        ActiveTheme as _, Sizable as _, WindowExt as _, checkbox::Checkbox, h_flex,
        notification::Notification, v_flex,
    },
    *,
};
use tenon_core::{
    anchor::Revision,
    interactive::Panel,
    settings::{data_directory, write_atomically},
};

pub(super) fn render(panel: &Panel, progress: Progress, handle: &Handle, cx: &App) -> Content {
    let widest = panel.rows.iter().map(|r| r.value).max().unwrap_or(1).max(1) as f32;
    let columns = if handle.is_narrower_than(px(480.)) {
        1
    } else {
        usize::from(panel.columns)
    };
    let mask = valid_mask(panel.rows.len());
    let count = (progress.mask & mask).count_ones();
    let theme = cx.theme();
    let mut body = vec![
        v_flex()
            .w_full()
            .gap(px(8.))
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .gap(px(8.))
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(22.))
                            .line_height(px(28.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(panel.result(progress.mask)),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(theme.muted_foreground)
                            .child(format!("共 {} 项", panel.rows.len())),
                    ),
            )
            .child(
                h_flex()
                    .w_full()
                    .gap(px(4.))
                    .children((0..panel.rows.len()).map(|i| {
                        div().flex_1().h(px(4.)).rounded(px(2.)).bg(
                            if progress.mask & (1 << i) != 0 {
                                theme.success
                            } else {
                                theme.border
                            },
                        )
                    })),
            )
            .into_any_element(),
    ];
    for (line, rows) in panel.rows.chunks(columns).enumerate() {
        let row = h_flex()
            .w_full()
            .gap_3()
            .children(rows.iter().enumerate().map(|(col, r)| {
                let i = line * columns + col;
                let bit = 1u16 << i;
                let active = progress.mask & bit != 0;
                let handle = handle.clone();
                v_flex()
                    .min_w_0()
                    .flex_1()
                    .gap_1()
                    .child(
                        h_flex()
                            .w_full()
                            .items_start()
                            .gap(px(8.))
                            .child(
                                div().flex_1().min_w_0().child(
                                    Checkbox::new(("metric", i))
                                        .small()
                                        .checked(active)
                                        .label(r.label.clone())
                                        .on_click(move |_, window, cx| {
                                            handle.update(|state| state.mask ^= bit, window, cx)
                                        }),
                                ),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .text_size(px(13.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(if active {
                                        theme.success
                                    } else {
                                        theme.foreground
                                    })
                                    .child(r.value.to_string()),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(px(4.))
                            .rounded_full()
                            .bg(cx.theme().border.opacity(0.45))
                            .child(
                                div()
                                    .h_full()
                                    .rounded_full()
                                    .w(relative(r.value as f32 / widest))
                                    .bg(if active {
                                        theme.success
                                    } else {
                                        theme.primary.opacity(0.48)
                                    }),
                            ),
                    )
            }));
        body.push(row.into_any_element());
    }
    let reset = handle.clone();
    let select = handle.clone();
    let mut controls = vec![
        handle
            .button("select-all")
            .label("全选")
            .on_click(move |_, window, cx| select.update(|state| state.mask = mask, window, cx))
            .into_any_element(),
        handle
            .button("clear")
            .label("重置")
            .on_click(move |_, window, cx| reset.update(|state| state.mask = 0, window, cx))
            .into_any_element(),
    ];
    if let Some(key) = &handle.block.panel_key {
        let path = data_directory()
            .join("panel-state")
            .join(String::from(Revision::of(key)));
        let saved = path.clone();
        controls.push(
            handle
                .button("remember")
                .label("记住选择")
                .on_click(move |_, window, cx| {
                    let message = match write_atomically(&saved, &progress.mask.to_le_bytes()) {
                        Ok(()) => "已保存到本机，正文不变",
                        Err(_) => "无法保存选择",
                    };
                    window.push_notification(Notification::info(message), cx);
                })
                .into_any_element(),
        );
        let restore = handle.clone();
        controls.push(
            handle
                .button("restore")
                .label("恢复选择")
                .on_click(move |_, window, cx| match std::fs::read(&path).as_deref() {
                    Ok([a, b]) => restore.update(
                        |state| state.mask = u16::from_le_bytes([*a, *b]) & mask,
                        window,
                        cx,
                    ),
                    _ => {
                        window.push_notification(Notification::info("没有可用的选择记录"), cx);
                    }
                })
                .into_any_element(),
        );
    }
    Content {
        status: Some(format!("已勾选 {count} 项").into()),
        body,
        controls,
    }
}

fn valid_mask(rows: usize) -> u16 {
    ((1u32 << rows) - 1) as u16
}

#[cfg(test)]
mod tests {
    #[test]
    fn full_panel_selects_all_sixteen_rows() {
        assert_eq!(super::valid_mask(16), u16::MAX);
        assert_eq!(super::valid_mask(3), 7);
    }
}
