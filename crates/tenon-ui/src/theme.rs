use std::{
    rc::Rc,
    sync::atomic::{AtomicUsize, Ordering},
};

use gpui_kit::{
    base::text::TextViewStyle,
    component::{
        Theme as KitTheme, ThemeConfig, ThemeConfigColors, ThemeMode, highlighter::HighlightTheme,
    },
    *,
};
use tenon_core::theme::{Color, Markdown, Theme};

/// 文档与 AI 消息共用的排版样式。
#[derive(Clone)]
pub struct ReadingStyle {
    revision: usize,
    pub max_width: Pixels,
    font: Font,
    font_size: Pixels,
    line_height: DefiniteLength,
    text: TextViewStyle,
}

impl Global for ReadingStyle {}

impl ReadingStyle {
    pub fn global(cx: &App) -> &Self {
        cx.global()
    }

    /// 每次应用主题后改变，用于判断正文是否需要重新排版。
    pub fn revision(&self) -> usize {
        self.revision
    }

    pub fn text(&self) -> TextViewStyle {
        self.text.clone()
    }

    pub fn apply<E: Styled>(&self, element: E) -> E {
        element
            .font(self.font.clone())
            .text_size(self.font_size)
            .line_height(self.line_height)
    }
}

/// 原生工作台补充色，与 Kit 组件色在同一次热重载中刷新。
#[derive(Clone, Copy)]
pub struct WorkbenchColors {
    pub canvas: Hsla,
    pub subtle: Hsla,
    pub selected_hover: Hsla,
    pub selected_pressed: Hsla,
}

impl Global for WorkbenchColors {}

pub fn apply(theme: &Theme, cx: &mut App) {
    KitTheme::update(cx, |kit| kit.apply_config(&Rc::new(kit_config(theme))));
    let app = &theme.app;
    cx.set_global(WorkbenchColors {
        canvas: hsla(app.canvas),
        subtle: hsla(app.subtle),
        selected_hover: hsla(app.selected_hover),
        selected_pressed: hsla(app.selected_pressed),
    });
    let rem_size = KitTheme::global(cx).font_size;
    cx.set_global(reading_style(theme, rem_size));
    cx.refresh_windows();
}

/// Kit 由少量基础色推导其余组件色，因此只映射 `[app]` 中的语义色。
fn kit_config(theme: &Theme) -> ThemeConfig {
    let app = &theme.app;
    let set = |color: Color| Some(SharedString::from(color.to_string()));
    let mut colors = ThemeConfigColors::default();
    colors.background = set(app.background);
    colors.foreground = set(app.foreground);
    colors.border = set(app.border);
    colors.input = set(app.strong);
    colors.button_hover = set(app.hover);
    colors.button_active = set(app.pressed);
    colors.list_hover = set(app.hover);
    colors.list_active = set(app.selection);
    colors.secondary_hover = set(app.hover);
    colors.secondary_active = set(app.pressed);
    colors.success = set(app.success);
    colors.warning = set(app.warning);
    colors.danger = set(app.danger);
    colors.muted = set(app.panel);
    colors.muted_foreground = set(app.muted);
    colors.popover = set(app.overlay);
    colors.popover_foreground = set(app.foreground);
    colors.primary = set(app.accent);
    colors.primary_foreground = set(app.accent_foreground);
    colors.link = set(app.accent);
    colors.ring = set(app.focus);
    colors.caret = set(app.foreground);
    colors.selection = set(app.selection);
    colors.title_bar = set(app.panel);
    colors.secondary = set(app.panel);
    colors.secondary_foreground = set(app.foreground);
    colors.sidebar = set(app.panel);
    colors.sidebar_foreground = set(app.secondary);
    colors.sidebar_border = set(app.border);
    colors.tab_bar = set(app.panel);
    colors.tab_active = set(app.background);
    colors.tab_active_foreground = set(app.foreground);
    colors.tab_foreground = set(app.secondary);
    colors.table_head = set(theme.markdown.table.header_background);
    colors.table_row_border = set(theme.markdown.table.border);

    let code = &theme.markdown.code;
    let mut config = ThemeConfig::default();
    config.name = theme.name.clone().into();
    config.mode = if theme.dark {
        ThemeMode::Dark
    } else {
        ThemeMode::Light
    };
    config.font_family = Some(font_family(&app.font_family));
    config.mono_font_family = Some(font_family(&code.font_family));
    config.mono_font_size = Some(code.font_size.0);
    let highlight = if theme.dark {
        HighlightTheme::default_dark()
    } else {
        HighlightTheme::default_light()
    };
    config.highlight = Some(highlight.style.clone());
    config.radius = Some(4);
    config.radius_lg = Some(8);
    config.shadow = Some(false);
    config.colors = colors;
    config
}

fn reading_style(theme: &Theme, rem_size: Pixels) -> ReadingStyle {
    let Markdown {
        body,
        heading: headings,
        quote,
        table,
        code,
    } = &theme.markdown;
    let app = &theme.app;
    let code_background = hsla(code.background);

    let mut code_block = StyleRefinement::default()
        .p(px(12.))
        .border_1()
        .border_color(hsla(app.border))
        .bg(code_background)
        .rounded(px(code.radius.0))
        .font_family(font_family(&code.font_family))
        .text_size(px(code.font_size.0))
        .whitespace_nowrap();
    code_block.overflow.x = Some(Overflow::Scroll);
    let mut table_frame = StyleRefinement::default().border_color(hsla(table.border));
    table_frame.overflow.x = Some(Overflow::Scroll);

    let headings = *headings;
    let text = TextViewStyle::default()
        .with_dark(theme.dark)
        .with_foreground(hsla(app.foreground))
        .with_muted_foreground(hsla(app.muted))
        .with_link(hsla(app.accent))
        .with_selection(hsla(app.selection))
        .with_border(hsla(app.border))
        .with_code_background(code_background)
        .with_inline_code(HighlightStyle {
            background_color: Some(code_background),
            ..Default::default()
        })
        .with_inline_code_style(
            StyleRefinement::default().font_family(font_family(&code.font_family)),
        )
        .with_paragraph_gap(rems(body.paragraph_spacing.0 / f32::from(rem_size)))
        .with_heading(move |level| {
            let heading = headings.level(level);
            StyleRefinement::default()
                .text_size(px(heading.font_size.0))
                .font_weight(FontWeight(heading.font_weight.0))
                .pt(px(heading.spacing_before.0))
                .pb(px(heading.spacing_after.0))
        })
        .with_list_style(
            StyleRefinement::default()
                .min_w(px(24.))
                .text_color(hsla(app.secondary)),
        )
        .with_blockquote_style(
            StyleRefinement::default()
                .pl(px(12.))
                .text_color(hsla(quote.foreground))
                .border_color(hsla(quote.border)),
        )
        .with_code_block(code_block)
        .with_table(table_frame)
        .with_table_head(StyleRefinement::default().bg(hsla(table.header_background)));

    let mut font = font(font_family(&body.font_family));
    font.fallbacks = Some(FontFallbacks::from_fonts(body.cjk_fallback.clone()));
    static REVISION: AtomicUsize = AtomicUsize::new(0);
    ReadingStyle {
        revision: REVISION.fetch_add(1, Ordering::Relaxed),
        max_width: px(body.max_width.0),
        font,
        font_size: px(body.font_size.0),
        line_height: relative(body.line_height.0),
        text,
    }
}

fn hsla(color: Color) -> Hsla {
    rgba(color.rgba).into()
}

fn font_family(name: &str) -> SharedString {
    match name {
        "" | "system" => ".SystemUIFont".into(),
        name => name.to_owned().into(),
    }
}
