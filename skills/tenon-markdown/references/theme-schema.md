# 主题字段

颜色写作 `#RRGGBB` 或 `#RRGGBBAA`。未知字段与超出范围的数值会被拒绝。

| 位置 | 字段 | 类型与范围 |
|---|---|---|
| 顶层 | `schema_version` | 必填，值为 1 |
| 顶层 | `name` | 文字 |
| 顶层 | `dark` | 布尔值；决定省略字段取 Light 还是 Dark 的值 |
| `[app]` | `font_family` | 字体名；`system` 表示系统字体 |
| `[app]` | `background`、`panel`、`foreground`、`muted`、`accent`、`accent_foreground`、`border`、`selection` | 颜色 |
| `[markdown.body]` | `font_family` | 字体名 |
| `[markdown.body]` | `cjk_fallback` | 字体名列表 |
| `[markdown.body]` | `font_size` | 8–72 |
| `[markdown.body]` | `line_height` | 1–3 |
| `[markdown.body]` | `max_width` | 320–2400 |
| `[markdown.body]` | `paragraph_spacing` | 0–120 |
| `[markdown.heading.h1]`–`h6` | `font_size` | 8–72 |
| `[markdown.heading.h1]`–`h6` | `font_weight` | 100–900 |
| `[markdown.heading.h1]`–`h6` | `spacing_before`、`spacing_after` | 0–120 |
| `[markdown.quote]` | `foreground`、`border` | 颜色 |
| `[markdown.table]` | `border`、`header_background` | 颜色 |
| `[markdown.code]` | `font_family` | 字体名 |
| `[markdown.code]` | `font_size` | 8–72 |
| `[markdown.code]` | `background` | 颜色 |
| `[markdown.code]` | `radius` | 0–32 |
