# JS 对话适配器开发者契约手册

面向第三方与个人开发者的对话适配器开发契约。读完本手册应能独立编写、验证并迭代一个零外部依赖的 JS 对话适配器，并按需声明协议配置与本地续接规则。

> 术语遵循仓库根目录 `CONTEXT.md`：会话、交互轮次、内容事实（Part）、卡片、子代理会话、子代理委派锚点、对话适配器。

## 1. 架构边界与 Spec #294 演进

### 1.1 两条并行路线

| 路线 | 位置 | 共享方式 | 依赖约束 |
| --- | --- | --- | --- |
| 内置对话适配器 | `builtin-assets/adapters/<id>/` | 共享基座 `builtin-assets/adapters/common/`（协议帧引擎、payload-policy、T3 Code 对齐）；打包时由同步脚本复制进各适配器包，分发自包含 | 仅包内相对导入与 Node 内置模块 |
| 第三方/用户自研对话适配器 | 任意你拥有的目录（可用脚手架生成） | **零共享**：不依赖仓库内部 `common/`，不读取仓库外任何脚本 | 仅包内相对导入与 Node 内置模块 |

- **零后端业务代码入侵红线**：Rust 后端只认识标准化的会话、交互轮次与内容事实契约，不认识任何宿主名称或宿主 XML 标签。宿主协议帧的识别、剥离与吸收全部发生在对话适配器侧（#524 已移除 Rust 侧宿主 Prompt 壳剥离）。
- **Spec #294 演进说明**：早期为防 6 份宿主 XML 分类逻辑漂移，曾禁止跨对话适配器共享 XML 分类模块。#525 正式解除该约束，前提是共享引擎改为**纯数据驱动**（引擎代码不硬编码宿主专属标签或规则；共享引擎可导出跨宿主通用的共享标签常量如 `SHARED_T3_WRAPPER_TAGS` / `SHARED_REQUEST_TAGS`，全部宿主特化词表与处置规则仍落在各自声明式 `protocol-profile.json` 中），并通过打包同步保持分发自包含；同时以**零依赖外部脚手架 + 本手册**兜底，确保用户与第三方开发者仍可零门槛自主编写、修改或迭代独立对话适配器。
- **外部适配器的静态红线**（打包校验会拦截）：
  - 禁止 `createRequire`、动态 `require(...)` / `import(...)`、外部绝对路径导入；相对导入不得越出适配器包目录；
  - 加载 JSON 一律使用 `JSON.parse(fs.readFileSync(new URL("./xxx.json", import.meta.url), "utf8"))`；
  - 单文件控制在 500 行以内（500 行告警，1000 行硬拦截）。

### 1.2 起步流程

脚手架生成、清单校验与试运行目前通过 Engine JSON-RPC / 桌面端命令面提供：

- `conversation.adapter.scaffold`（生成自包含脚手架）
- `validate_conversation_adapter`（校验 `conversation-adapter.json` 与运行时契约）
- `try_run_conversation_adapter`（执行 `probe` / `list_sessions` / `read_session` 试运行）

本地开发时也可直接通过标准输入调试起步脚本：

```bash
node ./my-adapter/adapter.mjs < ./my-adapter/fixtures/read-session.request.json
```

已打包的适配器包（含 `conversation-adapter-package.json`）可通过当前 `aiwc conversation adapter` CLI 子命令管理（`list` / `inspect` / `upgrade --developer` / `enable` / `disable` / `unregister`）：

```bash
aiwc conversation adapter list
aiwc conversation adapter inspect my-adapter
aiwc conversation adapter upgrade --developer my-adapter --yes
```

脚手架默认生成 Node 自包含产物：`conversation-adapter.json`、`adapter.mjs`、与入口脚本同目录的 `protocol-profile.json`（指定子目录 `--runtime-entry src/adapter.mjs` 时会落在 `src/protocol-profile.json`）与 `fixtures/` 样例请求/响应。重复执行不会覆盖已存在的入口脚本与 `protocol-profile.json`。也可显式指定 `python` / `bash` / `executable` 运行时与自定义入口路径；注意 `aiwc conversation adapter upgrade` 需要包含 `conversation-adapter-package.json` 的完整包目录。

## 2. `stdio-ndjson-v1` 交互轮次契约

### 2.1 进程与传输

