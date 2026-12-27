---
name: assetiweave-conversation-organizer
description: 通过 AssetIWeave CLI 整理或接入 AI App 对话记录时使用此 skill。适用于同步 session、检查 turn 与 prompt、导出 Markdown，以及基于 ADR-0030 Rust 内嵌 JS 引擎编写、自检和升级零构建纯 JS 插件（driver / wrapper）。
---

# AssetIWeave 对话记录整理与零构建插件开发手册

## 用途

使用 AssetIWeave CLI 整理对话记录，或在本机无仓库、无构建工具条件下新增/扩展零构建纯 JS 对话适配器（ADR-0030）。

- 正常整理流程以 `aiwc` CLI 为唯一事实来源，禁止绕过 CLI 直接读写 SQLite 或第三方来源数据库。
- 适配器统一运行在 **Rust 进程内嵌 `rquickjs` JS 引擎**中，无需安装 Node.js 或系统 `sqlite3` CLI；已退役外部 Node 子进程、`stdio-ndjson-v1`、Python/Bash/Executable 脚手架与 `new URL(...)` 模板。

---

## 核心规则

- 按 session-first 工作：先同步或列出 session，再检查 turn / outline / card。
- 已导入的 turn 和 part 视为源对齐不可变内容，不人工合并或拆分 `turn_id`。
- 清理历史会话必须走受控路径：`aiwc conversation data candidates`（只读盘点）-> `aiwc conversation data cleanup`（默认干跑，显式 `--yes` 才写入）。
- 跨设备合并本地库使用 `aiwc conversation data merge <peer-db-path>`（默认干跑，显式 `--yes` 才合并）。
- 适配器与本 Skill 属产品资产；扩展新 Agent 或给已有 Agent 新增卡片时，直接在用户插件目录修改可读 JS 源码与清单，**不改前端代码、不改共享 `cleaning/`、不改 Rust 核心**。

---

## CLI 对话整理工作流

```bash
# 1. 确认 CLI 与 schema
aiwc version
aiwc schema conversation.session.list

# 2. 同步对话来源
aiwc conversation sync --dry-run
aiwc conversation sync
aiwc conversation sync --adapter <adapter-id> --source <path>

# 3. 检索与检查
aiwc conversation list --no-sync --query "<keyword>" --limit 20
aiwc conversation outline <session-id> --layer outline
aiwc conversation outline <turn-id>
aiwc conversation card get <card-id>

# 4. 启停适配器（原子写入 SQLite plugin_enablements）
aiwc conversation adapter enable <adapter-id>
aiwc conversation adapter disable <adapter-id>
```

`outline` 默认列为 `[index, turn_id, prompt, activities, cards, started_at]`，`--prompts` 仅返回 `[index, turn_id, prompt, started_at]`，`--full` 额外包含 `answer`。

---

## ADR-0030 四层正交插件架构

```text
外部日志 / SQLite
  -- host.{sqlite,fs,proto,sha256,path,progress,warn} -->
  wrappers（可选：认领 + 委托） + drivers（提取 RawSession）
  -- driver.beforeClean? -->
  cleaning/pipeline.mjs（唯一 8 步纯清洗管线）
  -- driver.afterClean?  -->
  Rust 卡片契约校验 -> SQLite 入库与检索索引
```

### 单向依赖铁律

1. **`host`（Rust 原生注入）**：只提供受控底层 I/O 与工具函数，无业务逻辑，沙箱内无 `node:fs` / `child_process` / `process.env` / `eval`。
2. **`cleaning`（本机唯一公共清洗包）**：纯数据变换，禁止接触 `host` I/O，禁止单宿主特例分支；禁止插件目录拷贝副本。
3. **`wrappers`（一等 ADE 外壳，`kind: "wrapper"`）**：声明 `wraps: ["codex", ...]`，通过 `collectClaimedNativeIds` 认领原生会话 ID 并委托原生驱动提取；**绝不作为独立 Agent 频道出现在 UI 或数据库中**。
4. **`drivers`（纯源码驱动，`kind: "driver"`）**：只负责翻译专有存储为 `RawSession` 并通过 `beforeClean` / `afterClean` 闭环宿主专属收敛；**禁止导入 `node:*`、`cleaning/` 或其他 `driver`**。

---

## `host.*` 注入 API 参考

所有驱动和外壳入口导出函数均由 Rust 注入 `host` 参数：

