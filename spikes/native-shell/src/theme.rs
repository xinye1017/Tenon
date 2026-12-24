//! 验证单一 TOML（`[app]` + `[markdown]`）能否覆盖 GPUI Kit 默认主题。

use std::{fs, path::Path, rc::Rc};

use anyhow::{Context as _, Result, ensure};
use gpui_kit::{
    base::text::TextViewStyle,
    component::{Theme, ThemeConfig, ThemeConfigColors, ThemeMode},
    *,
};
use serde::Deserialize;

const SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ThemeFile {
    schema_version: u32,
    pub name: String,
    #[serde(default)]
    dark: bool,
    app: AppStyle,
    pub markdown: MarkdownStyle,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct AppStyle {
    background: Color,
    panel: Color,
    foreground: Color,
    muted: Color,
    accent: Color,
    accent_foreground: Color,
    border: Color,
    selection: Color,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MarkdownStyle {
    pub body: BodyStyle,
    heading: HeadingStyles,
    code: CodeStyle,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BodyStyle {
    font_family: String,
    cjk_fallback: Vec<String>,
    font_size: f32,
    line_height: f32,
    pub max_width: f32,
    paragraph_spacing: f32,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct HeadingStyles {
    h1: HeadingStyle,
    h2: HeadingStyle,
    h3: HeadingStyle,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
struct HeadingStyle {
    font_size: f32,
    font_weight: f32,
    spacing_before: f32,
    spacing_after: f32,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct CodeStyle {
    font_family: String,
    font_size: f32,
    background: Color,
    radius: f32,
}

/// 解析时即校验，使错误带有 TOML 行列位置。
#[derive(Debug, Clone, Deserialize)]
#[serde(try_from = "String")]
struct Color {
    source: SharedString,
    value: Hsla,
}

impl TryFrom<String> for Color {
    type Error = String;

    fn try_from(source: String) -> Result<Self, Self::Error> {
        let color = Rgba::try_from(source.as_str())
            .map_err(|_| format!("无效颜色 `{source}`，应为 #RRGGBB 或 #RRGGBBAA"))?;
        Ok(Self {
            value: color.into(),
            source: source.into(),
        })
    }
}

impl ThemeFile {
    pub fn load(path: &Path) -> Result<Self> {
        let source =
            fs::read_to_string(path).with_context(|| format!("无法读取 {}", path.display()))?;
        Self::parse(&source).with_context(|| format!("主题无效：{}", path.display()))
    }

    pub fn parse(source: &str) -> Result<Self> {
        let theme: Self = toml::from_str(source)?;
        ensure!(
            theme.schema_version == SCHEMA_VERSION,
            "不支持 schema_version = {}",
            theme.schema_version
        );
        let body = &theme.markdown.body;
        ensure!(
            (8. ..=48.).contains(&body.font_size),
            "markdown.body.font_size 应在 8–48 之间"
        );
        ensure!(
            (1. ..=3.).contains(&body.line_height),
            "markdown.body.line_height 应在 1–3 之间"
        );
        Ok(theme)
    }

    /// Kit 由少量基础色推导其余组件色，因此只需映射 `[app]` 中的语义色。
    pub fn apply(&self, cx: &mut App) {
        let app = &self.app;
        let mut colors = ThemeConfigColors::default();
        let set = |color: &Color| Some(color.source.clone());
        colors.background = set(&app.background);
        colors.foreground = set(&app.foreground);
        colors.border = set(&app.border);
        colors.input = set(&app.border);
        colors.muted = set(&app.panel);
        colors.muted_foreground = set(&app.muted);
        colors.primary = set(&app.accent);
        colors.primary_foreground = set(&app.accent_foreground);
        colors.link = set(&app.accent);
        colors.ring = set(&app.accent);
        colors.selection = set(&app.selection);
        colors.title_bar = set(&app.panel);

        let mut config = ThemeConfig::default();
        config.name = self.name.clone().into();
        config.mode = if self.dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        };
        config.mono_font_family = Some(self.markdown.code.font_family.clone().into());
        config.mono_font_size = Some(self.markdown.code.font_size);
        config.colors = colors;
        Theme::update(cx, |theme| theme.apply_config(&Rc::new(config)));
    }

    pub fn panel(&self) -> Hsla {
        self.app.panel.value
    }

    pub fn body_font(&self) -> Font {
        let body = &self.markdown.body;
        let family = match body.font_family.as_str() {
            "system" => ".SystemUIFont",
            family => family,
        };
        let mut font = font(family.to_owned());
        font.fallbacks = Some(FontFallbacks::from_fonts(body.cjk_fallback.clone()));
        font
    }

    pub fn body_size(&self) -> Pixels {
        px(self.markdown.body.font_size)
    }

    pub fn body_line_height(&self) -> DefiniteLength {
        relative(self.markdown.body.line_height)
    }

    pub fn text_view_style(&self, rem_size: Pixels) -> TextViewStyle {
        let app = &self.app;
        let code = &self.markdown.code;
        let headings = self.markdown.heading.clone();
        let mut code_block = StyleRefinement::default()
            .bg(code.background.value)
            .rounded(px(code.radius))
            .font_family(code.font_family.clone())
            .text_size(px(code.font_size))
            .whitespace_nowrap();
        code_block.overflow.x = Some(Overflow::Scroll);
        let mut table = StyleRefinement::default();
        table.overflow.x = Some(Overflow::Scroll);

        TextViewStyle::default()
            .with_dark(self.dark)
            .with_foreground(app.foreground.value)
            .with_muted_foreground(app.muted.value)
            .with_link(app.accent.value)
            .with_selection(app.selection.value)
            .with_border(app.border.value)
            .with_code_background(code.background.value)
            .with_inline_code(HighlightStyle {
                background_color: Some(code.background.value),
                ..Default::default()
            })
            .with_inline_code_style(
                StyleRefinement::default().font_family(code.font_family.clone()),
            )
            .with_paragraph_gap(rems(
                self.markdown.body.paragraph_spacing / f32::from(rem_size),
            ))
            .with_heading(move |level| {
                let heading = match level {
                    1 => headings.h1,
                    2 => headings.h2,
                    _ => headings.h3,
                };
                StyleRefinement::default()
                    .text_size(px(heading.font_size))
                    .font_weight(FontWeight(heading.font_weight))
                    .pt(px(heading.spacing_before))
                    .pb(px(heading.spacing_after))
            })
            .with_code_block(code_block)
            .with_table(table)
    }
}

#[cfg(test)]
mod tests {
    // `gpui_kit::*` 会遮蔽标准的 `#[test]`，不能用 `super::*`。
    use super::ThemeFile;

    const PAPER: &str = include_str!("../../../themes/paper.toml");

    #[test]
    fn bundled_themes_are_valid() {
        ThemeFile::parse(PAPER).unwrap();
        ThemeFile::parse(include_str!("../../../themes/dark.toml")).unwrap();
    }

    #[test]
    fn invalid_values_report_their_location() {
        let color = PAPER.replacen("#F8F6F0", "beige", 1);
        let error = ThemeFile::parse(&color).unwrap_err().to_string();
        assert!(
            error.contains("line 6") && error.contains("beige"),
            "{error}"
        );

        let field = PAPER.replacen("line_height", "line_hieght", 1);
        let error = ThemeFile::parse(&field).unwrap_err().to_string();
        assert!(error.contains("line_hieght"), "{error}");

        let size = PAPER.replacen("font_size = 16", "font_size = 0", 1);
        let error = ThemeFile::parse(&size).unwrap_err().to_string();
        assert!(error.contains("markdown.body.font_size"), "{error}");
    }
}