适配器以短生命周期子进程方式执行：每次调用通过 `stdin` 接收**一个** JSON 请求，通过 `stdout` 逐行输出 NDJSON（每行一个 JSON 对象），通过 `stderr` 输出诊断文本。

```json
{
  "protocol_version": 1,
  "request_id": "try-run-1700000000000",
  "method": "read_session",
  "source": { "location": "/path/to/source", "config": null },
  "params": { "session_id": "example-session" }
}
```

输出行类型：

| `type` | 形状 | 说明 |
| --- | --- | --- |
| `item` | `{"type":"item","item":{...}}` | 载荷行；`item.kind` 决定语义（缺省按 `session` 处理） |
| `warning` | `{"type":"warning","message":"..."}` | 非致命告警 |
| `progress` | `{"type":"progress", ...}` | 进度提示，结果聚合阶段忽略 |
| `error` | `{"type":"error","error":{...}}` | 致命失败，整次调用失败 |
| `complete` | `{"type":"complete","item":{...}}` | **必须输出**，每个方法结束时恰好一行 |

单行预算：控制行 ≤ 8 MiB，`session` / `markdown_export` 载荷行 ≤ 64 MiB，总输出 ≤ 256 MiB。超限直接判定失败。

### 2.2 方法契约

| 方法 | `params` | 输出要点 |
| --- | --- | --- |
| `probe` | `{}` | 输出 `complete` 即视为可用 |
| `list_sessions` | `{"cursor": null}` | 每个会话输出一条 `kind: "session_descriptor"` 的 `item`；最后 `complete` 携带 `{"snapshot_complete": true, "session_count": N}`。`snapshot_complete` 不为主机认可的 `true` 时，本次枚举不被视为完整快照 |
| `read_session` | `{"session_id": "...", "source_locator": "..."}` | 输出一条或多条 `kind: "session"` 的 `item`（父会话 + 子代理会话可一次返回多个），最后输出 `complete`（`session_count`、`turn_count` 可选） |
| `export_markdown`（可选） | `{"session_detail": {...}, "default_relative_path": "..."}` | 输出一条 `kind: "markdown_export"` 的 `item`（`content`、`relative_path`），再输出 `complete` |

#### `list_sessions`：会话描述项

```json
{
  "type": "item",
  "item": {
    "kind": "session_descriptor",
    "external_id": "example-host-example-session",
    "updated_at": null,
    "source_locator": "/path/to/source",
    "version_token": "example-host:v1"
  }
}
```

- `external_id` 与 `version_token` 均必填且非空。`version_token` 是增量同步水位：值未变化时宿主可跳过该会话的 `read_session`。
- `source_locator` 供后续 `read_session` 精确回读（`params.source_locator`），可为空。

#### `read_session`：标准化会话

```json
{
  "type": "item",
  "item": {
    "kind": "session",
    "session": {
      "external_id": "example-session",
      "title": "Example session",
      "project_path": null,
      "started_at": null,
      "updated_at": null,
      "source_locator": "/path/to/source",
      "source_fingerprint": "example-host:v1",
      "turns": []
    }
  }
}
```

会话级可选字段：`execution_origin`、`execution_purpose`、`user_visible`（见 §2.5 子代理会话）。

交互轮次字段：

| 字段 | 必填 | 说明 |
| --- | --- | --- |
| `turn_index` | 是 | 会话内序号，建议 `0..N-1` |
| `prompt` | 是 | 本轮起始 Prompt 原文。旧名 `user_text` 仍作为别名接受，新适配器一律使用 `prompt` |
| `parts` | 是 | 内容事实数组，可为空 |
| `external_id` | 否 | 宿主临时源键，仅单次导入期间用于兼容旧式父子关联 |
| `started_at` / `ended_at` | 否 | ISO 时间戳；`started_at` 供回滚重聊识别 |
| `title` / `model` | 否 | 轮次标题与模型名 |
| `usage` | 否 | 五项 Token 用量与可选费用；五项全为零时不要输出 |
| `turn_kind` / `agent_role` / `parent_external_id` | 否 | 兼容字段；**新适配器不得用 `turn_kind: "subagent"` 表达子代理**（见 §2.5） |

**`prompt_kind` / `prompt_tag`**：轮次起始输入默认为人类输入或子代理委派，两个字段必须缺省。仅当该轮由系统通知触发时才输出 `"prompt_kind": "system"`（大小写不敏感接受 `system`，其余值会被归一为空），并可在同一轮附带 `"prompt_tag": "task-notification"`（根标签名，去掉尖括号，最长 64 字符）。`prompt_tag` 只在系统轮上有意义。

