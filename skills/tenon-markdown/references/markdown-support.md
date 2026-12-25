# 支持的 Markdown

| 语法 | 说明 |
|---|---|
| 标题、段落、粗体、斜体、删除线 | CommonMark 与 GFM |
| 有序、无序、嵌套、任务列表 | 任务列表只显示状态 |
| 表格、分隔线、引用 | GFM |
| 代码块、行内代码 | 用语言标识启用高亮 |
| 脚注 | `[^1]` |
| 链接 | 相对路径、`#标题`、`http`、`https`、`mailto` |
| 图片 | 工作区内的 PNG、JPEG、GIF、WebP、BMP、SVG，不超过 32 MiB |
| 双链 | `[[笔记]]`、`[[笔记#标题]]`、`[[笔记\|文字]]`、`![[图片.png]]` |
| 提示块 | `> [!类型] 标题` |
| 逐步演示 | `tenon-ui` 围栏，见 `stepper.md` |
| Front Matter | 文件开头的 YAML，不参与正文排版 |

提示块类型：note、info、abstract、summary、todo、tip、hint、important、success、question、warning、caution、attention、failure、danger、error、bug、example、quote。其他类型按普通引用显示。

## 按原文显示

HTML、数学公式、Mermaid，以及未知语言的代码块。

## 不会打开

`javascript:`、`file:` 等地址，以及指向工作区以外的路径。
