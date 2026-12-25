# K 增大时窗口变长

以 `abaccc` 为例，K 为 1、2、3 时，最长长度依次为 3、4、6。

```tenon-ui
{
  "version": 1,
  "type": "explorer",
  "title": "至多含 K 种字符的最长连续子串",
  "parameter": "K",
  "metric": "最长长度",
  "items": ["a", "b", "a", "c", "c", "c"],
  "samples": [
    {"at": 1, "value": 3, "range": [3, 6], "note": "只保留一种字符，最长的是 ccc。"},
    {"at": 2, "value": 4, "range": [2, 6], "note": "允许 a 和 c，窗口可以向左扩一位。"},
    {"at": 3, "value": 6, "range": [0, 6], "note": "三种字符都允许，整个序列都合法。"}
  ]
}
```