内容事实（Part）字段：

| 字段 | 说明 |
| --- | --- |
| `role` | `user` / `assistant` / `tool` / `system` |
| `kind` | `text` / `code` / `command` / `result` / `tool` / `file_change` / `subagent` 等 |
| `text` / `language` / `command` / `cwd` / `status` / `exit_code` | 对应内容与执行事实 |
| `content_card` | 结构化卡片描述，见 §2.3 |
| `metadata_json` | 元数据对象或 JSON 字符串；与 `content_card` 同放时不要在两处重复声明冲突的卡片属性 |

### 2.3 结构化卡片与显式最终回答

结构化 `content_card`（manifest 需声明 `"card_contract_version": 1`）：

```json
{
  "schema_version": 1,
  "kind": "example-host.answer",
  "semantic_role": "answer",
  "renderer": "markdown"
}
```

- `kind` 使用小写 ASCII、数字与 `.` / `_` / `-`，建议以 `<适配器前缀>.` 命名空间开头；`renderer` 取 `markdown` / `plain` / `command` / `terminal_output` / `diff` / `code` / `json` / `compact_action` / `subagent_tree` 等受控值。
- 过程卡片（工具、命令、结果、文件变更、ambient 等）必须在 `conversation-adapter.json` 的 `card_kinds[]` 中声明，且提供 `label`、`labels.zh`、`labels.en`、`default_renderer`、`allowed_renderers` 与受控图标池内的 `icon_hint`（详见 `scripts/conversation-adapter-packages.mjs`）等字段。
- **红线**：`card_kinds[]` 中**禁止**声明 `*.answer` 或以 `semantic_role: "answer"` 声明任何条目——Answer 是交互轮次骨架，不属于可声明过程卡片。

**显式最终回答契约（#524）**：需要把某个内容事实明确标定为本轮最终回答时，在该 Part 的 `metadata_json` 顶层写入严格布尔值 `"is_final_answer": true`：

```json
{
  "role": "assistant",
  "kind": "text",
  "text": "最终回答正文",
  "content_card": { "schema_version": 1, "kind": "example-host.answer", "semantic_role": "answer", "renderer": "markdown" },
  "metadata_json": { "is_final_answer": true }
}
```

- 只要存在 `is_final_answer: true` 且正文/命令非空的非用户 Part，Rust 侧会优先选取**最后一个**满足条件的 Part 作为本轮 `response`，即使其后还跟着工具、命令或中断结果，也不会被降级为中途思考卡片。
- 若同一轮出现多个 `is_final_answer: true`，仅最后一个提升为最终回答，更早者保留为过程内容。
- 未声明该字段时，完整沿用既有位置回退规则（最后一条助手回答候选且位于最后一个命令/结果之后），旧适配器无需修改。不要把 `semantic_role: "answer"` 当作最终回答的替代声明——它不能免除位置规则。

### 2.4 增量同步与漂移检测

- `list_sessions` 返回的 `version_token` 写入同步游标；下次枚举 `version_token` 不变则跳过 `read_session`。
- `read_session` 返回的 `source_fingerprint` 与已落库指纹比对：变化即视为源内容漂移，按整包快照替换该会话的交互轮次与内容事实；未变化则避免无谓重写。
- 两端指纹应覆盖所有会影响输出的输入：源文件内容/修改时间、适配器版本与**本地续接策略**（见 §4.4）。只改一端会导致反复全量重读或旧尾部轮次复活。

### 2.5 子代理会话与子代理委派锚点（ADR-0022）

子代理不再拆成父会话内的特殊交互轮次，而是「独立子代理会话 + 父轮次轻量委派锚点」两份互相引用的记录：

1. **子代理会话**：在 `read_session` 输出中作为独立 `session` 项返回，默认不出现在顶层列表：
   - `"user_visible": false`
   - `"execution_origin": "subagent"`
   - `"execution_purpose": "{\"parent_external_id\":\"<父会话 external_id>\",\"parent_turn_index\":1,\"agent_role\":\"reviewer\",\"spawn_anchor\":\"<派发标识>\"}"`
   - 子会话自身首轮承载完整委派 Prompt、执行过程与最终汇报。后端入库时会按父 `external_id` 补算 `parent_session_id`，适配器无需也不能自行伪造主键。