| 方法 | 说明 |
| --- | --- |
| `host.sqlite.query(dbPath, sql, params?)` | 只读 SQLite 查询（仅允许 `SELECT`/`WITH`/`EXPLAIN` 与白名单 `PRAGMA`），原生返回 BLOB 为 `Uint8Array` |
| `host.fs.exists(path)` | 判断允许目录内路径是否存在 |
| `host.fs.stat(path)` | 返回 `{ exists, isFile, isDir, size, mtimeMs }` 或 `null` |
| `host.fs.listDir(dirPath)` | 返回排序后的 `[{ name, path, isFile, isDir, size }]` |
| `host.fs.readText(filePath)` | 有界读取 UTF-8 文本 |
| `host.fs.readBytes(filePath)` | 有界读取原始字节（`Uint8Array`） |
| `host.fs.readStable(filePath, maxAttempts?)` | 一致性读取文本，返回 `{ sha256, size, mtimeMs, text }` |
| `host.fs.forEachJsonlLine(filePath, (line, lineNum) => {})` | 流式按行读取大 JSONL 文件（内置定期 GC） |
| `host.fs.streamJsonArrayItems(filePath, (item, idx) => bool, arrayKey?)` | 流式读取大 JSON 数组元素，回调返回 `false` 可提前终止 |
| `host.fs.decompressZstd(pathOrUint8Array)` | 原生 Zstd 解压，返回 `Uint8Array` |
| `host.proto.decode(uint8Array)` | 通用 Protobuf wire-format 拆包，返回 `{ [fieldNum]: [{ type, val?, bytes? }] }` |
| `host.sha256(strOrUint8Array)` | 计算 SHA-256 十六进制摘要 |
| `host.path.normalize(raw)` | 词法路径规范化 |
| `host.path.toPortable(raw)` | 归一化为可移植存储路径（`~` 锚点） |
| `host.path.expandHome(raw)` | 展开 `~/` 前缀 |
| `host.path.isInternalExecutionPath(raw)` | 检测是否为内部执行/探针临时路径 |
| `host.progress({ stage, operation, path, current, total, worker })` | 上报后台任务进度 |
| `host.warn(message)` | 记录结构化警告 |

---

## `RawSession` 契约（`raw_session_schema: 1`）

```json
{
  "external_id": "demo-agent-session-1",
  "title": "Example session",
  "project_path": "~/project",
  "started_at": "2026-01-01T00:00:00Z",
  "updated_at": "2026-01-01T00:00:05Z",
  "source_locator": "~/logs/demo.json",
  "source_fingerprint": "demo-agent:v1",
  "turns": [
    {
      "external_id": "turn-1",
      "turn_index": 0,
      "user_text": "用户提问原文",
      "title": null,
      "started_at": "2026-01-01T00:00:00Z",
      "ended_at": "2026-01-01T00:00:05Z",
      "prompt_kind": null,
      "prompt_tag": null,
      "parts": [
        {
          "role": "assistant",
          "kind": "text",
          "text": "最终回答内容",
          "language": null,
          "command": null,
          "cwd": null,
          "status": null,
          "exit_code": null,
          "command_label": null,
          "source_execution_id": null,
          "content_card": {
            "schema_version": 1,
            "kind": "demo-agent.answer",
            "semantic_role": "answer",
            "renderer": "markdown"
          },
          "metadata_json": "{\"is_final_answer\":true}"
        }
      ]
    }
  ]
}
```

- `external_id` 与每轮 `user_text` 必填且非空（不要与别名 `prompt` 同时下发，以免 `cleaning/pipeline.mjs` 写回 `user_text` 时触发字段重复）。
- `*.answer` 为固定轮次最终回答骨架，**不要**写入清单的 `card_kinds[]`。
- 普通用户轮保持 `prompt_kind` / `prompt_tag` 为空；仅系统触发轮设置 `prompt_kind: "system"`。

---

## 受控渲染器与 `icon_hint` 池

插件严禁注入自定义 React / HTML。在 `conversation-adapter.json` 的 `card_kinds[]` 中仅允许使用以下受控枚举：

### `default_renderer` / `allowed_renderers`（11 种）

`markdown` | `plain` | `path` | `json` | `code` | `command` | `terminal_output` | `diff` | `compact_action` | `subagent_tree` | `accordion`

### `icon_hint`（15 种）

`brain` | `book-open` | `code` | `command` | `result` | `terminal` | `tool` | `subagent` | `subagent-tree` | `subagent_tree` | `accordion` | `diff` | `eye` | `file-change` | `skill`

### 新增自定义卡片示例（清单片段）

