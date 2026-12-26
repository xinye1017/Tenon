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
    let mut body = Vec::new();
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
                        Checkbox::new(("metric", i))
                            .small()
                            .checked(active)
                            .label(format!("{} · {}", r.label, r.value))
                            .on_click(move |_, window, cx| {
                                handle.update(|state| state.mask ^= bit, window, cx)
                            }),
                    )
                    .child(
                        div()
                            .w_full()
                            .h(px(6.))
                            .rounded_full()
                            .bg(cx.theme().border.opacity(0.45))
                            .child(
                                div()
                                    .h_full()
                                    .rounded_full()
                                    .w(relative(r.value as f32 / widest))
                                    .bg(cx.theme().primary.opacity(if active { 1. } else { 0.35 })),
                            ),
                    )
            }));
        body.push(row.into_any_element());
    }
    let reset = handle.clone();
    let mut controls = vec![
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
                        |state| state.mask = u16::from_le_bytes([*a, *b]),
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
        status: Some(panel.result(progress.mask).into()),
        body,
        controls,
    }
}