2. **子代理委派锚点**：在父会话发生派发的交互轮次中放一个 `kind: "subagent"` 的轻量 Part，不复制子代理执行过程：

```json
{
  "role": "assistant",
  "kind": "subagent",
  "text": "[委派任务] 审阅差异\n[汇报结论] ...",
  "status": "completed",
  "metadata_json": {
    "child_external_id": "<子会话 external_id>",
    "agent_role": "reviewer",
    "title": "审阅差异",
    "status": "completed",
    "report_summary": "结论摘要",
    "spawn_anchor": "<派发标识>",
    "step_count": 6
  }
}
```

- `child_external_id` 是后端关联父子记录的唯一依据；后端据此确定性计算 `child_session_id` 并回填锚点属性，锚点与子会话必须使用同一 `external_id`。
- `metadata_json` 还可携带 `model`、`step_count`、`status`、`report_summary`、`spawn_anchor` 等过程事实。多轮子代理通信可追加指向同一 `child_external_id` 的轻量过程卡片，或原位更新锚点状态与汇报摘要。
- 父轮次保持「1 次提问 = 1 个交互轮次」；禁止用 `turn_kind: "subagent"` / `"continuation"` 拆出额外交互轮次。

## 3. 三平面归类约定与 `protocol-profile.json`

### 3.1 三平面归类

宿主原始记录中的非人类输入帧按来源归入三个平面（另有默认人类输入平面 `human`）：

| 平面 | 典型帧 | 推荐处置 |
| --- | --- | --- |
| Harness 控制帧 (`harness`) | 环境上下文、开发者指令、摘要/压缩、恢复提示、本地命令噪声（`/provider`、`/exit`、`skipRun`） | 纯噪声 `Drop`；上下文帧 `AttachToSession` 挂会话前置；恢复/系统提醒 `AbsorbIntoActiveTurn` 或按需 `OpenSystemTurn` |
| Agent Tool 异步回调 (`agent_tool`) | 普通后台工具/命令完成通知（与子代理无关的 `task-notification` 等） | 活跃轮内吸收为折叠的 `<适配器前缀>.ambient` 过程卡片（`semantic_role: "ambient"`, `renderer: "compact_action"`）；独立出现时仅在触发实质回答时保留，0 回答帧丢弃或挂会话前置 |
| Subagent 通信 (`subagent`) | 框架生命周期状态通知、子代理汇报/完成通知（关联 `Agent` / `Task` 派发的工具回执、`teammate-message`、`subagent_notification`） | 生命周期帧原位更新对应子代理委派锚点的 `status`，不新开交互轮次；汇报帧回填锚点 `report_summary` / `status`；仅当父轮已完成且触发主代理实质总结时才作为关联子代理的总结轮留存 |

统一守卫：仅当交互轮次包含除会话前导 `prompt_envelope` 与用户侧 `skill` 之外的实质输出（助手回答/思考、命令、工具、结果、文件变更、子代理锚点）时才保留；孤立的 0 回答系统/回调轮应吸收或丢弃。

### 3.2 处置与状态

| 处置（Disposition） | 语义 |
| --- | --- |
| `Drop` | 彻底丢弃噪声 |
| `AttachToSession` | 归入会话级前置上下文，不单开交互轮次 |
| `AbsorbIntoActiveTurn` | 吸收进当前活跃交互轮次（按平面路由为过程卡片或锚点回调） |
| `StripAndOpenHumanTurn` | 结算上一轮，开启剥壳后的纯净人类交互轮次 |
| `OpenSystemTurn` | 结算上一轮，开启系统/回调交互轮次（后续空轮守卫按平面决定是否留存） |

状态机三态：`idle`（尚无活跃轮次）、`active_unanswered`（有活跃轮次且尚未产出最终回答/等待工具或用户交互）、`active_answered`（有活跃轮次且已产出最终回答）。规则按 `whenIdle` / `whenUnanswered` / `whenAnswered` 分别给出处置，未声明时回退默认映射。

### 3.3 声明式 `protocol-profile.json` 参考

`protocol-profile.json` 是与适配器脚本同目录的纯数据文件，由 `JSON.parse(fs.readFileSync(new URL("./protocol-profile.json", import.meta.url), "utf8"))` 读取。脚手架生成的示例即可作为起点：

