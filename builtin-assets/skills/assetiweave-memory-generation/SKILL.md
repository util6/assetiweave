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

# 全量或按项目执行增量提炼
aiwc memory generate --format json
aiwc memory generate --project <project_slug> --format json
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

3. 仅通过单轨写命令提交演进结果（严禁直接编辑 `projects/<slug>.md` 或删除记忆目录文件）：

   ```bash
   aiwc memory commit --file <payload.json> --format json
   ```
