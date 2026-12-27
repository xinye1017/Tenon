//! 内置示例仅存在于内存中。进入试验区时沿用已有的未保存草稿检查。
use super::*;

use tenon_ui::blocks::Example;

const EXAMPLES: [(&str, LucideName, &str); 5] = [
    (
        "专注趋势",
        LucideName::ChartColumn,
        r#"{
  "type":"explorer","version":1,"title":"一周专注时间",
  "parameter":"日期","metric":"专注时长","unit":"分钟",
  "samples":[
    {"at":"周一","value":80,"note":"固定周一作为对照，再点选其他日期，比较每天多投入了多少时间。"},
    {"at":"周二","value":110,"note":"上午两段各 40 分钟，下午 30 分钟。"},
    {"at":"周三","value":65,"note":"本周工作日中，周三的专注时间最短。"},
    {"at":"周四","value":135,"note":"上午 90 分钟，下午 45 分钟。"},
    {"at":"周五","value":155,"note":"周五投入最多，比周一多 75 分钟。"},
    {"at":"周六","value":95,"note":"周六比周日多 50 分钟。"},
    {"at":"周日","value":45,"note":"本周累计 685 分钟，合计 11 小时 25 分。"}
  ]
}"#,
    ),
    (
        "阅读计划",
        LucideName::ListChecks,
        r#"{
  "type":"panel","version":1,"title":"勾选已读章节，查看剩余页数",
  "columns":2,"expression":"remaining",
  "rows":[{"label":"信息结构","value":18},{"label":"检索与索引","value":26},
          {"label":"双向链接","value":12},{"label":"写作与复盘","value":24}]
}"#,
    ),
    (
        "算法推演",
        LucideName::ListOrdered,
        r#"{
  "type":"stepper","version":1,"title":"二分查找 · 找到 19",
  "items":["2","5","8","12","19","25","31"],
  "steps":[
    {"range":[0,7],"values":{"mid":3},"note":"中间值 12 小于 19，排除左侧四项。"},
    {"range":[4,7],"values":{"mid":5},"note":"中间值 25 大于 19，只保留它左侧的候选项。"},
    {"range":[4,5],"values":{"mid":4},"note":"找到 19。下标从 0 开始，所以答案是 4。"}
  ]
}"#,
    ),
    (
        "方案对照",
        LucideName::Columns2,
        r#"{
  "type":"compare","version":1,"title":"什么时候用链接，什么时候用标签？",
  "columns":["双向链接","标签"],
  "rows":[{"label":"用途","cells":["连接两篇具体笔记","按共同属性归组"]},
          {"label":"示例","cells":["[[注意力机制]]","标签 #待读"]},
          {"label":"存储","cells":["Markdown","Markdown"]}]
}"#,
    ),
    (
        "随堂自测",
        LucideName::CircleQuestionMark,
        r#"{
  "type":"quiz","version":1,"title":"检验理解",
  "question":"想找出哪些文章引用了当前笔记，你会查看什么？",
  "options":[{"text":"反向链接","feedback":"反向链接列出指向当前笔记的来源。"},
             {"text":"文档目录","feedback":"目录展示当前文章的标题层级，不能列出引用来源。"},
             {"text":"最近阅读","feedback":"阅读历史按访问时间排列，和笔记引用关系无关。"}],
  "answer":0
}"#,
    ),
];

#[derive(Default)]
pub(super) struct Gallery {
    expanded: Option<bool>,
    selected: usize,
    previews: [Option<Entity<Example>>; EXAMPLES.len()],
}

impl Tenon {
    pub(super) fn render_examples(&mut self, cx: &mut Context<Self>) -> Div {
        let gallery = &mut self.home.gallery;
        let expanded = gallery.expanded.unwrap_or(
            self.settings.recent_workspaces.is_empty()
                && self.settings.recent_files.is_empty()
                && self.settings.home_note.is_none(),
        );
        let selected = gallery.selected;
        let muted = cx.theme().muted_foreground;
        let header = h_flex()
            .w_full()
            .items_center()
            .gap_2()
            .child(
                Button::new("examples-toggle")
                    .ghost()
                    .small()
                    .debug_selector(|| "examples-toggle".into())
                    .icon(if expanded {
                        IconName::ChevronDown
                    } else {
                        IconName::ChevronRight
                    })
                    .label("智能文档示例")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.home.gallery.expanded = Some(!expanded);
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .flex_1()
                    .text_size(px(12.))
                    .text_color(muted)
                    .child(if expanded {
                        "示例数据 · 仅本次会话"
                    } else {
                        "图表、清单、推演、对照与自测"
                    }),
            );
        let mut section = v_flex().w_full().gap_1().child(header);
        if !expanded {
            return section;
        }
        let preview = gallery.previews[selected]
            .get_or_insert_with(|| cx.new(|_| Example::new(EXAMPLES[selected].2)))
            .clone();
        let wide = self.width >= px(976.);
        let theme = cx.theme();
        let choices = EXAMPLES
            .iter()
            .enumerate()
            .map(|(i, (label, icon, _))| {
                let active = i == selected;
                h_flex()
                    .id(("sample", i))
                    .items_center()
                    .gap(px(8.))
                    .px(px(12.))
                    .h(px(36.))
                    .when(wide, |s| s.w_full())
                    .rounded(px(4.))
                    .cursor_pointer()
                    .focusable()
                    .tab_stop(true)
                    .border_1()
                    .border_color(transparent_black())
                    .focus_visible(|s| s.border_color(theme.ring))
                    .when(active, |s| {
                        s.bg(theme.selection).font_weight(FontWeight::MEDIUM)
                    })
                    .when(!active, |s| s.hover(|s| s.bg(theme.list_hover)))
                    .active(|s| s.bg(theme.secondary_active))
                    .child(Icon::new(*icon).with_size(px(16.)).text_color(if active {
                        theme.primary
                    } else {
                        theme.muted_foreground
                    }))
                    .child(
                        div()
                            .text_size(px(14.))
                            .text_color(if active {
                                theme.foreground
                            } else {
                                theme.sidebar_foreground
                            })
                            .child(*label),
                    )
                    .debug_selector(move || format!("sample-{i}"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.home.gallery.selected = i;
                        cx.notify();
                    }))
            })
            .collect::<Vec<_>>();
        let nav = div()
            .flex()
            .gap(px(4.))
            .when(wide, |s| s.flex_col().w(px(172.)).pt_2())
            .when(!wide, |s| s.flex_wrap())
            .children(choices)
            .child(
                Button::new("use-example")
                    .ghost()
                    .small()
                    .when(wide, |b| b.mt_2())
                    .icon(LucideName::ArrowUpRight)
                    .label(if selected == 4 {
                        "编辑示例（含答案）"
                    } else {
                        "在试验区编辑"
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(source) = tenon_core::interactive::wrap(EXAMPLES[selected].2) {
                            this.open_playground(Some(source), window, cx);
                        }
                    })),
            );
        section = section.child(
            div()
                .flex()
                .w_full()
                .gap(px(12.))
                .items_start()
                .when(!wide, |s| s.flex_col())
                .child(nav)
                .child(
                    div()
                        .min_w_0()
                        .when(wide, |s| s.flex_1())
                        .when(!wide, |s| s.w_full())
                        .child(preview),
                ),
        );
        section
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn samples_are_valid_interactive_documents() {
        for (label, _, code) in super::EXAMPLES {
            assert!(tenon_core::interactive::wrap(code).is_some(), "{label}");
        }
    }
}