```json
{
  "schema_version": 1,
  "host": "example-host",
  "wireRules": [
    {
      "match": { "role": "developer" },
      "plane": "harness",
      "whenIdle": "AttachToSession",
      "whenUnanswered": "AbsorbIntoActiveTurn",
      "whenAnswered": "AttachToSession"
    }
  ],
  "envelopeTags": ["environment_context"],
  "systemTags": ["task-notification", "subagent_notification"],
  "requestTags": ["user_request"],
  "markdownSectionHeaders": ["agents.md"],
  "htmlCommentMarkers": [],
  "bracketMarkers": ["Request interrupted by user"],
  "unclosedWrapperTags": ["environment_context"],
  "localCommandPrefixes": ["/provider", "/exit"],
  "tagDispositions": {
    "task-notification": {
      "plane": "agent_tool",
      "whenIdle": "AttachToSession",
      "whenUnanswered": "AbsorbIntoActiveTurn",
      "whenAnswered": "AttachToSession"
    },
    "subagent_notification": {
      "plane": "subagent",
      "whenIdle": "OpenSystemTurn",
      "whenUnanswered": "AbsorbIntoActiveTurn",
      "whenAnswered": "OpenSystemTurn"
    }
  }
}
```

字段说明：

- `wireRules[]`：原生 Wire 信号优先规则，`match` 对事件字段路径逐项匹配（大小写不敏感）；命中即以最高优先级判定，可覆盖后续文本词法启发式。
- `envelopeTags` / `systemTags` / `requestTags`：包裹上下文、系统触发、请求解包的标签名集合；`requestTags` 命中的标签会解包内部人类正文，外壳归入 `envelope`。
- `markdownSectionHeaders`、`htmlCommentMarkers`、`bracketMarkers`、`unclosedWrapperTags`：文本语料扫描的 Markdown 标题段、HTML 注释标记、方括号指令标记与允许缺闭合的外壳标签。
- `localCommandPrefixes`：纯本地斜杠命令噪声前缀列表（如 `"/provider"`、`"/exit"`），按整词前缀匹配并直接 `Drop`。
- `tagDispositions`：按标签覆盖平面与三态处置。
- 需要按来源区分平面时（例如同一个 `<task-notification>` 既可能是普通工具回调也可能是子代理汇报），在适配器代码中依据工具调用表/派发锚点做来源判定，再为事件加上对应 `plane`；不要只靠标签名猜测。

内置适配器共享 `builtin-assets/adapters/common/protocol-frames/` 引擎时，固定优先级为 **Wire 规则 → 词法扫描 + 声明式 Profile → 默认人类输入**；词法扫描器为 O(N) 单遍零回溯实现，会跳过围栏代码块与行内反引号跨度内的伪标签。第三方适配器可自行实现等价判定逻辑，但应保持同一份声明式数据语义，且不依赖仓库 `common/` 文件。

## 4. 本地续接规则覆盖（`turn-continuation.json`）

网络中断、手动续传或重复重试可能把一份完整任务拆成相邻的无回答交互轮次。内置适配器使用数据驱动的跨轮续接合并引擎（#527）把这类断裂轮次无损折叠为一个完整轮次，并允许用户通过本地规则文件按需定制。

### 4.1 规则文件位置与分层合并

- 默认规则：随适配器打包的 `turn-continuation-rules.json`（纯 JSON，引擎代码内零硬编码词表/正则）。
- 本地覆盖：`$ASSETIWEAVE_HOME/adapter-rules/turn-continuation.json`；未设置 `ASSETIWEAVE_HOME` 时回退 `~/.assetiweave/adapter-rules/turn-continuation.json`。
- 覆盖文件按字段深度合并到默认规则之上；缺失、不可读、非 JSON 对象或畸形 JSON 时安全回退默认规则并在 `stderr` 记录轻量诊断，绝不使同步崩溃。每次读取调用都会重新加载本地覆盖文件，修改后无需重启即可生效。

### 4.2 字段格式

```json
{
  "schema_version": 1,
  "enabled": true,
  "max_prompt_chars": 48,
  "separator_mode": "ambient_folded",
  "duplicate_dead_turn": {
    "enabled": true,
    "require_zero_answer": true,
    "normalize_whitespace": true
  },
  "protocol_resume_prefixes": [
    "Continue where you left off. Your last turn was cut short"
  ],
  "exact_phrases": ["继续", "继续吧", "continue", "go on"],
  "safe_regex_patterns": [
    "^(?:please\\s+)?(?:continue|resume)[.!]?$"
  ],
  "reject_if_contains": ["，", ",", "但是", "不过", "改为", "不要", "换成", "而是"]
}
```