```json
"card_kinds": [
  {
    "id": "demo-agent.checklist",
    "semantic_role": "plan",
    "label": "Checklist",
    "labels": { "zh": "任务清单", "en": "Checklist" },
    "default_renderer": "markdown",
    "allowed_renderers": ["markdown", "plain"],
    "icon_hint": "accordion"
  }
]
```

---

## `beforeClean` / `afterClean` 生命周期钩子

驱动可导出可选的 `beforeClean(session, ctx)`（在 8 步共享清洗之前运行）与 `afterClean(session, ctx)`（在清洗之后运行），用于在插件目录内完成宿主专属卡片收敛，无需修改前端或 `cleaning/`：

```js
export function beforeClean(session, _ctx) {
  for (const turn of session.turns ?? []) {
    const kept = [];
    const checklists = [];
    for (const part of turn.parts ?? []) {
      if (part.content_card?.kind === "demo-agent.checklist") {
        checklists.push(part);
      } else {
        kept.push(part);
      }
    }
    if (checklists.length >= 2) {
      // 仅保留起始态与最终态
      kept.push(checklists[0], checklists[checklists.length - 1]);
    } else {
      kept.push(...checklists);
    }
    turn.parts = kept;
  }
  return session;
}

export function afterClean(session, _ctx) {
  return session;
}
```

完整参考样板见 `builtin-assets/adapters/drivers/codex/driver.mjs` 与 `plan-convergence.mjs`。

---

## AI 零构建开发闭环：`scaffold -> test -> upgrade`

### 场景 1：新增外部 Agent 驱动

```bash
# 1. 生成纯 JS 最小模板（driver 或 wrapper）
aiwc conversation adapter scaffold \
  --kind driver \
  --id demo-agent \
  --name "Demo Agent" \
  --dir ~/my-plugins/demo-agent

# Wrapper 示例（必须声明 --wraps）
aiwc conversation adapter scaffold \
  --kind wrapper \
  --id my-ide \
  --name "My IDE Wrapper" \
  --dir ~/my-plugins/my-ide \
  --wraps codex,claude-code

# 2. 编写 driver.mjs 解析规则（仅调用 host.*）后执行离线自检
#    不触碰生产 SQLite，直接运行在真实 Rust rquickjs 内嵌引擎上
aiwc conversation adapter test ~/my-plugins/demo-agent \
  --source ~/my-plugins/demo-agent/fixtures/sample-session.json \
  --json

# 3. 自检返回 ok: true 后提升激活（首次导入需 --yes；预览加 --dry-run），并显式启用
aiwc conversation adapter upgrade ~/my-plugins/demo-agent --dry-run
aiwc conversation adapter upgrade ~/my-plugins/demo-agent --yes
aiwc conversation adapter enable demo-agent

# 4. 同步入库并验证
aiwc conversation sync --adapter demo-agent --source ~/my-plugins/demo-agent/fixtures/sample-session.json
aiwc conversation list --no-sync --adapter demo-agent
```

`aiwc conversation adapter test --json` 失败时退出码非 0，并在 stdout 输出结构化诊断：

```json
{
  "ok": false,
  "stage": "manifest | package | source | load | probe | list_sessions | read_session | before_clean | cleaning | after_clean | card_validation | wrapper_contract",
  "code": "INVALID_RENDERER | INVALID_ICON_HINT | MISSING_FIELD | JS_EXCEPTION | SANDBOX_VIOLATION | ...",
  "message": "具体错误说明",
  "file_hint": "conversation-adapter.json 或 driver.mjs",
  "suggestion": "可直接执行的修复建议",
  "stack": "JS 异常堆栈（如有）"
}
```

### 场景 2：给已装驱动新增受控卡片 + `beforeClean` 收敛

1. 在 `conversation-adapter.json` 的 `card_kinds[]` 新增命名空间卡片（如 `demo-agent.checklist`）。
2. 在 `driver.mjs` 中输出对应 `content_card` 并按需实现 `beforeClean(session)`。
3. 同步递增 `conversation-adapter.json` 与 `conversation-adapter-package.json` 的 `version`。
4. 依次运行 `aiwc conversation adapter test <dir> --source <fixture> --json`、`aiwc conversation adapter upgrade <dir> --yes` 与 `aiwc conversation sync --adapter <id> --source <fixture> --full`。

> 注意：磁盘修改不会自动生效，必须经过 `upgrade` 预检、版本门禁与 `trusted_hash` 晋升激活。完整参数随时可通过 `aiwc conversation adapter scaffold --help`、`aiwc conversation adapter test --help` 与 `aiwc conversation adapter upgrade --help` 查看。
