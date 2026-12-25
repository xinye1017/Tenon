# 整理样本

全部为合成内容，不含真实笔记。

| 路径 | 用途 |
|---|---|
| `workspace/` | 范围隔离、索引、提问与规则。`私人/` 永远不在授权范围内，其中的标记不应出现在任何输出中 |
| `move/` | 移动计划：无引用可移，出链失效与入链失效不可移 |
| `cases.json` | 离线评估用例。`examples` 是已许可的示例，`holdout` 是独立留出的 H1–H5 |
| `cases-many.json` | 32 个类别，用来统计候选召回。留出的标题多数与类别名称没有共同用词 |
| `rules-r1.json`、`rules-r2.json` | 任务书第 5.1 节的两组策略 |
| `rules-overreach.json` | 反例：在 R2 上增加“滑动窗口 → algo”，会误分 H4 |
| `rules-combined.json` | 组合条件、排除词与标签 |

留出样本只交给评估器，不放入 `workspace/`，也不进入提问、提案与提示词。`target` 为 `null` 表示应当保持待判断。

预期结果由 `crates/tenon-core/tests/organize_samples.rs` 中独立编写的判断逻辑核对，不调用产品代码。