| 字段 | 说明 |
| --- | --- |
| `schema_version` | 规则版本，默认 `1` |
| `enabled` | 关闭后完全跳过合并 |
| `max_prompt_chars` | `SafeRegex` 策略允许的最长续接 Prompt（字符数），默认 `48`；`ProtocolResume` 不受此限制 |
| `separator_mode` | `"ambient_folded"`（默认，在合并交界插入 `<适配器前缀>.ambient` 折叠分隔卡片并记录 `continuation_merged` / `continuation_strategy` / `merged_prompt_preview` / `merged_started_at`）或 `"silent"`（无缝拼接） |
| `duplicate_dead_turn` | 重复死轮策略开关；`require_zero_answer` 要求首轮无回答；`normalize_whitespace` 空白归一后比较 |
| `protocol_resume_prefixes` | 协议级自动续接提示前缀（前缀匹配，忽略大小写） |
| `exact_phrases` | 精确短句续传词（去首尾空白与末尾标点、小写归一后全等匹配） |
| `safe_regex_patterns` | 安全正则全串匹配，须通过下述 ReDoS 静态守卫 |
| `reject_if_contains` | 短句包含这些约束转折词时禁止命中 `SafeRegex`，防止把带新要求的短句误并 |

### 4.3 合并策略、结构门禁与 ReDoS 安全限制

- **结构门禁（前置条件）**：仅当 `prev` **尚无最终回答**（遵守 #524 的 `is_final_answer` 及位置回退规则）且**未在等待用户输入**（无 `ask_question` / `question` / `ask_user` 等交互工具、无等待输入标记）时，才允许尝试合并 `next`。命中最终回答的轮次绝不合并；等待人类决策的轮次后紧跟 `"可以"` / `"ok"` / `"all"` 绝不合并。
- **四类有序策略**（不设脆弱短时间窗，合法续接间隔可达数十分钟甚至跨时钟负偏移）：
  1. `ProtocolResume`：`next.prompt` 命中 `protocol_resume_prefixes`；
  2. `DuplicateDeadTurn`：`prev` 无实质回答且两轮 Prompt 归一后相等；
  3. `ExactPhrase`：归一后精确命中 `exact_phrases`；
  4. `SafeRegex`：Prompt 长度 ≤ `max_prompt_chars`、不含 `reject_if_contains` 且被安全正则全串匹配。
- **无损折叠**：支持连续多轮链式合并，保留首轮原始 Prompt；`ended_at` 取最晚时间戳；`model` 缺失时补齐；多轮 `usage` 逐项累加（单侧缺失保留另一侧）；合并后交互轮次重新连续编号 `0..N-1`。`prompt_kind: "system"` 的系统触发轮默认不参与合并（`ProtocolResume` 例外）。
- **ReDoS 静态守卫**：安全正则长度不得超过 160 字符，禁止反向引用（`\1` 等）、嵌套量词（如 `(a+)+`、`(.*)*`、`([^x]+)+`）与非法正则语法；单条非法规则被过滤忽略，不会导致同步失败。

### 4.4 修改规则后的增量同步、回滚与离线历史边界

- 生效规则会计算确定性的 `policyHash`（对规则做键排序规范化 JSON 后取 SHA-256 前 12 位十六进制）。
- 内置适配器把策略版本与 `policyHash` 生成的策略指纹同时混入 `list_sessions` 的 `version_token` 与 `read_session` 的 `source_fingerprint`。因此修改或删除本地覆盖文件后：
  1. 下次增量同步发现 `version_token` 变化，自动重新执行对应会话的 `read_session`；
  2. 新的 `source_fingerprint` 必然不同于旧值，按新规则重算的交互轮次会整包替换旧快照，不会触发「尾部旧轮次复活」保护；
  3. 修改或撤销规则（改回原内容或删除文件）会再次改变指纹并触发重读，可无损回滚到未合并或另一种合并结果。
- **边界说明**：增量同步只能重读仍然存在的源日志。源日志已被删除的离线历史会话无法再次运行对话适配器，其在库中的既有交互轮次保持原样，不会因本地规则变化而重新合并或回滚。
