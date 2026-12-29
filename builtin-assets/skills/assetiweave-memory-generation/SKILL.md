---
name: assetiweave-memory-generation
description: 从未处理对话中增量提炼 AssetIWeave 项目记忆树并推进水位。当用户要求生成、更新、同步记忆，或将近期会话沉淀为项目记忆时使用。
---

# AssetIWeave Memory Generation

该 Skill 为薄壳入口：内部认知编排、批处理台账、校验修复与水位推进统一由 `memory.cognition` 能力运行时承载。

## 默认模式（推荐）

直接调用受控编排命令执行增量记忆生成：

```bash
# 预览待处理批次（零模型调用、零水位推进）
aiwc memory generate --dry-run --format json

# 全量、跳过预同步、按项目或按指定会话执行增量提炼
aiwc memory generate --format json
aiwc memory generate --no-sync --format json
aiwc memory generate --project <project_slug> --format json
aiwc memory generate --session <session_id> --format json

# 重置单个会话的水位（与 --project 互斥）
aiwc memory watermark reset --session <session_id> --format json
```

检查返回 JSON 的 `batchesFailed`、`commitsApplied`、`watermarksAdvanced` 与 `runId`；如需排障可运行：

```bash
aiwc ai runs show <run_id> --format json
```

## 手动 / 自定义 Agent 模式

当需要由当前外部 Agent 自行读取会话并提交时：

1. 拉取权威能力契约（输入/输出 Schema 与允许的工具边界）：

   ```bash
   aiwc ai capability schema memory.cognition --format json
   ```

2. 按只读命令逐级取证并读取既有主题树：

   ```bash
   aiwc conversation list --no-sync --unprocessed --limit 50 --format json
   aiwc conversation outline <session_id> --layer outline --format json
   aiwc conversation outline <session_id> --layer detail --format json
   aiwc conversation card get <card_id> --format json
   aiwc conversation search --query <query> --format json
   aiwc memory state get --project <project_slug> --format json
   ```

3. 撰写规范（`$bro` 大白话 + 正交分类 + 唯一状态不变量）：
   - **大白话（`$bro` 风格）**：`summary`、`context`、`todo.why_pending`、`todo.next_step` 必须直白具体，让两周后的自己一眼接上手；保留代码标识符、路径、命令与 `#NNN` 引用，禁止空洞黑话。
   - **正交 `kind`**：仅允许 `task` / `decision` / `pitfall`（禁止写入 `todo` 作为 `kind`）。
   - **唯一完成态不变量**：活跃 `todo`（`why_pending` + `next_step`）⟺ `status == "unexplored"`；`completed` / `dismissed` 节点不携带活跃 `todo`，改为可选记录 `detail` / `status_reason` / `resolved_by_session_id`。

4. 仅通过单轨写命令原子提交演进结果（严禁直接编辑 `projects/<slug>.md` 或删除记忆目录文件）；批处理 JSON 支持可选新字段 `topic_description`、`kind`、`context`、`detail`、`status_reason`、`resolved_by_session_id`、`todo` 以及顶层 `node_updates` 数组：

   ```bash
   aiwc memory commit --file <payload.json> --format json
   ```
