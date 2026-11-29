# Spec 02：Adapter 层 XML 系统提示词识别、宿主外壳剥离与前端降噪呈现

> **GitHub Issue**：[#294](https://github.com/util6/assetiweave/issues/294)（`enhancement`、`ready-for-agent`）  
> **前置依赖**：Blocked by [#293](https://github.com/util6/assetiweave/issues/293)（需先完成 [`01-spec-fullstack-turn-prompt-convergence.md`](./01-spec-fullstack-turn-prompt-convergence.md) 全栈收口为 `Session → Turn → 中性 Prompt / Parts`）。  
> **执行受众**：面向 Flash / `implement` 执行流水线的确定性实施规格书。

---

## Problem Statement

在 Spec 01（[#293](https://github.com/util6/assetiweave/issues/293)）将轮次起始输入卡片统一收口为中性 `Prompt` 之后，日常普通轮次（人类输入）以及子代理会话的委派轮次（Session 层已由 `execution_origin = "subagent"` 明确标明，且需经子代理传送门跳转进入）**均不需要额外标记来源**。

当前唯一影响阅读体验、左侧导航可读性与检索信号纯度的噪声来自 **被 XML 标签（`<...>`）包裹的非人类系统提示词**，它们在真实本地会话数据中分为两种截然不同的形态：

1. **形态 A（宿主 XML 夹心壳包裹真实输入）**：
   - 外层拼接了宿主指令/上下文标签，内层仍是有效核心输入（例如 T3 Code 的 `<t3_code_instructions>…<user_request>核心输入</user_request><runtime_info>…</runtime_info>`，Codex 的 `<environment_context>…</environment_context>` / `<user_instructions>…</user_instructions>` / `<recommended_plugins>…</recommended_plugins>`，Claude Code / CodeBuddy 的 `<system-reminder>…</system-reminder>` / `<ide_opened_file>…</ide_opened_file>`）。若不剥壳或仅局部剥壳，大段指令 XML 会直接污染 `turn.prompt`、左侧栏标题与全文搜索索引。
2. **形态 B（纯系统触发轮，无真人/代理业务正文）**：
   - 整条起始输入都是由运行时、后台任务、定时调度或上下文压缩注入的系统 XML 标签（例如 `<task-notification>…</task-notification>`、`<subagent_notification>…</subagent_notification>`、`<SYSTEM_MESSAGE>…</SYSTEM_MESSAGE>`、`<CONTEXT_SUMMARY>…</CONTEXT_SUMMARY>`、`<system-reminder>…</system-reminder>`、`<command-message>…</command-message>`、`<local-command-stdout>…</local-command-stdout>` 等）。前端目前把这类纯系统触发轮当成普通对话以主色调展开渲染，导致长系统报文抢占视觉焦点、刷屏干扰人类对话。

---

## Solution

采用 **「路径一：Adapter 解析归类 + 极简稀疏 JSON 标记 + 复用既有 Part + 前端哑渲染降噪」**，做到 **0 SQLite 新列、0 migration、95%+ 轮次零额外存储开销**：

1. **形态 A（夹心壳）— 零新字段，复用现有 `Part`**：
   - 各本地 Adapter 先执行“夹心壳剥离”，仅将干净核心正文写入 `turn.prompt`；
   - 若被剥离的外层宿主上下文需要审计留存，将其作为该轮 `parts` 中的一条标准 `role: "system", kind: "metadata"` 折叠卡片（`content_card: { schema_version: 1, kind: "prompt_envelope", semantic_role: "ambient", renderer: "accordion" }`，默认收起）。
2. **形态 B（纯系统触发轮）— 仅在既有 `conversation_turns.process` JSON 中稀疏写入可选标记**：
   - 不改动 SQLite 表结构，在 `NormalizedConversationTurn`、`TurnProcess` JSON 与 `ConversationTurn` 中新增完全可选的 `prompt_kind`（唯一合法非空值为 `"system"`）与 `prompt_tag`（如 `"task-notification"`）。
   - 普通用户轮次、子代理会话委派轮次（`execution_origin = "subagent"`）与未升级适配器的历史数据一律保持 `None` 缺省，不序列化进数据库 JSON。
3. **前端严格做哑渲染**：
   - 前端 **严禁编写 `<...>` 正则猜测系统来源**，仅消费结构化的 `turn.prompt_kind === "system"` 与 `turn.prompt_tag`。
   - 对系统触发轮实施中性灰阶视觉降噪、超长默认折叠（搜索命中时自动展开）、左侧轮次栏降权显示、仅在当前会话确实存在系统轮时按需显示「隐藏系统 / 全部」过滤开关，以及在全局搜索卡片（保持顶级 `Prompt` 筛选胶囊唯一）上展示轻量 `系统` 微标。

---

## User Stories

1. 作为对话浏览器用户，我希望被 T3 Code、Codex、Claude Code 等宿主的 `<t3_code_instructions>`、`<environment_context>`、`<system-reminder>` 等 XML 夹心壳包裹的真实输入，在同步后直接呈现出干净正文，并把外层上下文收进默认折叠的「宿主上下文」卡片中按需查看。
2. 作为浏览包含 `<task-notification>`、`<SYSTEM_MESSAGE>` 或 `<CONTEXT_SUMMARY>` 等纯系统触发轮的用户，我希望这些系统轮在正文和左侧轮次列表中自动视觉降噪、长内容默认折叠，不与真人对话抢视觉焦点。
3. 作为使用搜索高亮定位到系统触发轮正文的用户，我希望即使该系统 Prompt 原本处于默认折叠状态，从搜索结果跳转打开后也能自动展开并精准高亮到对应卡片，不被折叠遮挡。
4. 作为浏览夹杂大量系统回调通知长会话的用户，我希望当且仅当该会话确实包含 `prompt_kind = "system"` 的轮次时，左侧栏顶部才提供一个「隐藏系统 / 全部」轻量切换开关，而在纯普通会话中保持界面零多余控件。
5. 作为查看子代理会话详情的用户，我希望子代理自身的委派 Prompt 保持中性默认值（`prompt_kind` 缺省），不被误标记成「系统」触发，因为 Session 层已经明确标识为子代理会话。
6. 作为习惯在提问中粘贴 HTML/XML 代码示例（如 `<div>example</div>`）的开发者，我希望 Adapter 严格基于“先剥夹心壳 + 已知系统根标签白名单整条包裹”进行判定，绝不会把普通自然语言里的代码示例误判为系统轮次。
7. 作为数据库与存储维护者，我希望 `prompt_kind` 与 `prompt_tag` 只落盘在既有 `conversation_turns.process`（及 `web_record_turns.process`）JSON 中且默认缺省不序列化，做到 0 新表、0 新列、0 SQLite migration、普通轮次零体积膨胀。
8. 作为可能单独拷贝或定制某个官方本地对话适配器的开发者，我希望 `antigravity`、`claude-code`、`codebuddy`、`codex`、`opencode`、`zcode` 六个本地适配器各自在自身包目录内独立实现 XML 剥壳与系统轮分类，严格遵守单插件自治、零跨插件共享 XML 框架与单文件行数红线。
9. 作为使用网页对话适配器（`chatgpt-web`、`gemini-web`、`qwen-web`）的用户，我希望网页适配器不受本地运行时 XML 分类干扰，继续保持现有稳定契约。
10. 作为使用全局内容搜索的用户，我希望筛选栏依然只保留一个中性的顶级 `Prompt` 胶囊，仅在命中结果卡片元信息行对 `prompt_kind = "system"` 的记录补充一个轻量 `系统` / `System` 徽章，以便检索简洁清晰。

---

## Implementation Decisions

### 1. Locked Decisions（全部已拍板，执行时严禁擅自更改）

| 决策项 | 锁定结论 |
|---|---|
| **数据库表结构** | **0 新列，0 SQLite migration**。`prompt_kind` 与 `prompt_tag` 仅存入 `conversation_turns.process`（及 `web_record_turns.process`）既有 JSON 列的 `TurnProcess` 结构中。 |
| **子代理会话不标 `system`** | `execution_origin = "subagent"` 的子代理会话起始委派 Prompt 保持默认 `prompt_kind: None`（中性 `Prompt`），**严禁标为 `system`**。 |
| **字段命名避冲突** | 严禁使用 `source`（避免与 `ConversationSource` 撞名）；统一命名为 `prompt_kind`（当前唯一合法非空值为 `"system"`）与可选 `prompt_tag`（如 `"task-notification"`）。 |
| **适配器自治宪法** | `antigravity`、`claude-code`、`codebuddy`、`codex`、`opencode`、`zcode` 六个本地 JS 适配器各自在自身目录内独立实现 XML 识别与剥壳，**严禁新建跨适配器共享 XML 框架**（`payload-policy` 仅由既有 `scripts/conversation-adapter-packages.mjs` 管理）；每个 JS/MJS 文件**硬上限 1,000 行，目标控制在 500 行以内**。 |
| **前端零正则猜测** | 前端 `ConversationTurn.tsx`、`ConversationsPage.tsx`、搜索结果组件**严禁编写 `<...>` 正则猜测 `system`**；仅读取 `turn.prompt_kind === "system"` 与 `turn.prompt_tag`。 |
| **筛选栏克制原则** | 全局搜索卡片类型筛选栏**只保留一个顶级 `Prompt` 胶囊**，严禁拆分成 `User Prompt` / `System Prompt` 多个顶级胶囊。 |

### 2. Flash 执行防踩坑红线（Hard Guardrails — 动手前必读）

1. **防误伤用户粘贴的 XML/HTML 代码**：
   - Adapter 判定「形态 B（纯系统触发轮）」必须采用**“去除空白后整体被已知系统根标签包裹（且无标签外自然语言正文）”的严格白名单判定**；
   - 凡是普通自然语言里夹杂 `<div/>`、`<span>`、代码示例，或包含 `<user_request>` 真人内文的，**绝不可**判定为 `prompt_kind = "system"`！
2. **形态 A 优先于形态 B**：
   - 先执行「夹心壳剥离」（例如先提取 `<user_request>` 内文或剥离已知外层 `<t3_code_instructions>` / `<environment_context>` / `<user_instructions>` / `<runtime_info>` / `<ADDITIONAL_METADATA>`）；
   - 若剥离后剩余非空业务正文 → 归为形态 A（`prompt_kind = None`，干净正文留 `turn.prompt`，可选把剥离出的外层包装写入 `system/metadata` 折叠 Part）；
   - 仅当剥离后无业务正文、且原始内容整体属于已知系统根标签时 → 归为形态 B（`prompt_kind = "system"`，`prompt_tag = "<根标签名>"`，可选把精炼摘要填到 `turn.title`）。
3. **适配器升版与打包守卫**：
   - 任何改动 `builtin-assets/adapters/<id>/` 下源码的操作，完成后必须按 SemVer 递增对应适配器的 `conversation-adapter.json` / `conversation-adapter-package.json` 版本号，并执行：
     ```bash
     node scripts/conversation-adapter-packages.mjs build --update
     node scripts/conversation-adapter-packages.mjs check
     pnpm guards:test
     ```
   - 必须跑通全部受影响适配器的黑盒测试 `scripts/*-conversation-adapter.test.mjs` 与 `scripts/*-t3code-host.test.mjs`。
4. **前端视觉规范红线（ADR-0009 / AssetIWeave UI）**：
   - 系统轮降噪样式只允许使用主题语义 Token（如 `border-theme-card-border/70`、`bg-theme-control/45`、`text-on-surface-muted`、`text-on-surface-variant`），严禁硬编码 Hex/RGB/Tailwind 默认色盘（如 `bg-gray-100`、`text-slate-500`）。
   - 徽章强制 `rounded-full`，卡片 `rounded-xl`/`rounded-2xl`，禁用 `rounded-sm`/`rounded-md`；长文本截断必须用 `<TruncatedText>`，禁止新增裸 `title=`。
5. **Rust 测试规范**：所有新增 Rust 单测写入对应 `*_tests.rs`，并遵守 `TMPDIR=/tmp pnpm rust:test`（`--workspace`）。

### 3. Exact Data Contract（跨层精确契约）

#### 3.1 Adapter NDJSON 输出协议扩展（向后完全兼容）

`NormalizedConversationTurn`（Adapter stdout NDJSON 中的单个 turn 对象）新增 2 个**完全可选**字段：

```json
{
  "turn_index": 3,
  "prompt": "<task-notification>\n<task-id>task-160</task-id>\n<status>completed</status>\n<summary>Rust tests passed</summary>\n</task-notification>",
  "title": "任务完成：Rust tests passed",
  "prompt_kind": "system",
  "prompt_tag": "task-notification",
  "parts": []
}
```

- 普通轮次与子代理会话委派轮：**不输出 `prompt_kind` 与 `prompt_tag`**（后端按 `None` 处理）。
- 形态 A 夹心壳（如需留存外层上下文原文）在 `parts` 首部追加 1 条标准 `NormalizedConversationPart`：
  ```json
  {
    "role": "system",
    "kind": "metadata",
    "text": "<environment_context>...</environment_context>",
    "command_label": "宿主上下文",
    "content_card": {
      "schema_version": 1,
      "kind": "prompt_envelope",
      "semantic_role": "ambient",
      "renderer": "accordion"
    }
  }
  ```

#### 3.2 Rust Core 透传链（`backend/asset_core`）

| 位置 | 精确字段改动 |
|---|---|
| `domain/conversations/normalized.rs` (`NormalizedConversationTurn`) | 新增 `#[serde(default)] pub prompt_kind: Option<String>`、`#[serde(default)] pub prompt_tag: Option<String>`（通过 `normalize_prompt_kind` 仅合法化 `"system"`，其余非法/空串归一为 `None`；`prompt_tag` 去空白与尖括号，上限 64 字符）。 |
| `domain/conversations/triad/types.rs` (`TurnProcess`) | 新增 `#[serde(default, skip_serializing_if = "Option::is_none")] pub prompt_kind: Option<String>`、`#[serde(default, skip_serializing_if = "Option::is_none")] pub prompt_tag: Option<String>`；同步更新 `TurnProcess::is_empty()`。 |
| `domain/conversations/mod.rs` (`ConversationTurn`) | 新增 `#[serde(default, skip_serializing_if = "Option::is_none")] pub prompt_kind: Option<String>`、`#[serde(default, skip_serializing_if = "Option::is_none")] pub prompt_tag: Option<String>`。 |
| `store/conversations/snapshot.rs` | 写入 `conversation_turns.process` 时，若 `prompt_kind`/`prompt_tag` 非空则落入 `TurnProcess` JSON；回读时还原到 `ConversationTurn`。 |
| `store/conversations/conversation_repo/row_mappers.rs` (`TurnProcessSparseMeta`) | 新增 `#[serde(default)] prompt_kind: Option<String>`、`#[serde(default)] prompt_tag: Option<String>`，映射至 `ConversationTurn`。 |
| `domain/conversations/read_models.rs` (`ConversationSearchHit`) | 新增可选 `#[serde(default, skip_serializing_if = "Option::is_none")] pub prompt_kind: Option<String>`（仅 `card_type == "prompt"` 且为系统轮时回填 `"system"`）。 |

#### 3.3 前端 TypeScript 契约（`frontend/src/types/index.ts`）

- `ConversationTurn` 新增：`prompt_kind?: "system" | null;`、`prompt_tag?: string | null;`
- `ConversationSearchHit` 新增：`prompt_kind?: "system" | null;`

### 4. Phased Implementation Plan（按阶段严格串行执行）

#### Phase 0：只读样本审计（确认已知系统 XML 标签白名单）

在改动任何适配器前，先以只读方式盘点仓库内现有适配器脚本与测试夹具中的所有系统 XML 标签（严禁修改宿主机生产库）：

1. 检查 `builtin-assets/adapters/{codex,claude-code,antigravity,codebuddy,opencode,zcode}/` 现有去壳规则与正则，整理每个适配器的两张精确白名单表：
   - **夹心外层包装标签（形态 A）**：如 `t3_code_instructions`、`t3_code_orchestration_instructions`、`runtime_info`、`ADDITIONAL_METADATA`、`USER_SETTINGS_CHANGE`、`environment_context`、`user_instructions`、`recommended_plugins`、`ide_opened_file`、`ide_selection`、`system-reminder`（当伴随真人文本时）。
   - **纯系统触发根标签（形态 B）**：如 `SYSTEM_MESSAGE`、`system_message`、`system-reminder`（独立整条时）、`task-notification`、`subagent_notification`、`CONTEXT_SUMMARY`、`command-message`、`local-command-stdout`、`local-command-caveat`、`environment_context`（独立整条时）、`user_instructions`（独立整条时）。
2. 将确认后的标签集合固化为各适配器内部模块常量（如 `SYSTEM_PROMPT_TAGS`、`ENVELOPE_WRAPPER_TAGS`）。

#### Phase 1：Rust Core 稀疏字段透传（`backend/asset_core`）

1. 按 3.2 节依次更新 `normalized.rs`、`triad/types.rs`、`mod.rs`、`snapshot.rs`、`row_mappers.rs`、`search_cards.rs` & `read_models.rs`（仅当 `prompt_kind == "system"` 时透传给 Prompt 命中项）。
2. 增加归一化校验函数 `normalize_prompt_kind(raw: Option<&str>) -> Option<String>`：仅接受 `"system"`（大小写不敏感归一为小写），空串或未知值一律归一为 `None`；`prompt_tag` 去除前后空白与尖括号，长度上限 64 字符。
3. 在 `conversation_repo_tests.rs` 新增 3 个单测：
   - 普通轮次写入后 `process` JSON 不包含 `prompt_kind`/`prompt_tag`（稀疏零膨胀）；
   - 带 `prompt_kind = "system"`、`prompt_tag = "task-notification"` 的轮次落库并回读完整还原；
   - 带 `role = "system", kind = "metadata", renderer = "accordion"` 宿主上下文 Part 的夹心壳轮次正常投影为折叠卡片。
4. **Phase 1 门禁**：
   ```bash
   set -o pipefail && export TMPDIR=/tmp && pnpm rust:fmt && pnpm rust:clippy && pnpm rust:test 2>&1 | cat
   ```

#### Phase 2：六大本地适配器 XML 剥壳与纯系统轮识别（`builtin-assets/adapters/`）

按“单插件完全自治”原则，依次为 6 个本地适配器增加独立纯函数模块（例如 `src/domain/prompt-classification.mjs`，每文件 ≤ 150 行），并接入各自的轮次构造流程：

1. **`antigravity`**：处理 `<SYSTEM_MESSAGE>`、`<CONTEXT_SUMMARY>`、`<environment_context>` 等独立系统步；对 `<USER_REQUEST>` / `<t3_code_instructions>` 夹心壳优先剥出干净内文，外层壳按需落 `prompt_envelope` 折叠 Part。**严禁**把子代理会话（`execution_origin = "subagent"`）的委派 Brief 标为 `system`。
2. **`claude-code`**：识别 `<task-notification>`、`<command-message>`、`<local-command-stdout>`、`<local-command-caveat>`、`<system-reminder>` 等纯系统触发轮 → 写 `prompt_kind: "system"`、`prompt_tag` 及简短 `title`（例如提取 `<summary>` 内容）；对夹杂 `<ide_opened_file>` / `<system-reminder>` / `<t3_code_instructions>` 的人类提问轮，剥干净外壳保留 `prompt_kind: undefined`。
3. **`codex`**：复用并整理现有 `environment_context` / `user_instructions` / `recommended_plugins` / `t3_code_instructions` 清洗逻辑：剥壳后仍有正文则归形态 A，整条全为系统标签（含 `<subagent_notification>` 等）则标 `prompt_kind: "system"` + `prompt_tag`。
4. **`codebuddy`**：整理 `message-extractors.mjs` 与 `t3code/prompt-unwrap.mjs` 中的 `<system-reminder>` / `<t3_code_instructions>` 清洗：夹心壳剥离归形态 A，整条纯系统标签归形态 B（`prompt_kind: "system"`）。
5. **`opencode` & `zcode`**：对齐同一套「形态 A 先剥壳、形态 B 标 `prompt_kind: "system"` + `prompt_tag`」纯函数规则。
6. **适配器测试、升版与打包校验**：
   - 在 `scripts/{antigravity,claude-code,codebuddy,codex,opencode,zcode}-conversation-adapter.test.mjs` 中为每个适配器补充 4 类必测用例：
     1. 普通自然语言输入（含用户在提问里贴 `<div>example</div>` XML 代码片段）→ `prompt_kind === undefined`；
     2. 子代理会话首轮委派 Brief → `prompt_kind === undefined`；
     3. 宿主 XML 夹心壳包裹真人输入 → `prompt` 为干净正文，`prompt_kind === undefined`，可选含 `system/metadata` 折叠 Part；
     4. 纯系统 XML 触发轮（如 `<task-notification>` / `<SYSTEM_MESSAGE>`）→ `prompt_kind === "system"` 且 `prompt_tag` 准确。
   - 升版并执行打包守卫：
     ```bash
     node scripts/conversation-adapter-packages.mjs build --update
     node scripts/conversation-adapter-packages.mjs check
     pnpm guards:test
     node --test scripts/*-conversation-adapter.test.mjs scripts/*-t3code-host.test.mjs
     ```

#### Phase 3：前端降噪呈现、折叠与轻量过滤（`frontend/src/`）

1. **类型与文案**：
   - `frontend/src/types/index.ts`：按 3.3 节增加可选 `prompt_kind`、`prompt_tag`。
   - `frontend/src/i18n/resources/{zh,en}/conversations.ts`：新增最小文案集：
     - `conversation.turn.systemBadge`：`"系统"` / `"System"`
     - `conversation.turn.expandPrompt` / `collapsePrompt`：`"展开完整 Prompt"` / `"收起"`（En: `"Show full prompt"` / `"Collapse"`）
     - `conversation.turnSidebar.filterAll` / `conversation.turnSidebar.hideSystem`：`"全部"` / `"隐藏系统"`（En: `"All"` / `"Hide system"`）
     - `conversation.content.promptEnvelope`：`"宿主上下文"` / `"Host context"`
2. **正文 Prompt 卡片降噪与默认折叠（`frontend/src/components/conversations/ConversationTurn.tsx`）**：
   - 判断 `const isSystemPrompt = model.turn.prompt_kind === "system";`（**禁止做文本正则判断**）。
   - 默认（`!isSystemPrompt`）：保持主色边框与主色圆点；系统触发（`isSystemPrompt`）：使用弱化中性语义样式（`border-theme-card-border/70 bg-theme-control/45`、`bg-on-surface-muted`、`text-on-surface-variant`），标题旁渲染 `Badge`（`rounded-full`）：`系统` / `System`，若存在 `prompt_tag` 则并列等宽小胶囊 `<{prompt_tag}>`。
   - 长系统 Prompt（行数 `> 6` 或字符数 `> 400`）默认折叠并提供 `rounded-xl` 切换按钮；当 `promptHighlighted === true` 时自动展开，避免高亮被折叠遮挡。
   - 形态 A 产出的 `prompt_envelope`（`renderer: "accordion"`）由 `ConversationContentCards.tsx` 默认折叠渲染（确保 `ConversationCardKindRegistry.tsx` 中注册可读标签 `宿主上下文` / `Host context`）。
3. **左侧轮次栏降权与按需过滤（`frontend/src/pages/conversations/ConversationsPage.tsx`）**：
   - `TurnListItem`：系统轮在 `#N` 序号旁显示小胶囊 `系统` / `System`，标题使用次级色 `text-on-surface-variant`（优先展示 `turn.title`，缺省展示 `prompt` 首行）。
   - 仅当当前会话 `session.turns.some((item) => item.turn.prompt_kind === "system")` 时，在左侧栏头部的 `ColumnPanel` 操作区展示轻量的胶囊开关（`隐藏系统` / `全部`）。
4. **全局内容搜索结果轻提示（`frontend/src/components/conversations/ConversationSearchCardItem.tsx`）**：
   - 保持 `ConversationSearchFilterBar.tsx` 只有一个顶级 `Prompt` 胶囊；仅在 `hit.card_type === "prompt" && hit.prompt_kind === "system"` 的命中卡片元信息行补充轻量 `系统` / `System` 胶囊。
5. **前端测试**：在 `ConversationTurn.test.tsx`、`ConversationsPage.test.tsx`、`ConversationSearchDialog.test.tsx` 中覆盖上述 4 类状态与交互。

---

## Testing Decisions

- **什么构成好测试**：只验证可观察的外部契约行为——Adapter 子进程 stdout 输出的 `prompt`、`prompt_kind`、`prompt_tag` 与 `prompt_envelope` Part 形状；Rust 存储写入 `process` JSON 的稀疏性与回读/检索还原精度；React 组件渲染后的主题语义类、折叠展开交互、搜索高亮自展开、条件性过滤开关与架构边界守卫。
- **核心测试接缝（Testing Seams） & 先例（Prior Art）**：
  - **Rust 持久化与检索接缝**：`conversation_repo_tests.rs`、`snapshot_tests.rs`（验证普通轮次 `process` JSON 零膨胀、`"system"` 标记回读一致、`prompt_envelope` 折叠卡片投影及搜索命中回传 `prompt_kind`）。
  - **黑盒 Adapter 协议接缝**：`scripts/{antigravity,claude-code,codebuddy,codex,opencode,zcode}-conversation-adapter.test.mjs` 与 `scripts/*-t3code-host.test.mjs`，以及 `scripts/conversation-adapter-packages.mjs check` + `pnpm guards:test`（单文件行数红线、目录自包含与包版本哈希）。
  - **前端 UI 接缝**：`ConversationTurn.test.tsx`、`ConversationsPage.test.tsx`、`ConversationSearchDialog.test.tsx`、`architectureBoundaries.test.ts`。
- **终验门禁（必须全部绿灯）**：
  1. 数据库零变更：`git status -s backend/asset_core/migrations/`
  2. 适配器打包与黑盒契约测试：`node scripts/conversation-adapter-packages.mjs check && pnpm guards:test && node --test scripts/*-conversation-adapter.test.mjs scripts/*-t3code-host.test.mjs`
  3. Rust 全量门禁：`set -o pipefail && export TMPDIR=/tmp && pnpm rust:fmt && pnpm rust:clippy && pnpm rust:test 2>&1 | cat`
  4. 前端全量门禁：`pnpm typecheck && pnpm lint && pnpm test && pnpm build && pnpm knip`

---

## Out of Scope

- 严禁在 SQLite 中为 `conversation_turns` 或 `web_record_turns` 新增物理列或编写 migration。
- 严禁为普通用户轮或子代理会话委派轮写入 `prompt_kind`（保持缺省 `None`）。
- 严禁在前端代码中编写正则解析 `<...>` XML 标签来推断系统来源。
- 严禁在本 Spec 中为三个网页适配器（`chatgpt-web`、`gemini-web`、`qwen-web`）添加系统 XML 分类逻辑（网页对话不存在本地 Agent 运行时 XML 注入）。
- 严禁新增跨适配器的共享 XML 框架目录（严格遵守各适配器独立自包含原则）。

---

## Further Notes

- **运行单个 Vitest 测试提醒**：务必使用 `npx vitest run --config frontend/vite.config.ts <path>`（不要用 `pnpm test -- <filter>`）。
- **运行 Rust 测试提醒**：必须显式携带 `TMPDIR=/tmp` 且运行 `--workspace`。
- **与 Spec 01（[#293](https://github.com/util6/assetiweave/issues/293)）的严格依赖关系**：必须等待 #293 合并后再实施本 Spec；另注意已入库的存量会话需重新触发同步（或增量版本更新重读）后，才会补充写入新的 `prompt_kind` / `prompt_tag` 标记，未升级老数据均自动安全降级为默认中性 `Prompt` 展示。
