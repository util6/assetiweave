# Spec 01：全栈对话模型收口 —— 移除 `Question` 壳与 `User` 绑定，统一为 `Turn` + 中性 `Prompt`

> **GitHub Issue**：[#293](https://github.com/util6/assetiweave/issues/293)（`enhancement`、`ready-for-agent`）  
> **执行受众**：面向 Flash / `implement` 执行流水线的确定性实施规格书。  
> **前置状态**：SQLite 持久化表层已于迁移 `20261023000007` 与 `20261026000001` 物理删除 `conversation_questions`、`conversation_question_turns`、`conversation_question_redirects` 及 `conversation_turns.question_id` / `question_origin` 列；读时启发式文本合并（`"继续"` / `"OK"` 等）也已移除。  
> **配套后续 Spec**：本 Spec 完成后，再执行 [`02-spec-adapter-system-prompt-and-xml-envelope.md`](./02-spec-adapter-system-prompt-and-xml-envelope.md)（[#294](https://github.com/util6/assetiweave/issues/294)，Adapter 层 XML 系统提示词识别与外壳剥离）。

---

## Problem Statement

当前虽然 SQLite 表层已彻底不存在 `question` 表或列，但全栈（Rust 读路径、Tantivy 搜索索引、Memory Recall、Desktop RPC、CLI 输出与前端代码/文案）仍残留一层“内存现算的 `Question` 伪装壳”与脏的 `User` 绑定语义，导致严重的概念分裂与维护心智负担：

1. **一词两义**：`Question` 在代码中同时指代「整轮交互容器（= Turn）」和「轮内起始输入卡片（`card_type = "question"` / `{turn_id}-question`）」。同样叫 `questionCount`，在列表语境曾经指轮次数，在搜索筛选栏里指的却是命中用户提问卡片的条数。
2. **表里不一**：后端读路径把 SQLite 查出来的 `turn_id` 现拼成 `conversation-question-*` 发给前端，前端回传后 Rust 又逆转回 `turn_id`；前端 UI 展示层已逐步改口，但类型定义、Controller 状态（`selectedQuestionId`）、组件树（`SessionQuestionWorkspace` / `QuestionListItem` / `QuestionPreview`）、Tauri 命令、CLI 大纲列名（`"question"`）与内置 Skill 仍大量使用 `question` / `qa` / `user_question`。
3. **三套序号与双层渲染套娃**：左侧栏 `#1` 取数组下标，搜索预览写 `Turn #{question_index + 1}`，子代理面包屑与 Memory 跳转用 `turn.turn_index`；同时右侧 `QuestionPreview` 仍为旧的“多 Turn 合并进 1 Question”场景挂着外层 `VirtualizedCollection` 与两层选中/聚焦逻辑。
4. **脏的 `User` 绑定**：一个轮次的起始输入不一定是人类用户写的（例如子代理会话里父代理下发的委派简报，或系统/运行时注入的 XML 通知）。把起始输入硬编码成「用户问题 / `user_question` / `latest_user_prompt` / `User prompt`」在事实层面并不准确。

---

## Solution

在不改任何 SQLite 表结构的前提下，全栈拆掉这层 `Question` 伪装壳，同时去掉起始输入的脏 `User` 绑定，收口为单一清晰的终态领域模型：

```text
ConversationSession（会话）
 └── ConversationTurn（中文 UI：轮次；英文 UI：Turn；唯一轮次主键 turn_id）
      ├── Prompt（轮次起始触发输入；中性概念，不绑定 User；块 ID：{turn_id}-prompt）
      └── Parts / Cards（回答文字、思考、工具调用、命令、代码、Diff、子代理传送门等）
```

具体包含四个正交层面收口：
1. **Rust Core 与 Tantivy / Memory Recall**：移除 `ConversationQuestion`、`ConversationQuestionTurn`、`ConversationGroupingOrigin`、`question_count` 与 `turn_id ↔ question_id` 双向派生；`ConversationSessionDetail` 直接返回 `turns: Vec<ConversationTurnDetail>`；搜索索引去掉 `question_id` 并切到 `prompt_title_*` + `card_kind = "prompt"`，同步提升 `SEARCH_CORPUS_POLICY_VERSION` 触发受控重建；Memory Recall 直接使用 `turn_id`/`turn_index` 并保留持久化 JSON 的 `serde(alias)` 兼容历史记录。
2. **Desktop / Tauri / CLI 与内置文档**：Tauri 命令改名为 `list_conversation_turns` / `get_conversation_turn` 并刷新 Surface Matrix 与命令基线；CLI `aiwc conversation outline` 将 `--questions` 替换为 `--prompts`、删掉 `--qa` / `--qa-digest`、矩阵列 `"question"` 改为 `"prompt"`、`latest_user_prompt` 等去 `user_` 化；同步更新 `CONTEXT.md`、`builtin-assets/` 与内置手册。
3. **前端全栈收口 `Turn` + 中性 `Prompt`**：Types、Services、Controller、Router、组件与状态全部切为 `Turn`（整轮容器）与中性 `Prompt`（轮内起始输入卡片），拆除 `QuestionPreview` 多余的外层 `VirtualizedCollection` 套娃，统一 `#N` 序号为 `turn_index + 1`。
4. **多语言界面彻底统一**：中文界面外层整轮统一叫 **「轮次」**，英文界面统一叫 **`Turn` / `Turns`**，轮内起始输入卡片与搜索筛选均使用中性 **`Prompt`**（禁止出现「用户问题」「用户提问」/`User prompt`），并清理全部漏网文案与死 i18n key。

---

## User Stories

1. 作为对话浏览器用户，我希望界面上所有描述“一轮完整对话交互”的位置在中文下统一叫 **「轮次」**、英文下统一叫 **`Turn`**，而不再混杂 `Question`、「问题」、「条内容」，以便心智模型唯一清晰。
2. 作为浏览子代理会话或系统通知触发轮的用户，我希望轮次顶部的起始输入卡片展示中性的 **`Prompt`**，而不再被错误地写死成「用户问题」或 `User prompt`。
3. 作为资产与对话管理员，我希望本次全栈概念收口 **不涉及任何 SQLite 表结构更改或迁移**，保留现有本地数据库与全部同步历史记录完整可用。
4. 作为后端维护者，我希望 Rust 读路径不再将 `turn_id` 现算伪装成 `conversation-question-*` 再逆转回来，而是直接输出和消费 `turn_id` 与 `ConversationTurnDetail`，以便彻底消除多余的双向 ID 转换。
5. 作为使用旧版数据同步库的用户，我希望尚未重同步的历史伪轮次（`subagent`/`continuation`/`agent`/`main_continuation`）在读取时仍能平滑折叠到所属主轮次中，历史 `{turn_id}-question` 锚点引用及 Memory Recall 历史落盘 JSON 也能无缝兼容打开。
6. 作为使用外部或旧版对话适配器插件的用户，我希望本次不改动任何 JS 适配器源码，Rust 导入反序列化继续兼容 `user_text` 与 `prompt`，保证所有现有适配器零破坏升级。
7. 作为使用全局内容搜索的用户，我希望在搜索「起始输入」时筛选胶囊独立且中性地命名为 **`Prompt`**，其命中计数（`promptHitCount`）不再与会话总轮次数（`turn_count`）混淆，升级后本地搜索索引自动完成一次受控代际重建。
8. 作为在搜索结果、左侧轮次列表、子代理面包屑与 Memory 跳转之间来回切换的用户，我希望所有位置显示的轮次序号严格一致（统一基于 `turn_index + 1`），且不再出现跳转报错提示“对应 Question 不存在”。
9. 作为调用 `aiwc` 原生 CLI 的用户与 Agent，我希望 `aiwc conversation outline` 精简掉冗余的 `--qa` / `--qa-digest`，用 `--prompts` 替换 `--questions`，并将输出列 `"question"`、`user_question`、`turn_user_question` 及 `conversation list` 的 `latest_user_prompt` 统一收口为中性 `prompt` 口径。
10. 作为使用内置 CLI 帮助文档与 Memory Skill 的用户与 Agent，我希望 `CONTEXT.md`、`builtin-assets/affordance/conversation.md`、内置 Skill 提示词和前端应用内手册同步对齐最新 `Turn` + `Prompt` 契约，不再引用已废弃的 `question merge/split` 或旧列名。
11. 作为前端开发者，我希望 `ConversationsPage` 移除详情预览区冗余的外层 `VirtualizedCollection` 套娃（每轮直接渲染单个 `ConversationTurn`，卡片流继续由 `ConversationContentCards` 虚拟化），并让所有 Controller 状态、Export 弹窗、Router 参数全面采用 `Turn` / `Prompt` 命名。
12. 作为项目维护者，我希望在全量改动完成后通过零残留静态扫描、Surface Matrix 检查、全量 Rust/CLI 与前端测试门禁，保证没有任何过期 `Question` 壳符号回流或遗漏。

---

## Implementation Decisions

### 1. Locked Decisions（全部已拍板，执行时严禁擅自更改）

| 决策项 | 锁定结论 |
|---|---|
| **数据库迁移** | **0 SQLite migration，0 表结构改动**（严禁修改 `backend/asset_core/migrations/` 下任何历史迁移文件，也严禁新增迁移）。 |
| **外部 Adapter 输入兼容** | **本 Spec 不改 `builtin-assets/adapters/` 下任何 JS 适配器源码**。Rust `NormalizedConversationTurn.prompt` 与 `ConversationTurn.prompt` **必须保留 `#[serde(alias = "user_text")]`**，保证所有既有适配器 NDJSON 输入零破坏。 |
| **历史数据兼容（只读兜底）** | 1. 历史未迁移库中可能残留 `turn_kind = "subagent" \| "continuation" \| "agent" \| "main_continuation"` 或带 `parent_turn_id` 的伪轮次：读路径仍将其 `parts` 折叠回前序主轮次，不暴露为独立顶层 `ConversationTurnDetail`。<br>2. 块查询 `load_conversation_block_detail_sqlx` 与前端定位逻辑：新产出块 ID 统一为 `{turn_id}-prompt`，但读取/解析时**同时兼容旧后缀 `{turn_id}-question`**。<br>3. Memory Recall 已落盘的历史结构化 JSON：在反序列化结构体字段上**保留 `#[serde(alias = "questionId", alias = "question_id")]`**，防历史回忆记录反序列化失败。 |
| **前端文案口径** | - **中文 UI**：外层整轮统一叫 **「轮次」**（例：`轮次`、`{{count}} 个轮次`、`按轮次数`、`共写入 {{turns}} 个轮次`、`当前 Session，共 {{count}} 个轮次`、`收起轮次列表`、`Session 已打开，但对应轮次不存在。`）；轮内起始输入统一用中性词 **`Prompt`**（例：`Prompt`、`复制 Prompt`、搜索筛选胶囊 `Prompt`、所属 `Prompt` —— **禁止出现「用户问题」「用户提问」**）。<br>- **英文 UI**：外层整轮统一叫 **`Turn` / `Turns`**；轮内起始输入统一叫 **`Prompt`**（`Prompt`、`Copy prompt` —— **禁止出现 `User prompt` / `Question`**）。 |
| **CLI 契约收口** | - `aiwc conversation outline`：**`--questions` 直接改为 `--prompts`（不留 `--questions` 兼容别名）**；**直接删除 `--qa` 与 `--qa-digest`**（由三档 `--layer outline \| process \| detail` + `--prompts` + `--full` 完整覆盖）。<br>- `outline` 列式 Matrix 列名统一把 `"question"` 改为 **`"prompt"`**；`TurnOutline.user_question` → **`prompt`**；`CardOutline.turn_user_question` → **`turn_prompt`**。<br>- `conversation list` 表头 `"LATEST USER PROMPT"` → **`"LATEST PROMPT"`**；DTO 字段 `latest_user_prompt` / `window_start_user_prompt` / `window_end_user_prompt` → **`latest_prompt`** / **`window_start_prompt`** / **`window_end_prompt`**。 |
| **Tantivy 索引换代** | 修改索引 schema（删除 `question_id`，重命名 `question_title_*` → `prompt_title_*`，`card_kind = "prompt"`），并**提升 `SEARCH_CORPUS_POLICY_VERSION`（`1 -> 2`）及确认索引代际兼容判定**，触发受控自动重建。 |
| **内置文档与 Skill** | 同步更新 `CONTEXT.md`、`builtin-assets/affordance/conversation.md`、`builtin-assets/skills/assetiweave-memory*`、`builtin-assets/skills/assetiweave-conversation-*`、`docs/user-guides/cli-user-guide.md`、`frontend/src/manuals/registry.ts`。 |

### 2. Flash 执行防踩坑红线（Hard Guardrails — 动手前必读）

1. **禁止手改生成文件**：修改 `desktop/src/adapters/engine/registry/` 或 Tauri 命令后，必须运行 **`pnpm gen:surface-matrix`** 自动刷新 `desktop/src/adapters/engine/surface_mapping.rs` 和 `agent-docs/generated/surface-matrix.md`，严禁手编辑这两个生成文件。
2. **同步更新 Tauri 命令基线**：重命名 `list_conversation_questions` / `get_conversation_question` 后，必须同步更新 `desktop/src/adapters/tauri/commands/baseline_commands.txt`，否则 `baseline_tests.rs` 会失败。
3. **Cargo 编译与测试陷阱**：
   - 运行 Rust 测试时必须带 **`TMPDIR=/tmp`** 且始终使用 **`--workspace`**（`TMPDIR=/tmp pnpm rust:test`）。
   - 原因：若沙盒默认 `TMPDIR` 落在 `$HOME` 下，路径规范化会将其折叠为 `~/` 导致 8 个无关路径测试失败；若改用 `-p asset_core` 会因 feature unification 不同触发全量依赖重编。
4. **前端架构边界测试（`frontend/src/architectureBoundaries.test.ts`）**：
   - 严禁在 `ConversationsPage.tsx` 中引入裸 `setSelected*` / `setSessionView(` / `setActiveSearchTarget(`（必须走 `useConversationsController`）。
   - 严禁使用裸 Tailwind `truncate` / `line-clamp-*`（必须用 `<TruncatedText>`）。
   - 严禁新增裸原生 `title=` 属性；若删除或移动已有 `title=`，必须同步更新 `scripts/native-title-baseline.json`。
   - 遵守 AssetIWeave UI（ADR-0009）：控件禁用 `rounded-sm`/`rounded-md`，禁用硬编码原始色值。
5. **Rust 测试文件组织**：新增或大幅改动的 Rust 单测必须放在同级 `*_tests.rs` 中，不得往业务文件里内联堆砌测试。
6. **严禁越界触碰 Out of Scope**：本 Spec 严禁新增 `prompt_kind` / `prompt_tag` 字段，严禁修改 `builtin-assets/adapters/` 下任何适配器代码，严禁修改 `backend/asset_core/migrations/` 下任何 SQL 文件。

### 3. Exact Symbol & Contract Rename Map（精确重命名对照表）

#### 3.1 Rust Domain / Read Models / Params (`backend/asset_core`)

| 旧符号 / 字段 / 常量 | 新符号 / 字段 / 常量 | 所在文件（主定义） |
|---|---|---|
| `ConversationQuestion` | **删除** | `domain/conversations/mod.rs` |
| `ConversationQuestionTurn` | **删除** | `domain/conversations/mod.rs` |
| `ConversationGroupingOrigin` | **删除** | `domain/conversations/mod.rs` |
| `derive_question_id_from_turn` / `derive_question_id_from_turn_id` / `derive_turn_id_from_question_id` | **删除** | `domain/conversations/grouping.rs` / `id.rs` |
| `ConversationQuestionDetail` | `ConversationTurnDetail { pub turn: ConversationTurn, pub parts: Vec<ConversationPart>, pub projected_content_nodes: Vec<ConversationContentNode> }` | `domain/conversations/read_models.rs` |
| `ConversationSessionDetail.questions` | `ConversationSessionDetail.turns: Vec<ConversationTurnDetail>` | `domain/conversations/read_models.rs` |
| `ConversationSessionListItem.question_count` | **删除**（仅保留 `turn_count`） | `domain/conversations/read_models.rs` |
| `ConversationSessionListItem.latest_user_prompt` / `window_start_user_prompt` / `window_end_user_prompt` | `latest_prompt` / `window_start_prompt` / `window_end_prompt` | `domain/conversations/read_models.rs` |
| `ConversationContentNode.question_id` & `ConversationContentNodeLocator.question_id` | **删除**（保留 `turn_id`, `part_id`, `node_order`） | `domain/conversations/projection/nodes.rs` |
| `ConversationBlockLocator.question_id` | **删除**（保留 `turn_id`） | `domain/conversations/read_models.rs` |
| `ConversationSearchCardType::question()` (`"question"`) | `ConversationSearchCardType::prompt()` (`"prompt"`) | `domain/conversations/read_models.rs` |
| `ConversationSearchScope.include_questions` | `ConversationSearchScope.include_prompts` | `domain/conversations/read_models.rs` |
| `ConversationSearchHit.{question_id, question_index, question_title}` | `turn_id: String`, `turn_index: usize`, `prompt_title: String` | `domain/conversations/read_models.rs` |
| `ConversationMutationResult.{affected_question_ids, questions}` | 若已无写路径调用方则检查并删除；若仍被保留则改为 `affected_turn_ids`, `turns` | `domain/conversations/read_models.rs` |
| `ConversationOutlineDetailLevel::{Questions, Qa, QaDigest}` | 删除 `Qa` / `QaDigest`；`Questions` → `Prompts`（保留 `Default`, `Prompts`, `Full`） | `domain/conversations/outline.rs` |
| `SessionTurnRow::{Questions, Qa}` & `.question()` & 列名 `"question"` | `SessionTurnRow::{Prompts, Summary}` & `.prompt()` & 列名 `"prompt"` | `domain/conversations/outline_semantics.rs`, `outline_layers.rs` |
| `TurnOutline.user_question` / `CardOutline.turn_user_question` | `TurnOutline.prompt` / `CardOutline.turn_prompt` | `domain/conversations/outline.rs` |
| `SEARCH_CORPUS_POLICY_VERSION = 1` | `SEARCH_CORPUS_POLICY_VERSION = 2` | `domain/conversations/search_corpus.rs` |
| `ConversationQuestionListParams` / `ConversationQuestionGetParams` | `ConversationTurnListParams` / `ConversationTurnGetParams { pub turn_id: String }` | `application/conversations/params.rs` |
| `ConversationBlockListParams.question_id` | `ConversationBlockListParams.turn_id` | `application/conversations/params.rs` |
| `ConversationSessionExportParams.question_ids` | `ConversationSessionExportParams.turn_ids` | `application/conversations/params.rs` |
| `ConversationSearchParams.include_questions` | `ConversationSearchParams.include_prompts` | `application/conversations/params.rs` |
| `AppService::list_conversation_questions` / `get_conversation_question` | `AppService::list_conversation_turns` / `get_conversation_turn` | `application/conversations/conversation_records/turns.rs`（由 `questions.rs` 重命名） |
| Export JSON 返回字段 `"question_count"` | `"turn_count"` | `application/conversations/conversation_records/export.rs` |

#### 3.2 Tantivy Search Schema & Memory Recall (`backend/asset_core`)

| 旧符号 / 字段 | 新符号 / 字段 | 所在文件 |
|---|---|---|
| `ConversationSearchSchema.question_id` | **删除**（已有 `turn_id`） | `infrastructure/search/conversation/schema.rs` |
| `question_title_zh` / `question_title_en` / `question_title_ngram` | `prompt_title_zh` / `prompt_title_en` / `prompt_title_ngram` | `infrastructure/search/conversation/schema.rs` |
| `ConversationSearchIndexDocumentRow.{question_id, question_title}` | 删除 `question_id`，`question_title` → `prompt_title`；prompt 文档 `card_kind = "prompt"`, `block_id = "{turn_id}-prompt"` | `store/conversations/search_index_documents.rs` |
| `MemoryRecallQuestionRef` / `list_memory_recall_question_refs_sqlx` / `load_recall_parts_for_questions_sqlx` | `MemoryRecallTurnRef` / `list_memory_recall_turn_refs_sqlx` / `load_recall_parts_for_turns_sqlx`（直接查 `t.id AS turn_id`，删掉双向 `derive_*` 转换） | `store/memory/memory_recall_query_repo.rs` |
| `RecentMemorySession.question_count` | **删除**（仅保留 `turn_count`） | `application/memory/recent/recent.rs`, `domain/memory/` |
| `MemoryRecallSessionReference.question_id` / `MemoryRecallContentReference.question_id` / `MemoryRecallSearchHit.{question_id, question_index}` | 改为 `turn_id` / `turn_index`（历史 JSON 结构体字段**必须保留 `#[serde(alias = "questionId", alias = "question_id")]`**） | `domain/memory/`, `application/memory/memory_search.rs`, `memory_recall_workflow.rs` |

#### 3.3 Desktop Tauri / Engine & CLI (`desktop/`, `backend/cli/`)

| 旧命令 / 参数 | 新命令 / 参数 | 所在文件 |
|---|---|---|
| Tauri `list_conversation_questions` / `get_conversation_question` | `list_conversation_turns` / `get_conversation_turn` | `desktop/src/adapters/tauri/commands/conversations/search.rs`, `mod.rs`, `baseline_commands.txt` |
| Engine RPC `question_id` / `question_ids` / `include_questions` | `turn_id` / `turn_ids` / `include_prompts` | `desktop/src/adapters/engine/registry/conversations/sessions.rs`, `desktop/src/lib.rs` + 运行 `pnpm gen:surface-matrix` |
| CLI `aiwc conversation outline --questions` | `--prompts`（不留 `--questions` 别名） | `backend/cli/src/args/conversation.rs` |
| CLI `aiwc conversation outline --qa` / `--qa-digest` | **删除** | `backend/cli/src/args/conversation.rs` |
| CLI `conversation list` 表头 `"LATEST USER PROMPT"` | `"LATEST PROMPT"` | `backend/cli/src/render/conversation.rs`, `backend/cli/src/view_models/mod.rs` |

#### 3.4 Frontend (`frontend/src/`)

| 旧符号 / Key / 组件 | 新符号 / Key / 组件 | 所在文件 |
|---|---|---|
| `ConversationQuestion`, `ConversationQuestionTurn`, `ConversationQuestionDetail`, `ConversationGroupingOrigin` | 删除；新增 `ConversationTurnDetail { turn, parts, projected_content_nodes }` | `frontend/src/types/index.ts` |
| `ConversationSessionDetail.questions` / `ConversationSessionListItem.question_count` | `ConversationSessionDetail.turns: ConversationTurnDetail[]` / 删除 `question_count` | `frontend/src/types/index.ts` |
| `ConversationSearchHit.{question_id, question_index, question_title}` / `ConversationSearchScope.include_questions` | `{turn_id, turn_index, prompt_title}` / `include_prompts` | `frontend/src/types/index.ts` |
| `listConversationQuestions` / `getConversationQuestion` | `listConversationTurns` / `getConversationTurn` | `frontend/src/services/conversations.ts` |
| `selectedQuestionId` / `selectedQuestionIds` / `selectQuestion` / `toggleQuestionSelection` / `reconcileQuestionSelection` | `selectedTurnId` / `selectedTurnIds` / `selectTurn` / `toggleTurnSelection` / `reconcileTurnSelection` | `frontend/src/hooks/conversations/useConversationsController.ts` |
| `ConversationExportMode = "session" \| "questions"` / `ConversationQuestionSortBy` | `"session" \| "turns"` / `ConversationTurnSortBy` | `frontend/src/hooks/conversations/useConversationsController.ts` |
| `includeQuestions` / `committedIncludesQuestions` / `draftIncludeQuestions` / `onQuestionToggle` | `includePrompts` / `committedIncludesPrompts` / `draftIncludePrompts` / `onPromptToggle` | `ConversationSearchProvider.tsx`, `useConversationsController.ts`, `useConversationSearchDraftFilters.ts`, `ConversationSearchDialog.tsx`, `ConversationContentSearchResults.tsx`, `ConversationSearchFilterBar.tsx` |
| `countHitsByKind().questionCount` / `ConversationSearchFilterBarProps.questionCount` | `promptHitCount` | `conversationSearchHelpers.tsx`, `ConversationContentSearchResults.tsx`, `ConversationSearchFilterBar.tsx` |
| `SessionQuestionWorkspace` / `QuestionListItem` / `QuestionListItemSkeleton` / `QuestionListToggleButton` / `QuestionPreview` | `SessionTurnWorkspace` / `TurnListItem` / `TurnListItemSkeleton` / `TurnListToggleButton` / `TurnPreview` | `frontend/src/pages/conversations/ConversationsPage.tsx` |
| `ConversationQuestionListSkeleton` | `ConversationTurnListSkeleton` | `frontend/src/components/conversations/ConversationSkeleton.tsx` |
| `ConversationExportDialogProps.questionCount` | `turnCount` | `frontend/src/components/conversations/ConversationExportDialog.tsx` |
| `conversationQuestionTitle` / `conversationQuestionPreview` | `conversationTurnTitle` / `conversationTurnPreview` | `frontend/src/utils/conversationProjection.ts` |
| `ConversationNavigationTarget.questionId` | `turnId` | `frontend/src/router/navigationTargets.ts`, `AppRouter.tsx` |
| i18n `conversation.question.*` / `conversation.questionSidebar.*` / `conversation.search.card.question` / `conversation.navigation.questionMissing` | `conversation.turn.*` / `conversation.turnSidebar.*` / `conversation.search.card.prompt` / `conversation.navigation.turnMissing`（并删除死 key `conversation.question.searchPlaceholder`, `conversation.question.searchSubmit`, `memory.recent.questions`） | `frontend/src/i18n/resources/{zh,en}/{conversations,memory}.ts` |

### 4. Phased Implementation Plan（按阶段严格串行执行，每阶段必过门禁）

#### Phase 1：Rust Domain & Store 层去 `Question` 壳（`backend/asset_core`）

1. **领域模型 (`domain/conversations/`)**：
   - `mod.rs`：删除 `ConversationQuestion`、`ConversationQuestionTurn`、`ConversationGroupingOrigin`；保持 `ConversationTurn.prompt` 的 `#[serde(alias = "user_text")]`（及 `NormalizedConversationTurn` 保持接受 `user_text` 与 `prompt` 别名）。
   - `grouping.rs` & `id.rs`：移除所有 `derive_question_id_*` / `derive_turn_id_from_question_id` 函数；`grouping.rs` 简化为把历史伪轮次（`is_subagent()` / `is_continuation()` / `parent_turn_id.is_some()`）归并到前一个主 `ConversationTurn` 下的轻量 helper `fold_legacy_pseudo_turns`。
   - `projection/nodes.rs`：移除 `ConversationContentNode` 与 `ConversationContentNodeLocator` 中的 `question_id` 字段。
   - `read_models.rs`：按 3.1 节更新 `ConversationSearchCardType`、`ConversationSessionListItem`、`ConversationTurnDetail`、`ConversationSessionDetail`、`ConversationBlockLocator`、`ConversationSearchScope`、`ConversationSearchHit`。
   - `outline.rs` / `outline_semantics.rs` / `outline_layers.rs`：按 3.1 节清理 `Questions`/`Qa`/`QaDigest`、改列名为 `"prompt"`、改 `user_question`/`turn_user_question` 为 `prompt`/`turn_prompt`。
   - `search_corpus.rs`：将 `SEARCH_CORPUS_POLICY_VERSION` 从 `1` 提升到 `2`。
2. **存储读路径 (`store/conversations/`)**：
   - `projection.rs` & `sessions.rs` & `content_details.rs` & `web_record_repo/`：
     - `load_conversation_turn_details_for_session_sqlx` 直接返回 `Vec<ConversationTurnDetail>`；历史伪轮次的 `parts` 仍并入所属主轮次再投影 `projected_content_nodes`，伪轮次本身不作为顶层 `ConversationTurnDetail` 输出。
     - 删除 `resolve_conversation_question_id_prefix_sqlx`，统一调用 `resolve_conversation_turn_id_prefix_sqlx`。
     - `sessions.rs` 与 `web_record_repo/list.rs`：移除 `question_count` 赋值，将 `latest_user_prompt` / `window_*_user_prompt` 改为 `latest_prompt` / `window_*_prompt`。
   - `block_details.rs`：
     - `list_conversation_block_locators_sqlx` 入参改为 `turn_id: &str`，Prompt 块生成 `block_id = format!("{}-prompt", turn.id)`、`kind = "prompt"`。
     - `load_conversation_block_detail_sqlx` 同时识别 `block_id.strip_suffix("-prompt").or_else(|| block_id.strip_suffix("-question"))`（向后兼容历史引用）。
   - `search_cards.rs` & `search_records.rs`：删除 `load_search_question_groups_sqlx`，直接按 session 读取 turns（按 `turn_index` 排序），`include_questions` → `include_prompts`，Prompt 命中产出 `card_type = ConversationSearchCardType::prompt()`、`turn_id`、`turn_index`、`prompt_title`、`block_id = "{turn_id}-prompt"`。

#### Phase 2：Tantivy 搜索索引 & Memory 领域适配（`backend/asset_core`）

1. **Tantivy 搜索 (`infrastructure/search/conversation/` & `store/conversations/search_index_documents.rs`)**：
   - `schema.rs`：删除 `question_id`，将 `question_title_zh`/`en`/`ngram` 改为 `prompt_title_zh`/`en`/`ngram`。
   - `ownership.rs` & `storage.rs`：检查旧索引代际打开时的兼容性；提升 `SEARCH_CORPUS_POLICY_VERSION = 2`（以及若需要提升 `INDEX_OWNER_SCHEMA_VERSION`），确保旧字段名的磁盘索引不会被打开而是自动触发受控整代重建。
   - `engine.rs`、`query_builder.rs`、`search_index_documents.rs`：移除 `question_id`，`document_kind` / `card_kind` 统一使用 `"prompt"`（不再写入 `"question"`），标题字段改写 `prompt_title`。
2. **Memory 模块 (`domain/memory/`, `store/memory/`, `application/memory/`)**：
   - `store/memory/memory_recall_query_repo.rs`：重命名 `MemoryRecallTurnRef`、`list_memory_recall_turn_refs_sqlx`、`load_recall_parts_for_turns_sqlx`，直接查 `t.id AS turn_id`、`turn_index`，删除所有 `derive_question_id_from_turn` / `derive_turn_id_from_question_id`。
   - `domain/memory/` & `application/memory/`：`RecentMemorySession` 删除 `question_count`；Recall 引用结构体改用 `turn_id` / `turn_index` 并为持久化 JSON 字段加 `#[serde(alias = "questionId", alias = "question_id")]`。

#### Phase 3：Application 服务、Desktop Tauri/Engine & Surface Matrix

1. **`backend/asset_core/src/application/conversations/`**：
   - `params.rs`：按 3.1 节更新所有参数结构体。
   - 重命名 `conversation_records/questions.rs` → `conversation_records/turns.rs`（`list_conversation_turns`、`get_conversation_turn`），更新 `conversation_records/mod.rs`。
   - `export.rs` & `export_raw.rs`：按 `turn_ids` 过滤导出，返回 JSON 中的 `"question_count"` 改为 `"turn_count"`。
   - `outline.rs`：移除 `Questions`/`Qa`/`QaDigest` 旧分支，支持 `Default`、`Prompts`、`Full` 与 `--layer`；批量降级内部函数改为基于 L1 `Summary`（500 字截断）。
2. **`desktop/src/`**：
   - `adapters/tauri/commands/conversations/search.rs` & `mod.rs` & `baseline_commands.txt` & `conversations_tests.rs`：命令重命名为 `list_conversation_turns` / `get_conversation_turn`。
   - `adapters/engine/registry/conversations/sessions.rs`、`memory.rs`、`desktop/src/lib.rs`：参数改为 `turn_id` / `turn_ids` / `include_prompts`。
   - 执行 **`pnpm gen:surface-matrix`** 自动重新生成 `desktop/src/adapters/engine/surface_mapping.rs` 与 `agent-docs/generated/surface-matrix.md`。

#### Phase 4：CLI (`backend/cli/`)、内置文档/Skill (`builtin-assets/`) & `CONTEXT.md`

1. **`backend/cli/`**：
   - `args/conversation.rs`：`ConversationOutlineArgs` 删除 `--qa`、`--qa-digest`，将 `--questions` 改为 `--prompts`（无旧别名）；更新 `help` 描述，列名改为 `[index, turn_id, prompt, ...]`。
   - `render/conversation.rs` & `view_models/mod.rs`：表头 `"LATEST USER PROMPT"` → `"LATEST PROMPT"`；`latest_user_prompt` / `window_*_user_prompt` → `latest_prompt` / `window_*_prompt`。
   - `service/mod.rs`：`include_questions` → `include_prompts`。
2. **`CONTEXT.md`、`builtin-assets/`、`docs/`**：
   - `CONTEXT.md`：删除「语义问题（Conversation Question）」条目；更新「内容节点（Content Node）」溯源为 `Turn、Part 和节点顺序`；在「交互轮次（Conversation Turn）」中补充中性 `Prompt`（轮次起始触发输入）的明确说明。
   - `builtin-assets/affordance/conversation.md`：更新 `outline` 列序为 `[index, turn_id, prompt, activities, cards, answer?, started_at]`，移除 `--questions`/`--qa`/`--qa-digest`，记录 `--prompts`/`--full`/`--layer`。
   - `builtin-assets/skills/assetiweave-memory/SKILL.md` & `assetiweave-memory-generation/SKILL.md`：`turns.columns` 中 `"question"` → `"prompt"`，同步更新列说明与 `--prompts`/`--full`/`--layer` 文档。
   - `builtin-assets/skills/assetiweave-conversation-organizer/{SKILL.md,assetiweave.skill.json}` & `builtin-assets/skills/assetiweave-conversation-recall/{SKILL.md,assetiweave.skill.json}`：清除已失效的 `conversation.question.{list,get,merge,split}` 与 `question_id` / `--kind question`，对齐当前 `aiwc conversation outline` / `search` / `turn_id` / `prompt` 契约。
   - `docs/user-guides/cli-user-guide.md`：同步更新 `outline` 示例。
3. **Phase 1–4 后端门禁检查**：
   - 更新所有受影响的 Rust 与 CLI 测试，运行 `pnpm gen:surface-matrix` 与 `TMPDIR=/tmp pnpm rust:fmt && TMPDIR=/tmp pnpm rust:clippy && TMPDIR=/tmp pnpm rust:test`。

#### Phase 5：前端 Types / Services / Controller / Router 收口（`frontend/src/`）

1. **`types/index.ts`、`types/memory.ts`、`schemas/memory.ts`**：按 3.4 节删除 `Question` 类型与 `question_count`，切换 `ConversationTurnDetail`、`turns[]`、`include_prompts`、`turn_id`/`turn_index`/`prompt_title`。
2. **`services/conversations.ts`**：更新 `listConversationTurns` / `getConversationTurn` / `exportConversationSession` (`turn_ids`) / `searchConversationRecords` (`include_prompts`) 及离线兜底 Mock 数据（`fallbackSessions`, `fallbackSessionDetail`, `fallbackWebSessionDetail`）。
3. **`hooks/conversations/useConversationsController.ts` & `app/backgroundTasks/ConversationSearchProvider.tsx` & `useConversationSearchDraftFilters.ts`**：按 3.4 节全面重命名状态、回调与搜索筛选变量（`Turn` + `Prompt`）。
4. **`router/navigationTargets.ts`、`router/AppRouter.tsx`、`components/memory/MemoryRecallWorkspace.tsx`、`components/memory/recent/recentModel.ts`**：切换为 `turnId` 定位，移除 `questionId`。

#### Phase 6：前端页面、去套娃、i18n 文案与内置手册（`frontend/src/`）

1. **右侧正文去套娃 & 中性 `Prompt`（`ConversationsPage.tsx`, `ConversationTurn.tsx`）**：
   - `ConversationsPage.tsx`：重命名 `SessionTurnWorkspace`、`TurnListItem`、`TurnListItemSkeleton`、`TurnListToggleButton`、`TurnPreview`、`preferredConversationTurnId`。
   - **拆掉 `TurnPreview` 内多余的外层 `VirtualizedCollection`**：每个 `TurnPreview` 只接收单个 `turnDetail: ConversationTurnDetail`，直接渲染 `<ConversationTurn />`（保留 `ConversationContentCards` 内部卡片级虚拟化，以及 `activeBlockId` 自动 `scrollIntoView` 定位与聚焦）。
   - 左侧栏序号 `#N` 统一使用 **`turnDetail.turn.turn_index + 1`**（与搜索预览 `Turn #{activeHit.turn_index + 1}`、子代理回跳面包屑完全一致，彻底消除三套序号打架）。
   - 子代理返回父会话（`focusTurn`）直接按 `turnId` / `turnIndex` 调用 `onTurnSelect(targetTurn.turn.id)`，不再做两层反查。
   - `resolveConversationNavigationTarget` 直接在 `session.turns` 上匹配 `turn.id`、`${turn.id}-prompt`、兼容旧 `${turn.id}-question`、`turn_index`、`T{n}` 与 `projected_content_nodes`。
   - `ConversationTurn.tsx`：直接消费 `turnDetail: ConversationTurnDetail`；`promptBlockId = "${turn.id}-prompt"`；顶部标题使用 `t("conversation.turn.prompt")`（中文/英文均显示中性 **`Prompt`**，不再显示「用户问题」/ `User prompt`）。
2. **搜索组件 & 其他组件**：
   - `ConversationSearchFilterBar.tsx`、`ConversationContentSearchResults.tsx`、`conversationSearchHelpers.tsx`、`ConversationSearchCardItem.tsx`、`ConversationSearchHitPreview.tsx`：全面切换 `cardType="prompt"`、`promptHitCount`、`Turn #{activeHit.turn_index + 1}`、`activeHit.prompt_title`、关联上下文标签显示中性 `Prompt`。
   - `ConversationExportDialog.tsx`、`ConversationSkeleton.tsx`、`conversationProjection.ts`、`conversationSubagents.ts`：按 3.4 节完成重命名与 `question_id` 清理。
3. **i18n 与内置手册**：
   - `frontend/src/i18n/resources/zh/conversations.ts`：
     - 外层整轮统一使用中文 **「轮次」**（`conversation.toolbar.turns = "轮次"`、`conversation.column.turns = "轮次"`、`conversation.toolbar.sort.turnCount = "按轮次数"`、`conversation.session.turnCountChip = "{{count}} 个轮次"`、`conversation.app.summary = "{{sessions}} 个 Session · {{turns}} 个轮次"`、`conversation.project.summary = "{{sessions}} 个 Session · {{turns}} 个轮次"`、`conversation.export.scopeSession = "当前 Session，共 {{count}} 个轮次"`、`conversation.export.scopeTurns = "{{count}} 个轮次"`、`conversation.status.exportedSelected = "已导出 {{count}} 个轮次 Markdown"`、`conversation.turnSidebar.collapse = "收起轮次列表"`、`conversation.turnSidebar.expand = "展开轮次列表"`、`conversation.navigation.turnMissing = "Session 已打开，但对应轮次不存在。"`、`conversation.navigation.blockMissing = "轮次已打开，但对应卡片已变化或不可用。"`、同步摘要 `"共写入 {{turns}} 个轮次"`、浏览副标题 `"先从 APP 进入 Session，再在独立工作区中浏览每个轮次的 Prompt 与完整回复详情。"`）。
     - 起始输入块统一中性 **`Prompt`**（`conversation.turn.prompt = "Prompt"`、`conversation.turn.copyPrompt = "复制 Prompt"`、`conversation.search.card.prompt = "Prompt"`）。
     - 删除死 key：`conversation.question.searchPlaceholder`、`conversation.question.searchSubmit`。
   - `frontend/src/i18n/resources/en/conversations.ts`：外层整轮统一 **`Turn` / `Turns`**；起始输入统一 **`Prompt`**（`Prompt` / `Copy prompt`）；删除上述 2 个死 key。
   - `frontend/src/i18n/resources/{zh,en}/memory.ts`：删除死 key `memory.recent.questions`。
   - `frontend/src/manuals/registry.ts`：同步更新手册并删除废弃的 `questions` 与 `merge/split` 描述；若有变动原生 `title=` 同步更新 `scripts/native-title-baseline.json`。
4. **同步更新前端全部相关测试**：更新 `ConversationsPage*.test.tsx`、`ConversationTurn.test.tsx`、`ConversationSearchDialog.test.tsx`、`useConversationsController.test.tsx`、`ConversationSearchProvider.test.tsx`、`conversationSubagents.test.ts`、`AppRouter.test.tsx`、`Memory*.test.tsx`、`RenderingDiagnosticPage.tsx`、`conversationRenderingStressFixture.ts`、`services/conversations.test.ts` 等。

---

## Testing Decisions

- **什么构成好测试**：所有测试只断言外部可观察契约与渲染结果——API/IPC DTO 形状与向后兼容反序列化、CLI JSON 输出骨架与参数解析、Tantivy 检索命中与代际重建、React 用户交互与无障碍标签、架构边界守卫捕获率——严禁断言内部私有 helper 实现细节。
- **核心测试接缝（Testing Seams） & 先例（Prior Art）**：
  - **Rust Domain / Store / Search / Memory 接缝**：`grouping_tests.rs`、`outline_semantics_tests.rs`、`schema_tests.rs`、`engine_tests.rs`、`conversation_repo_tests.rs`（含历史 `-question` 块后缀兼容与伪轮次折叠用例）、`web_record_repo_tests.rs`、`memory_recall_query_repo_tests.rs`、`memory_search_tests.rs`（含历史 `questionId` JSON 反序列化兼容）。
  - **Application / Tauri / CLI 契约接缝**：`sessions_tests.rs`、`search_tests.rs`、`outline_tests.rs`、`application/tests.rs`、`desktop` 的 `baseline_tests.rs` & `conversations_tests.rs`、`backend/cli/tests/cli_tests.rs`（`--prompts`、删除 `--qa`/`--qa-digest`、矩阵列 `"prompt"`、`LATEST PROMPT`）。
  - **前端与边界守卫接缝**：`ConversationsPage*.test.tsx`、`ConversationTurn.test.tsx`、`ConversationSearchDialog.test.tsx`、`useConversationsController.test.tsx`、`ConversationSearchProvider.test.tsx`、`conversationSubagents.test.ts`、`AppRouter.test.tsx`、`Memory*.test.tsx`、`architectureBoundaries.test.ts`、`pnpm guards:test`。
- **终验门禁（必须全部绿灯）**：
  1. 零残留扫描（仅允许明确的兼容注释/别名、历史 migration SQL 与 `builtin-assets/history/` changelog）：
     ```bash
     rg -n "ConversationQuestion|question_count|user_question|latest_user_prompt|window_start_user_prompt|window_end_user_prompt|selectedQuestionId|SessionQuestionWorkspace|QuestionPreview|QuestionListItem|includeQuestions|include_questions|qa_digest|--qa\b|--questions\b" backend/ desktop/src/ frontend/src/ builtin-assets/
     ```
  2. Surface Matrix 与守卫：
     ```bash
     pnpm gen:surface-matrix --check && pnpm guards:test
     ```
  3. Rust 全量门禁：
     ```bash
     set -o pipefail && export TMPDIR=/tmp && pnpm rust:fmt && pnpm rust:clippy && pnpm rust:test 2>&1 | cat
     ```
  4. 前端全量门禁：
     ```bash
     pnpm typecheck && pnpm lint && pnpm test && pnpm build && pnpm knip
     ```
  5. CLI 契约冒烟：验证 `aiwc conversation outline --help` 仅展示 `--prompts`、`--full`、`--layer`，以及 `--layer outline --format json` 输出 `columns = ["index", "turn_id", "prompt", "answer", "started_at"]`。

---

## Out of Scope

- 严禁修改 `backend/asset_core/migrations/` 下的任何历史 SQL 迁移文件或新增数据库迁移。
- 严禁修改 `builtin-assets/adapters/` 下的任何官方适配器 JS 源码（归属 [Spec 02 / #294](https://github.com/util6/assetiweave/issues/294)）。
- 严禁新增 `prompt_kind` / `prompt_tag` 字段或系统 XML 提示词识别与折叠 UI（归属 [Spec 02 / #294](https://github.com/util6/assetiweave/issues/294)）。
- 严禁改动 `Agent Workspace`（`AgentSessionView`）或 `Memory Recall` 自身实时对话会话模型的命名。

---

## Further Notes

- **运行单个 Vitest 测试提醒**：务必使用 `npx vitest run --config frontend/vite.config.ts <path>`（不要用 `pnpm test -- <filter>`，脚本传参会导致跑全量 191 个测试文件）。
- **运行 Rust 测试提醒**：必须显式携带 `TMPDIR=/tmp` 且运行 `--workspace`，避免沙盒默认临时目录位于 `$HOME` 触发路径 `~/` 折叠误报以及单 crate feature 差异重编译。
- **与 [#292](https://github.com/util6/assetiweave/issues/292)（前端移除 Zod）的协同**：如果执行本 Spec 时 #292 已经合并，`frontend/src/schemas/memory.ts` 及 `schemas/memory.test.ts` 会已被删除，Phase 5 中跳过该目录即可。
- **与 Spec 02（[#294](https://github.com/util6/assetiweave/issues/294)）的衔接**：Spec 02 严格依赖本 Spec 先把全栈收口为 `Turn` + 中性 `Prompt`。
