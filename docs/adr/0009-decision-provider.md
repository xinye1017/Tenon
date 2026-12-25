# ADR 0009：决策服务与归类建议

- 状态：已接受；选用哪家服务待用户决定
- 日期：2026-12-25
- 范围：Phase 06

## 背景

归类是从固定类别中选一个，适合专用的决策模型。路线图要求先核实服务是否真实可用，再由用户选择，并且不能把通用对话模型包装成决策模型。

## 决定

- `DecisionProvider` 只负责对一篇笔记的获准特征给出类别、弃权与可用的概率。它不接触文件、路径和移动。
- 回答一律经过本地策略校验：类别在候选中、规则与范围版本一致、笔记没有变化、有证据。不符合就弃权。
- 类别编号由应用分配，与文件夹的对应关系只在本机。
- 概率只有在服务提供时才存在；本地规则没有概率。没有在留出集上校准的概率不显示为置信度。
- 首个实现是本地规则。真实服务在用户选定并提供凭据之前不接入、不出现在界面中，验收为 NOT RUN。

## 留出的笔记

留出的笔记是用户已确认、但从未允许学习的笔记。它们不进入提炼请求。2026-12-26 用户确认，点击核对只生成单独的预览。确认发送后，只提供它们的文件名、标题与标签，不附带正确归类。没有留出时只可使用当前仍授权且修订一致的学习示例。用户撤回的示例不能用于核对。每篇回复的类别必须属于它自己的候选集。曾作为示例的笔记和内容相同的副本不再算作留出。

启用规则前仍检查全部已确认的归类，因此已启用的规则在留出笔记上的误分会偏低，不能当作独立的准确率。

## 服务对比

2026-12-25 查阅公开资料，没有注册、付费或发送内容。

| 方案 | 类别约束与概率 | 价格（每百万输入 token） | 数据 |
|---|---|---|---|
| Jev（TypeSafe） | [Choice](https://docs.typesafe.ai/primitives/choice) 返回每个选项的概率，[称经过校准](https://docs.typesafe.ai/concepts/system-one) | [0.042 美元，输出免费](https://typesafe.ai/pricing) | [不用于训练，没有公布固定保留期](https://help.typesafe.ai/articles/5974925716-how-is-submitted-data-used-or-retained)；可开启[零保留](https://typesafe.ai/legal/zdr) |
| Perplexity Decider | [返回每个选项的概率](https://docs.perplexity.ai/docs/decisions/decisions)；API 文档中没有查到校准说明 | 0.02 美元，小模型 0.01 美元，输出免费 | [默认不训练，零保留需书面协议](https://docs.perplexity.ai/docs/resources/privacy-security)；没有查到固定保留期 |
| Decider 本地权重 | 同上 | 无 | 不外发；[小模型约需 8.5 GiB 显存与 CUDA](https://huggingface.co/perplexity-ai/pplx-decider-flash-v1.3)，下载需授权；[量化版](https://huggingface.co/perplexity-ai/pplx-decider-flash-gguf-v1.2)需要专用运行程序 |
| Ollama 与本地通用模型 | [JSON Schema](https://docs.ollama.com/capabilities/structured-outputs) 约束；[token 概率](https://docs.ollama.com/api/chat)不等于归类的置信度 | 无 | 可以不外发；不是专用决策模型 |
| 本地规则 | 只能选已设目标；没有概率 | 无 | 不外发 |

Jev 的帮助中心写零保留对所有组织免费，价格页把它列在定制方案中，需要在账号中确认。两家的准确率与校准都没有用 Tenon 的数据测过。

两家云端接口的请求格式几乎相同：`state` 加若干命名的问题，`choice` 的选项放在 `criteria` 中。适配层因此以“特征、候选、类别与每项概率”为边界。

## 后果

- 更换服务只改适配器，策略、回测与界面不变。
- 本地规则没有覆盖的笔记保持待判断，这是预期行为。
- 本轮不自动归档。要开放时需要用户另行批准并另写 ADR。
