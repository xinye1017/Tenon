---
name: tenon-project
description: 查询、初始化并同步 Tenon 项目空间的进展、里程碑与下一步计划。在开始或结束某个项目的阶段任务时使用，让多个 Agent（Codex、Antigravity、Claude 等）与桌面端共享进度。
---

# Tenon 项目空间与进度同步

Tenon 的项目空间遵循 **Files First**：每个项目就是一个普通目录，元数据保存在 `<project_root>/.tenon/project.json`，并自动同步生成人类与外部工具直接可读的 `<project_root>/PROGRESS.md`。无需 MCP Server，全部通过 `tenon project` 命令操作。

## 常用命令

所有命令支持 `--json` 输出结构化结果。

```text
# 列出全局注册表中的全部项目及当前状态
tenon project list --json

# 初始化当前目录或指定目录为项目空间（不会覆盖已有 .tenon/project.json）
tenon project init <dir> --name "项目名" --goal "核心目标" --tag ai --tag rust --json

# 将已有 .tenon/project.json 的目录加入全局注册表
tenon project register <dir> --json

# 查看单个项目的目标、里程碑与最近进度日志
tenon project status <dir> --json

# 写入一条进度同步日志（同步更新 PROGRESS.md）
tenon project update <dir> --agent codex --summary "完成了 X 模块与单测" --next "下一步接入 Y" --status active --json

# 新增或更新里程碑（todo / doing / done）
tenon project milestone <dir> --id m1 --title "MVP 闭环" --state doing --note "已完成核心接口" --json
```

## 协作约定

1. **先读后做**：接手项目前先运行 `tenon project status <dir> --json` 或读取 `PROGRESS.md`，了解其他 Agent 已完成的工作与下一步。
2. **诚实记录**：结束阶段时用 `--agent <你的名称>` 追加简明摘要，写明真实完成的改动、验证结果与下一步入口，不要伪造未验证的完成状态。
3. **不手改缓存**：不要手动编辑全局注册表或损坏 `.tenon/project.json` 结构；如需调整状态或里程碑，优先走 `tenon project` 命令，确保 `PROGRESS.md` 自动保持一致。
4. **退出码**：`0` 成功，`1` 项目不存在/校验问题，`2` 参数错误或读取/写入失败。
