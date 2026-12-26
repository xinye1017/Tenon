# Phase 06 验收记录

范围为 [P6-0 至 P6-6](phase-06-autonomous-organization.md)。[G11](#g11) 的真实账号部分按用户要求留待后续，不把本地规则或协议测试计作真实服务。

## G11

| 项目 | 本地验收依据 | 外部或人工验收 |
|---|---|---|
| H01 请求边界 | `verification_hides_answers_and_never_reuses_withdrawn_examples` 检查字段，变更正确答案不改变请求。逐篇拒绝其他笔记的候选、越权目标和无效引用。 | 真实 Provider 请求 NOT RUN |
| H02 弃权 | `replies_outside_the_boundary_are_refused`、`rules_suggest_or_abstain_with_evidence` 覆盖版本、证据和冲突。 | 概率分布仅有构造用例 |
| H03 留出回测 | 提炼排除留出样本。核对说明须单独预览，隐藏正确归类。回测、召回与阈值测试均在本机运行。 | 真实概率校准 NOT RUN |
| H04 版本与回退 | `guidance_and_rule_rollbacks_are_independent_and_preserve_decisions` 核对差异、独立版本、决定与工作区快照。 | 真实模型生成与核对说明 NOT RUN |
| H05 主页确认 | GPUI 覆盖整理页打开与未打开、内容变更、权限撤销。核心测试覆盖未确认不进入计划、重复确认被拒绝、进入计划不移动。 | 见 [V9](manual-checklist.md#v9phase-06-归类建议) |
| H06 专用决策服务 | 本地实现为 `local-rules`，没有概率，不显示高置信精确率。 | 未选定服务，NOT RUN |

## 复现

在仓库根目录使用合成数据。反例应当以退出码 1 报告误分，其余两组应成功。

```powershell
cargo build --release --locked
$cases = "fixtures/organize/cases.json"
foreach ($name in "r1", "r2", "overreach") {
    .\target\release\tenon.exe rules evaluate "fixtures/organize/rules-$name.json" --cases $cases --json
}
```

准确率包含应当弃权且确实弃权的用例。建议正确率仅以给出建议的篇数为分母。需判断篇数是没有得到建议的篇数，不能解释为真实对话次数。工作区内启用规则会检查已确认决定，误归率可能偏低。合成结果不能外推到个人笔记库。

## 本地回测与性能

2026-12-26，Windows 11 x64 26300，Ryzen 9 6900HX，Rust 1.100.0 Release，程序在同机编译期间取样。服务为 `local-rules`，输入字段为文件名、标题和标签，外发字段为无，费用为 0。每组预热一次再运行 20 次。单篇耗时取每次输出的平均判断耗时的中位数，不含召回。CLI P95 为启动子进程至退出并读回 JSON 的墙钟耗时，取第 19 个顺序统计量。

| 规则与版本 | 留出 | 召回 | 准确率 | 建议正确率 | 覆盖率 | 弃权率 | 误归率 | 需判断 | 单篇 | CLI P95 |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| R1 `7d2882f047319a9e` | 5 | 3/3 | 80% | 100% | 40% | 60% | 0% | 3 | 2.40 µs | 49.22 ms |
| R2 `3079a951c14b623c` | 5 | 3/3 | 100% | 100% | 60% | 40% | 0% | 2 | 1.44 µs | 27.53 ms |
| 反例 `886fbe932753fe06` | 5 | 3/3 | 80% | 75% | 80% | 20% | 20% | 1 | 2.16 µs | 22.56 ms |
| 空规则 `ded0cf33158532c6` | 16 | 15/15 | 6.25% | 无 | 0% | 100% | 0% | 16 | 0.54 µs | 24.25 ms |

最后一行单独检查召回。用临时文件 `{"version":1,"rules":[]}` 配合 `cases-many.json`。32 个类别中，15 篇有正确类别的笔记共得到 372 个候选（平均 24.8 个，缺少线索时保留全量）。全部正确类别都进入了候选，但空规则未给出任何建议。所有组均无可靠概率，高置信精确率与校准阈值均为无。

## Windows 桌面实测

启动本地 Release，隔离 `TENON_DATA_DIR`，禁用测试配置中的两个 Agent。预置两个已完成的合成收藏和一条按标题“子串”归入 Algorithms 的规则，不接触用户笔记。未打开整理页时恢复主页，只有 T1 显示确认按钮，U1 无匹配。确认前没有 `records.json`。在实际窗口点击 T1 的按钮后，应用数据中只有 T1 的一个决定，学习示例为空。两篇文件仍在 Inbox，SHA-256 与修改时间完全相同。此项验证从恢复收藏到确认决定。新收藏路径另由 GPUI 测试覆盖，V9 未整套手工执行。

![本地 Windows Release 的主页，T1 有建议，U1 没有建议](assets/inbox-suggestion.png)

## 验收结论

H01–H05 的本地自动项 PASS。G11 的真实账号项和 H06 均为 NOT RUN。没有向真实模型发送请求，也没有测试自动归档。自动归档不属于本阶段。

- PASS：`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets --locked -- -D warnings`、`cargo clippy -p tenon-desktop --features bench --locked -- -D warnings`、`cargo build --release --locked`。
- PASS：`cargo test --workspace --locked --no-fail-fast`，291 通过、0 失败、11 按仓库原设置忽略。仅测试进程隔离继承的 Claude 和 Anthropic 环境变量，未修改用户配置。
- 默认全局快捷键可能被其他应用占用。托盘测试只接受 Windows 明确报告的键位冲突，另用 Ctrl+Alt+F23 实测注册、独占、释放和重新注册。正式快捷键仍为 Ctrl+Alt+空格。
