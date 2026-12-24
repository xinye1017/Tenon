# ADR 0002：Markdown 渲染与选区

- 状态：已采纳（M0，2026-12-25）
- 决定：使用 GPUI Kit 的 `TextView`，不启用第 6.1 节的选区降级方案

## 背景

任务书把跨块选区与源码位置映射列为最高风险，并允许退化为按块选中。

## 实测

使用 `spikes/native-shell` 打开 `fixtures/markdown/mixed.md`：

| 能力 | 结果 |
|---|---|
| 跨标题、段落、引用、列表、表格的连续拖选 | 支持 |
| 复制为纯文本 | 支持，剪贴板内容与选区一致 |
| 选区映射到源码 | 支持，`on_selection_change` 返回原文的字节范围 |
| GFM 表格、任务列表、嵌套列表、嵌套引用、代码块 | 支持 |
| 含空格与中文文件名的相对图片 | 支持，需要用 `image_source` 自行解析路径 |
| 未知代码块语言 | 显示原文 |
| 226 KiB 长文档 | 使用虚拟列表，帧间隔 P95 17.3 ms（见 `docs/performance.md`） |

## 决定

1. 只使用 `TextView` 内置的 `markdown` 1.0 解析器，不引入 `pulldown-cmark` 或 `comrak`。
2. 正式实现保留自由选区。`source_range` 为 `None` 时，界面标明发送的是纯文本，不伪造源码位置。
3. 使用 `gpui_kit::base::text::TextView` 而不是 `component` 层的包装：前者可以按级别设置标题的字号、字重和间距，并提供选区回调。
4. 主题 TOML 的 `[app]` 映射为 `ThemeConfig`，其余组件色由 Kit 推导；`[markdown]` 映射为 `TextViewStyle`。未知字段与非法颜色在解析时报错并带行列号，界面保留上一主题。

## 需要注意的默认行为

- `TextView` 默认会请求 `http(s)` 图片。必须用 `image_source` 拦截，否则违反“默认不访问远程图片”。
- 行内代码的字体要用 `with_inline_code_style` 单独设置。
- `TextViewState::list_state()` 是 `doc(hidden)` 接口，只有性能测试使用；正式代码应使用 `reveal_range` 等公开接口。

## 替代方案

- 自建排版与选区引擎：没有必要，任务书也不允许。
- 按块选中的降级方案：保留为将来升级 Kit 后出现回归时的后备。

## M2 补充

- GPUI Kit 不支持双链，也不支持带标题的提示块。渲染前把它们改写为标准 Markdown（`tenon-core::markdown`），并记录每处改写，使选区仍能映射回原文。没有选择扩展内联解析器，因为它一次只能替换整个文本节点，无法拆分句子中间的双链。
- 语义分析直接使用 `markdown` crate，与 Kit 是同一个解析器，选项保持一致。
- 语法高亮启用 Kit 的 `syntect` 特性，不引入整套 tree-sitter 语法。
- 关闭原始 HTML 解析，文档中的标签显示为文字。
