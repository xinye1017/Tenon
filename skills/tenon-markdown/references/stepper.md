# 逐步演示

语言标识为 `tenon-ui` 的围栏，内容是一个 JSON 对象，不超过 64 KiB。围栏必须闭合。

| 字段 | 约束 |
|---|---|
| `version`、`type` | `1`、`"stepper"` |
| `title` | 1–80 个字符 |
| `items` | 1–64 项字符串，每项 1–32 个字符 |
| `steps` | 1–128 步 |
| `range` | 两个整数，`0 ≤ 起点 ≤ 终点 ≤ items 的数量` |
| `values` | 0–8 个变量；名称 1–24 个字符，值为 64 位整数或最多 64 个字符的字符串 |
| `note` | 1–300 个字符 |

字符串按纯文本显示，不解析 Markdown 或 HTML。

## 反例

```json
{"range": [0, 5], "values": {}, "note": "items 只有 4 项，终点越界。"}
{"range": [3, 2], "values": {}, "note": "起点大于终点。"}
{"range": [0, 1], "values": {"left": 1, "left": 2}, "note": "变量名重复。"}
{"range": [0, 1], "values": {"ratio": 0.5}, "note": "不支持小数，请写成字符串 \"0.5\"。"}
{"range": [0, 1], "note": "缺少 values；没有变量时写 {}。"}
{"range": [0, 1], "values": {}, "note": "多余的字段。", "color": "red"}
```

格式有误时显示为代码块并说明原因，不影响其他内容。
