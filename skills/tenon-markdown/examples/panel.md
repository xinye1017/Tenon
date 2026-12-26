# 本周阅读

最近打开 {{recent_count}} 篇笔记，涉及的最近工作区列表共 {{workspace_count}} 项。选中条目可累计阅读分钟数。

```tenon-ui
{
  "version": 1,
  "type": "panel",
  "title": "阅读时间（分钟）",
  "columns": 2,
  "expression": "sum",
  "rows": [
    {"label": "阅读", "value": 25},
    {"label": "实践", "value": 45},
    {"label": "整理", "value": 15},
    {"label": "复习", "value": 10}
  ]
}
```
