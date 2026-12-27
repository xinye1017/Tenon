use std::{
    fmt, fs,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Deserializer, de::Error as _};

use crate::{Error, Result, document::read_document, settings::write_atomically};

const SCHEMA_VERSION: u32 = 1;
const DIRECTORY: &str = "themes";
pub const DEFAULT_THEME: &str = "dark";
/// 设置中的特殊值：随系统外观使用 Light 或 Dark。
pub const SYSTEM_THEME: &str = "system";

const BUILT_IN: &[(&str, &str)] = &[
    ("light", include_str!("../../../themes/light.toml")),
    ("dark", include_str!("../../../themes/dark.toml")),
    ("paper", include_str!("../../../themes/paper.toml")),
];

/// 一份主题文件。省略的字段取 Light 或 Dark 的值，由 `dark` 决定。
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Theme {
    #[serde(deserialize_with = "schema_version")]
    pub schema_version: u32,
    pub name: String,
    pub dark: bool,
    pub app: App,
    pub markdown: Markdown,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct App {
    pub font_family: String,
    pub background: Color,
    pub panel: Color,
    pub foreground: Color,
    pub muted: Color,
    pub accent: Color,
    pub accent_foreground: Color,
    pub border: Color,
    pub selection: Color,
    pub canvas: Color,
    pub overlay: Color,
    pub secondary: Color,
    pub subtle: Color,
    pub strong: Color,
    pub focus: Color,
    pub hover: Color,
    pub pressed: Color,
    pub selected_hover: Color,
    pub selected_pressed: Color,
    pub success: Color,
    pub warning: Color,
    pub danger: Color,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Markdown {
    pub body: Body,
    pub heading: Headings,
    pub quote: Quote,
    pub table: Table,
    pub code: Code,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Body {
    pub font_family: String,
    pub cjk_fallback: Vec<String>,
    pub font_size: FontSize,
    pub line_height: LineHeight,
    pub max_width: ContentWidth,
    pub paragraph_spacing: Spacing,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Headings {
    h1: Heading,
    h2: Heading,
    h3: Heading,
    h4: Heading,
    h5: Heading,
    h6: Heading,
}

impl Headings {
    pub fn level(&self, level: u8) -> Heading {
        match level {
            0 | 1 => self.h1,
            2 => self.h2,
            3 => self.h3,
            4 => self.h4,
            5 => self.h5,
            _ => self.h6,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Heading {
    pub font_size: FontSize,
    pub font_weight: FontWeight,
    pub spacing_before: Spacing,
    pub spacing_after: Spacing,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Quote {
    pub foreground: Color,
    pub border: Color,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Table {
    pub border: Color,
    pub header_background: Color,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Code {
    pub font_family: String,
    pub font_size: FontSize,
    pub background: Color,
    pub radius: Radius,
}

/// `#RRGGBB` 或 `#RRGGBBAA`。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Color {
    pub rgba: u32,
}

impl fmt::Display for Color {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "#{:08X}", self.rgba)
    }
}

impl<'de> Deserialize<'de> for Color {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        let digits = text
            .strip_prefix('#')
            .filter(|digits| digits.bytes().all(|byte| byte.is_ascii_hexdigit()));
        let rgba = match digits {
            Some(digits) if digits.len() == 6 => u32::from_str_radix(digits, 16)
                .ok()
                .map(|rgb| rgb << 8 | 0xFF),
            Some(digits) if digits.len() == 8 => u32::from_str_radix(digits, 16).ok(),
            _ => None,
        };
        rgba.map(|rgba| Self { rgba })
            .ok_or_else(|| D::Error::custom(format!("无效颜色“{text}”，应为 #RRGGBB 或 #RRGGBBAA")))
    }
}

macro_rules! bounded {
    ($($name:ident: $minimum:literal..=$maximum:literal;)*) => {$(
        #[derive(Debug, Clone, Copy, Default, PartialEq)]
        pub struct $name(pub f32);

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(
                deserializer: D,
            ) -> std::result::Result<Self, D::Error> {
                let value = f32::deserialize(deserializer)?;
                if ($minimum..=$maximum).contains(&value) {
                    Ok(Self(value))
                } else {
                    Err(D::Error::custom(format!(
                        "数值 {value} 超出范围 {}–{}",
                        $minimum, $maximum
                    )))
                }
            }
        }
    )*};
}

bounded! {
    FontSize: 8.0..=72.0;
    FontWeight: 100.0..=900.0;
    LineHeight: 1.0..=3.0;
    ContentWidth: 320.0..=2400.0;
    Spacing: 0.0..=120.0;
    Radius: 0.0..=32.0;
}

fn schema_version<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> std::result::Result<u32, D::Error> {
    match u32::deserialize(deserializer)? {
        SCHEMA_VERSION => Ok(SCHEMA_VERSION),
        version => Err(D::Error::custom(format!(
            "不支持 schema_version = {version}，当前版本为 {SCHEMA_VERSION}"
        ))),
    }
}

impl Theme {
    /// 错误说明包含行列位置与出错的内容。
    pub fn parse(source: &str) -> std::result::Result<Self, String> {
        // 先只校验用户写出的字段，错误才能指向原文位置；此时省略的字段是占位值。
        let written: Self = toml::from_str(source).map_err(|error| error.to_string())?;
        if written.schema_version != SCHEMA_VERSION {
            return Err(format!("缺少 schema_version = {SCHEMA_VERSION}"));
        }
        let base = if written.dark { "dark" } else { "light" };
        let mut merged = toml::Table::new();
        for source in [built_in(base).unwrap_or_default(), source] {
            merge(
                &mut merged,
                toml::from_str(source).map_err(|error| error.to_string())?,
            );
        }
        merged
            .try_into()
            .map_err(|error: toml::de::Error| error.to_string())
    }
}

fn merge(base: &mut toml::Table, user: toml::Table) {
    for (key, value) in user {
        match (base.get_mut(&key), value) {
            (Some(toml::Value::Table(base)), toml::Value::Table(user)) => merge(base, user),
            (_, value) => {
                base.insert(key, value);
            }
        }
    }
}

fn built_in(id: &str) -> Option<&'static str> {
    BUILT_IN
        .iter()
        .find(|(known, _)| *known == id)
        .map(|(_, source)| *source)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThemeEntry {
    pub id: String,
    pub name: String,
    pub custom: bool,
}

/// 内置主题与用户主题目录。用户主题的 `id` 是不含扩展名的文件名。
#[derive(Debug, Clone)]
pub struct ThemeStore {
    directory: PathBuf,
}

impl ThemeStore {
    pub fn new(data_directory: &Path) -> Self {
        Self {
            directory: data_directory.join(DIRECTORY),
        }
    }

    pub fn directory(&self) -> &Path {
        &self.directory
    }

    pub fn ensure_directory(&self) -> Result<()> {
        fs::create_dir_all(&self.directory).map_err(|source| Error::Write {
            path: self.directory.clone(),
            source,
        })
    }

    /// 无效的用户主题仍会列出，便于用户选中后看到错误并修复。
    pub fn list(&self) -> Vec<ThemeEntry> {
        let mut entries: Vec<_> = BUILT_IN
            .iter()
            .map(|(id, source)| ThemeEntry {
                id: (*id).to_owned(),
                name: Theme::parse(source).map_or_else(|_| (*id).to_owned(), |theme| theme.name),
                custom: false,
            })
            .collect();
        let mut custom: Vec<_> = fs::read_dir(&self.directory)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|file| {
                let path = file.path();
                let id = path.file_stem()?.to_str()?.to_owned();
                if path.extension()? != "toml" || built_in(&id).is_some() || id == SYSTEM_THEME {
                    return None;
                }
                let theme = read_document(&path)
                    .ok()
                    .map(|source| Theme::parse(&source));
                let name = match theme {
                    Some(Ok(theme)) if !theme.name.is_empty() => theme.name,
                    _ => id.clone(),
                };
                Some(ThemeEntry {
                    id,
                    name,
                    custom: true,
                })
            })
            .collect();
        custom.sort_by(|a, b| a.id.cmp(&b.id));
        entries.extend(custom);
        entries
    }

    /// 用户主题的文件；内置主题没有可编辑的文件。
    pub fn path(&self, id: &str) -> Option<PathBuf> {
        let is_file_name = Path::new(id).file_name().is_some_and(|name| name == id);
        (built_in(id).is_none() && id != SYSTEM_THEME && is_file_name)
            .then(|| self.directory.join(format!("{id}.toml")))
    }

    pub fn source(&self, id: &str) -> Result<String> {
        match (built_in(id), self.path(id)) {
            (Some(source), _) => Ok(source.to_owned()),
            (None, Some(path)) => read_document(&path),
            (None, None) => Err(Error::InvalidTheme {
                path: id.into(),
                message: "主题名无效".into(),
            }),
        }
    }

    pub fn load(&self, id: &str) -> Result<Theme> {
        Theme::parse(&self.source(id)?).map_err(|message| Error::InvalidTheme {
            path: self.path(id).unwrap_or_else(|| id.into()),
            message,
        })
    }

    /// 校验后复制到用户主题目录，返回新主题的 `id`。
    pub fn import(&self, file: &Path) -> Result<String> {
        let source = read_document(file)?;
        Theme::parse(&source).map_err(|message| Error::InvalidTheme {
            path: file.to_owned(),
            message,
        })?;
        let stem = file
            .file_stem()
            .map_or_else(|| "theme".into(), |stem| stem.to_string_lossy());
        self.add(&stem, &source)
    }

    /// 为内置主题创建可编辑的副本。
    pub fn customize(&self, id: &str) -> Result<String> {
        let source = self.source(id)?;
        let name = self.load(id)?.name;
        let source = source.replacen(
            &format!("name = \"{name}\""),
            &format!("name = \"{name}（自定义）\""),
            1,
        );
        self.add(&format!("{id}-custom"), &source)
    }

    fn add(&self, stem: &str, source: &str) -> Result<String> {
        self.ensure_directory()?;
        let mut id = stem.to_owned();
        let mut suffix = 2;
        while built_in(&id).is_some()
            || id == SYSTEM_THEME
            || self.directory.join(format!("{id}.toml")).exists()
        {
            id = format!("{stem}-{suffix}");
            suffix += 1;
        }
        write_atomically(
            &self.directory.join(format!("{id}.toml")),
            source.as_bytes(),
        )?;
        Ok(id)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    const PAPER: &str = include_str!("../../../themes/paper.toml");

    #[test]
    fn built_in_themes_are_complete() {
        for (id, source) in BUILT_IN {
            let theme = Theme::parse(source).unwrap();
            let direct: Theme = toml::from_str(source).unwrap();
            assert_eq!(theme, direct, "{id}");
        }
    }

    #[test]
    fn schema_lists_the_same_fields_as_the_built_in_themes() {
        fn check(schema: &serde_json::Value, root: &serde_json::Value, table: &toml::Table) {
            let resolved = match schema["$ref"].as_str() {
                Some(reference) => root.pointer(reference.trim_start_matches('#')).unwrap(),
                None => schema,
            };
            let properties = resolved["properties"].as_object().unwrap();
            assert_eq!(resolved["additionalProperties"], false);
            assert_eq!(
                properties.keys().collect::<BTreeSet<_>>(),
                table.keys().collect::<BTreeSet<_>>()
            );
            for (key, value) in table {
                if let toml::Value::Table(table) = value {
                    check(&properties[key], root, table);
                }
            }
        }
        let schema: serde_json::Value =
            serde_json::from_str(include_str!("../../../schemas/theme-v1.schema.json")).unwrap();
        check(&schema, &schema, &toml::from_str(PAPER).unwrap());
    }

    #[test]
    fn omitted_fields_follow_the_appearance() {
        let theme = Theme::parse("schema_version = 1\ndark = true\n[app]\naccent = \"#FF0000\"\n");
        let theme = theme.unwrap();
        let dark = Theme::parse(built_in("dark").unwrap()).unwrap();
        assert_eq!(theme.app.accent.rgba, 0xFF00_00FF);
        assert_eq!(theme.app.background, dark.app.background);
        assert_eq!(theme.markdown, dark.markdown);
    }

    #[test]
    fn dark_workbench_keeps_readable_metadata_and_focus() {
        let theme = Theme::parse(built_in("dark").unwrap()).unwrap();
        let luminance = |color: Color| {
            let channel = |shift: u32| {
                let v = f64::from((color.rgba >> shift) & 255) / 255.;
                if v <= 0.04045 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * channel(24) + 0.7152 * channel(16) + 0.0722 * channel(8)
        };
        let app = theme.app;
        let levels = [app.canvas, app.panel, app.background, app.overlay].map(luminance);
        assert!(levels.windows(2).all(|pair| pair[0] < pair[1]));
        for bg in [
            app.background,
            app.overlay,
            app.hover,
            app.pressed,
            app.selection,
        ] {
            let contrast = |fg| (luminance(fg) + 0.05) / (luminance(bg) + 0.05);
            assert!(contrast(app.muted) >= 4.5);
            assert!(contrast(app.focus) >= 3.);
        }
    }

    #[test]
    fn errors_point_to_the_source() {
        let error = |from: &str, to: &str| {
            assert!(PAPER.contains(from));
            Theme::parse(&PAPER.replacen(from, to, 1)).unwrap_err()
        };
        let color = error("#F8F6F0", "beige");
        assert!(
            color.contains("line 7") && color.contains("beige"),
            "{color}"
        );
        let field = error("line_height", "line_hieght");
        assert!(field.contains("line_hieght"), "{field}");
        let size = error("font_size = 16", "font_size = 0");
        assert!(size.contains("line 32") && size.contains("8–72"), "{size}");
        assert!(error("schema_version = 1", "schema_version = 2").contains("schema_version = 2"));
        assert!(error("schema_version = 1", "").contains("缺少"));
        assert!(!error("[app]", "[app").is_empty());
    }

    #[test]
    fn custom_themes_never_overwrite_existing_files() {
        let directory = tempfile::tempdir().unwrap();
        let store = ThemeStore::new(directory.path());
        let first = store.customize("paper").unwrap();
        let second = store.customize("paper").unwrap();
        assert_eq!(
            (first.as_str(), second.as_str()),
            ("paper-custom", "paper-custom-2")
        );
        assert_eq!(store.load(&first).unwrap().name, "Paper（自定义）");
        assert_eq!(store.list().len(), BUILT_IN.len() + 2);

        let file = directory.path().join("dark.toml");
        fs::write(&file, "schema_version = 1\nname = \"我的\"\n").unwrap();
        assert_eq!(store.import(&file).unwrap(), "dark-2");
        fs::write(&file, "schema_version = 1\n[app]\nx = 1\n").unwrap();
        assert!(store.import(&file).is_err());
        assert!(store.load("../dark").is_err());
    }
}
