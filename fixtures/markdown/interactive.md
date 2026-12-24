# 演示

两个相邻的演示：

```tenon-ui
{"version": 1, "type": "stepper", "title": "空窗口", "items": ["a", "b"], "steps": [
  {"range": [0, 0], "values": {}, "note": "指针位于起点，窗口为空。"},
  {"range": [0, 2], "values": {"length": 2}, "note": "窗口为 ab。"}
]}
```
```tenon-ui
{"version": 1, "type": "stepper", "title": "第二个", "items": ["x"], "steps": [
  {"range": [1, 1], "values": {}, "note": "窗口停在末尾。"}
]}
```

变量名重复：

```tenon-ui
{"version": 1, "type": "stepper", "title": "重复", "items": ["a"], "steps": [
  {"range": [0, 1], "values": {"a": 1, "\u0061": 2}, "note": "两个 a。"}
]}
```

将来的版本：

```tenon-ui
{"version": 2, "type": "stepper", "frames": []}
```

普通代码块不受影响：`tenon-ui`。

没有闭合：

```tenon-ui
{"version": 1, "type": "stepper", "title": "未闭合", "items": ["a"], "steps": [
  {"range": [0, 1], "values": {}, "note": "窗口为 a。"}
]}
