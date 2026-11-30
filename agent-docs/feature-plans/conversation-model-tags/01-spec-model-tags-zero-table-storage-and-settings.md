# Spec 01：零新表模型标签存储、全量模型台账收录与模型价格页打标闭环

> **GitHub Issue**：[#301](https://github.com/util6/assetiweave/issues/301)（`enhancement`、`ready-for-agent`）  
> **执行受众**：面向 Flash / `implement` 执行流水线的确定性实施规格书。  
> **前置基线**：已完成 [#293](https://github.com/util6/assetiweave/issues/293)（全栈 `Turn` + 中性 `Prompt` 收口）与 [#294](https://github.com/util6/assetiweave/issues/294)（Adapter XML 系统提示词分类与 `prompt_kind = "system"`）。  
> **配套后续 Spec**：本 Spec 合并落地后，再执行 [`02-spec-model-tags-conversation-discovery.md`](./02-spec-model-tags-conversation-discovery.md)（[#302](https://github.com/util6/assetiweave/issues/302)，会话列表与详情左栏模型标签展示及高价值轮次筛选）。

---

## Problem Statement

当前 Agent 工作流普遍采用「高价值、更聪明的模型做规划，低成本模型做执行」的分层协作模式，因此包含规划模型的 Session 与 Turn 回看价值最高。从会话正文自动判断对话价值准确率低且成本高，但仓库现有的本地模型资费体系已经能够通过 `LocalPricingResolver` 将不同宿主原始写法自动归并到唯一规范底座模型 `base_model_id`。

目前要把这套能力用于模型价值标记，存在以下三个具体缺口：
1. **缺少标签词典与模型打标持久化**：`local_model_pricing`（按 `(tenant_id, base_model_id)` 唯一）与 `model_pricing_metadata`（租户级 KV）尚未承载自定义模型标签（名称、语义色、展示优先级）及其与规范底座模型的关联。
2. **本地模型池尚未收录“无 Token 用量”模型与网页记录模型**：`usage_turn_repo::load_distinct_usage_provider_models_sqlx` 与 `conversation_sync_pipeline::price_newly_synced_usage_models` 目前仅查询 `conversation_turns.usage_json IS NOT NULL`，导致部分老数据、无用量上报适配器及 `web_record_turns` 中带有 `model` 字段的模型无法出现在「本地模型资费设置」页中进行统一打标。
3. **模型价格设置页缺少标签管理与底座打标入口**：用户在查看模型单价的同一页面中，尚不能新建/编辑/排序/删除自定义标签，也无法直观为已归并的规范底座模型勾选或取消多标签。

---

## Solution

采用**「零新表、复用现有台账与归并引擎」**的极简架构，做到 **0 新表、仅 1 个增量列 + 2 个覆盖索引、Rust 单一归并权威、AssetIWeave UI 合规**：

1. **零新表持久化结构（1 份 SQLite migration）**：
   - 在 `local_model_pricing` 增加稀疏列 `tag_ids_json TEXT`（未打标为 `NULL`，已打标存稳定 `tag_id` 字符串数组 JSON），并在 `conversation_turns` 与 `web_record_turns` 上补充 `(tenant_id, session_id, model)` 部分覆盖索引。
   - 标签词典直接复用 `model_pricing_metadata` 表（固定 `key = 'model_tags_v1'`），以有序 JSON 数组存储 `[{ id, name, colorTone }]` —— **数组下标直接代表展示与聚合优先级**，不引入冗余 `sort_order` 列。
2. **复用 `LocalPricingResolver` 第一阶段身份归并（按规范底座打标）**：
   - 抽取 `LocalPricingResolver::resolve_base_model_id(raw_model)`，所有原始模型名统一经过「`ignore` → 无标签、`rebind` → 目标底座、`auto(Some(base))` → 派生底座、`auto(None)` 脏文本 → 无标签、未入账本 → `canonical_base_model(raw)`」单一口径归并。
   - 保持 `LocalPricingRow::is_effective()` 仅看价格覆盖或参考价，确保给只走内置 `bundled` 价或未定价的底座打标后，计费回落行为 100% 保持原样，不将模型误判为免费。
   - 更新 `conversation_pricing_calibration::converge_pricing_rows_sqlx`，在折叠删除历史非规范行前把组内 `tag_ids` 并集写回规范底座，防止校准删行丢标签。
3. **无损扩展本地模型发现范围**：
   - 保留 `load_distinct_usage_provider_models_sqlx` / `load_usage_provider_models_for_sessions_sqlx` 原样专供计费与用量查询；新增 `load_distinct_observed_provider_models_sqlx` 与 `load_observed_provider_models_for_sessions_sqlx` 覆盖 `conversation_turns`（含 `usage_json IS NULL`）与 `web_record_turns` 全部非空 `model`。
   - 目录查看改读 `load_distinct_observed_provider_models_sqlx`，同步收尾对无用量模型与网页记录只写入 `local_model_bindings` (`auto`) 台账而不触发无意义查价。
4. **前端模型价格设置页打标闭环**：
   - 在 `ConversationPricingSettingsPanel` 中新增「模型标签管理条」（CRUD、语义色调选择、上移/下移优先级、事务级级联删除）及 `ModelTagEditorDialog`（`DialogFrame`）。
   - 在 `ModelPricingTable` 新增「标签」列与 `ModelTagCell`，支持快速多选勾选/取消底座标签、搜索框按标签名筛选，并清晰提示同底座原始写法同步生效；对已忽略/未归并脏文本禁用打标并引导先改绑底座。

---

## User Stories

1. 作为经常混用高价规划模型与低价执行模型的用户，我希望能在「模型价格设置」页直接创建、编辑、删除自定义模型标签（如「规划」「主力」「执行」），并调整标签的展示优先级顺序，以便后续在混合模型的会话中让高价值标签总是排在最前。
2. 作为追求视觉一致性与维护简单性的用户，我希望模型标签从仓库统一的 6 种语义色调（`primary`、`update`、`create`、`remove`、`conflict`、`neutral`）中选择颜色，随深浅色主题与皮肤自动适配，不产生刺眼硬编码色块。
3. 作为跨多平台使用同一款模型的用户，我希望把标签打在「规范底座模型（`base_model_id`）」上，使不同日期后缀、不同宿主写法（如 `Claude Opus 4.6 (High)`、`claude-opus-4-6-20260205`）以及手动 `rebind` 的别名一次打标全部自动共用。
4. 作为本地会话与网页记录并用的用户，我希望所有带 `model` 字段的本地轮次（即使没有上报 Token `usage_json`）以及网页记录里携带的模型名都能进入模型列表并支持打标，同时不会因为没有价格而生成假费用。
5. 作为给免费/内置报价模型或未定价模型打标的用户，我希望打标后不会覆盖原本的参考价/内置价回落逻辑，更不会被误算成“价格锁定为免费 ¥0.00”。
6. 作为长期使用仓库的数据维护者，我希望不增加任何 SQLite 新表，所有标签定义复用 `model_pricing_metadata`，底座挂载复用 `local_model_pricing.tag_ids_json`，且删除标签时在单个数据库事务内同时清干净所有底座模型上的悬空引用。

---

## Implementation Decisions

### 1. Locked Decisions（全部已拍板，执行时严禁擅自更改）

| 决策项 | 锁定结论 |
|---|---|
| **零新表持久化** | 仅新增 1 份 SQLite migration `20261130000001_local_model_pricing_tags.sql`：在 `local_model_pricing` 增加 `tag_ids_json TEXT`（未打标存 `NULL`），并在 `conversation_turns` / `web_record_turns` 增加 `(tenant_id, session_id, model)` 部分覆盖索引。**严禁新建任何表**，严禁修改任何历史迁移文件。 |
| **词典复用 KV 表** | 标签词典存 `model_pricing_metadata`（`key = 'model_tags_v1'`），值为有序 JSON 数组 `[{"id":"tag_...","name":"...","colorTone":"primary"}]`。**数组下标即展示权重优先级**，不设独立 `sort_order` 列。 |
| **语义色调枚举** | `ModelTagTone` 严格 1:1 绑定 `frontend/src/theme/recipes.ts` 中 `badgeRecipe` 的 6 种合法 tone：`primary \| update \| create \| remove \| conflict \| neutral`（Rust 枚举使用 `#[serde(rename_all = "snake_case")]`）。严禁硬编码 Hex/RGB。 |
| **打标粒度（底座模型）** | 严格按聚合后的规范底座模型 `base_model_id` 打标（选项 A）。严禁把未经 `rebind` / `canonical_base_model` 归并的脏文本（`auto(None)`）或已忽略（`ignore`）原始名写入 `local_model_pricing`。 |
| **多标签 + 优先级排序** | 同一底座支持挂载多个 `tag_id`（选项 A），读时一律按 `model_tags_v1` 词典顺序去重输出并自动过滤不在词典中的失效 `tag_id`。 |
| **模型池覆盖范围** | 全量带非空 `model` 的本地轮次（无论是否有 `usage_json`）+ `web_record_turns` 非空 `model`（选项 A）。现有 `load_distinct_usage_provider_models_sqlx` 与 `load_usage_provider_models_for_sessions_sqlx` 保持原样不变，通过新增 `load_distinct_observed_provider_models_sqlx` / `load_observed_provider_models_for_sessions_sqlx` 隔离计费与发现边界。 |
| **Session 级汇总规则前置** | Spec 01 先在 Domain `model_tags.rs` 固化并单测 **非系统轮优先、全系统轮回退** 的 `aggregate_session_model_tags` 纯函数，供 Spec 02 直接消费。 |
| **桌面专属命令面** | 新增的 5 个标签管理/打标 Tauri 命令沿用现有 `get_model_pricing_catalog` 等定价命令的口径，作为 **Desktop-only Tauri Commands** 列入豁免清单，并刷新 Surface Matrix。 |

### 2. Flash 执行防踩坑红线（Hard Guardrails — 动手前必读）

1. **禁止手改生成文件 + 同步刷新 4 处注册表与 1 条命令**：
   - 新增 Tauri 命令（`list_model_tags`、`upsert_model_tag`、`delete_model_tag`、`reorder_model_tags`、`set_model_tags`）后，**必须同时更新以下 4 处**，缺一都会导致 `baseline_tests` / `transport_tests` / `check:surface-matrix` 失败：
     1. `desktop/src/adapters/tauri/commands/mod.rs`（`tauri::generate_handler![...]` 注册 5 个命令）
     2. `desktop/src/adapters/tauri/commands/baseline_commands.txt`（追加 5 行命令名）
     3. `desktop/src/adapters/engine/transport_tests.rs`（`desktop_only_tauri_methods()` 追加 5 个命令名）
     4. `scripts/surface-matrix-exemptions.txt`（追加 5 个命令名并附简要注释）
   - 然后运行 **`pnpm gen:surface-matrix`** 自动重新生成 `desktop/src/adapters/engine/surface_mapping.rs` 与 `agent-docs/generated/surface-matrix.md`。**严禁手编辑这两个生成文件**。
2. **定价回归红线（`tag_ids_json` 绝不干扰计费）**：
   - `upsert_local_ref_price_sqlx` 与 `upsert_local_override_price_sqlx` 的 `ON CONFLICT DO UPDATE SET` 绝不更新 `tag_ids_json`；
   - 新增的 `upsert_local_model_tag_ids_sqlx` 插入无价打标行时，必须让 `price_locked = 0` 且全部 `ref_*` / `override_*` 保持 `NULL`，且**绝不能**修改 `LocalPricingRow::is_effective()` 的语义，从而保证：
     - 有标签无价格的行在 `conversation_pricing_view.rs` 的 `build_local_pricing_entries` 中只有在没有任何 raw 模型指向时，以「已打标孤儿底座」保留可见（而清空标签的无价空壳行仍隐藏）；
     - 定价计算时依然正常穿透到内置 `bundled` 价或返回未定价，绝不会因为表里多了一行 `price_locked = 0` 而变免费；
     - 在线刷价（`collect_refresh_targets`）只收集有标签的有效规范 `base_model_id`，绝不会因脏文本泄漏而被污染。
3. **Calibration 合并防丢标签**：
   - `backend/asset_core/src/application/conversations/conversation_pricing_calibration.rs` 中 `converge_pricing_rows_sqlx` 是全仓唯一会 `DELETE FROM local_model_pricing` 的路径。合并非规范旧行到规范 `canon` 行并删除旧行之前，必须把组内所有行的 `tag_ids` 做保序并集合并写入 `canon` 行。
4. **前端单测上下文隔离防踩坑（`QueryClientProvider` 可选安全获取）**：
   - 现有 `frontend/src/components/settings/ConversationPricingSettingsPanel.test.tsx` 直接执行 `render(<ConversationPricingSettingsPanel />)`，**外层没有包裹 `QueryClientProvider`**。
   - 若在 `ConversationPricingSettingsPanel.tsx` 中直接使用 `useQueryClient()`，必将在单测中抛出 `No QueryClient set`！
   - 必须通过 `import { useContext } from "react"; import { QueryClientContext } from "@tanstack/react-query"; const queryClient = useContext(QueryClientContext);` 安全读取，仅在 `queryClient` 存在时调用 `void queryClient.invalidateQueries({ queryKey: ["tenant"] })`（或在匹配前缀下失效会话查询），并在面板顶部对 `listModelTags` 同步维护局部状态与 `loadData()`。
5. **前端架构与视觉守卫（`frontend/src/architectureBoundaries.test.ts` & ADR-0009）**：
   - 弹窗必须使用 `<DialogFrame>`，底栏主/次按钮默认使用标准饱满高度（`variant="default"` / `variant="outline"`，`h-10`）。
   - 所有标签徽章使用 `<Badge tone={tag.colorTone} className="rounded-full normal-case tracking-normal">`，控件禁用 `rounded-sm` / `rounded-md`，禁用硬编码原始色值（Hex / RGB / Tailwind 默认调色盘如 `bg-blue-500`）。
   - 长文本截断统一使用 `<TruncatedText>`（严禁裸 `truncate` / `line-clamp-*`），严禁新增裸原生 `title=` 属性（Tooltip 用 `<Tooltip>` 或已有 `aria-label`）。
   - `ModelPricingTable.tsx` 当前空态单元格为 `colSpan={8}`，新增「标签」列后必须同步改为 **`colSpan={9}`**。
6. **Rust 测试文件组织 & Cargo 运行约束**：
   - 新增 Rust 单测严禁内联写入业务文件，必须放在同级独立 `*_tests.rs`（`model_tags_tests.rs`、`model_tag_repo_tests.rs`）并通过 `#[cfg(test)] #[path = "..."] mod tests;` 挂载；单个业务文件严控在 500 行关注线以内、硬上限 1,000 行。
   - 运行 Rust 测试与 Clippy 时必须显式带 `TMPDIR=/tmp` 且跑 `--workspace`（如 `TMPDIR=/tmp pnpm rust:test`）。
   - 运行单个 Vitest 测试使用 `npx vitest run --config frontend/vite.config.ts <path>`。

---

### 3. Exact Data Contract & Symbol Inventory（跨层精确契约）

#### 3.1 SQLite Migration（`backend/asset_core/migrations/20261130000001_local_model_pricing_tags.sql`）

```sql
-- 零新表底座模型标签：复用 local_model_pricing 稀疏存储 tag_ids_json，
-- 标签词典复用 model_pricing_metadata (key = 'model_tags_v1')。

ALTER TABLE local_model_pricing ADD COLUMN tag_ids_json TEXT;

CREATE INDEX IF NOT EXISTS idx_conversation_turns_tenant_session_model
ON conversation_turns (tenant_id, session_id, model)
WHERE model IS NOT NULL AND TRIM(model) != '';

CREATE INDEX IF NOT EXISTS idx_web_record_turns_tenant_session_model
ON web_record_turns (tenant_id, session_id, model)
WHERE model IS NOT NULL AND TRIM(model) != '';
```

#### 3.2 Rust Domain (`backend/asset_core/src/domain/conversations/`)

1. **新增 `model_tags.rs`**（并在 `domain/conversations/mod.rs` 添加 `pub mod model_tags;` 且 `pub use model_tags::*;`）：
   - **`ModelTagTone`**：
     ```rust
     #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
     #[serde(rename_all = "snake_case")]
     pub enum ModelTagTone {
         Primary,
         Update,
         Create,
         Remove,
         Conflict,
         Neutral,
     }
     ```
   - **`ModelTagDefinitionDto`**：
     ```rust
     #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
     #[serde(rename_all = "camelCase")]
     pub struct ModelTagDefinitionDto {
         pub id: String,
         pub name: String,
         pub color_tone: ModelTagTone,
     }
     ```
   - **`ModelTagUpsertInputDto`**：
     ```rust
     #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
     #[serde(rename_all = "camelCase")]
     pub struct ModelTagUpsertInputDto {
         #[serde(default)]
         pub id: Option<String>,
         pub name: String,
         pub color_tone: ModelTagTone,
     }
     ```
   - **`SessionModelTagSummaryDto`**（供 Spec 02 复用）：
     ```rust
     #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
     #[serde(rename_all = "camelCase")]
     pub struct SessionModelTagSummaryDto {
         pub id: String,
         pub name: String,
         pub color_tone: ModelTagTone,
         pub turn_count: usize,
         #[serde(default, skip_serializing_if = "Vec::is_empty")]
         pub matched_models: Vec<String>,
     }
     ```
   - **`SessionModelCountInput`**（纯输入结构，便于单测和 Spec 02 `aggregate_session_model_tags` 解耦 `store` 层）：
     ```rust
     #[derive(Debug, Clone, PartialEq, Eq)]
     pub struct SessionModelCountInput {
         pub raw_model: String,
         pub non_system_count: usize,
         pub total_count: usize,
     }
     ```
   - **纯函数契约**：
     - `pub const MAX_MODEL_TAGS_PER_TENANT: usize = 50;`
     - `pub const MAX_MODEL_TAG_NAME_CHARS: usize = 32;`
     - `pub fn normalize_model_tag_name(raw: &str) -> Result<String, String>`：去掉首尾空白；若为空或超出 32 个 Unicode 字符（`chars().count() > 32`）返回错误文案。
     - `pub fn validate_and_dedup_tag_ids(raw_ids: &[String], valid_catalog: &[ModelTagDefinitionDto]) -> Result<Vec<String>, String>`：去空白与空值；若存在未知 ID 返回错误；输出按 `valid_catalog` 下标排列的唯一 `tag_id` 列表。
     - `pub fn parse_model_tags_json(raw: Option<&str>) -> Vec<ModelTagDefinitionDto>` / `encode_model_tags_json(tags: &[ModelTagDefinitionDto]) -> String`
     - `pub fn parse_tag_ids_json(raw: Option<&str>) -> Vec<String>` / `encode_tag_ids_json(tag_ids: &[String]) -> Option<String>`（空向量返回 `None`，写入 SQL `NULL`）。
     - `pub fn resolve_ordered_tags(tag_ids: &[String], catalog: &[ModelTagDefinitionDto]) -> Vec<ModelTagDefinitionDto>`：过滤无效 ID，严格按 `catalog` 顺序输出且不重复。
     - `pub fn aggregate_session_model_tags(counts: &[SessionModelCountInput], resolver: &LocalPricingResolver, catalog: &[ModelTagDefinitionDto]) -> Vec<SessionModelTagSummaryDto>`：
       1. 若 `counts` 存在任意 `item.non_system_count > 0`，则仅消费 `non_system_count > 0` 的条目，单条计数取 `item.non_system_count`（排除系统触发轮）；
       2. 否则回退消费 `total_count > 0` 的条目，单条计数取 `item.total_count`（全系统轮会话回退）；
       3. 对每条 `raw_model` 调用 `resolver.resolve_base_model_id(&item.raw_model)` 取得 `base_model_id`，再取 `resolver.base_tag_ids(&base)`；
       4. 对每个有效 `tag_id`（必须存在于 `catalog`）累加 `turn_count` 并收集去重排序后的 `matched_models`（存归一化规范底座名 `base_model_id`）；
       5. 严格按 `catalog` 定义顺序排序输出（空结果返回 `Vec::new()`）。

2. **更新 `local_pricing.rs`**：
   - `LocalPricingRow` 新增字段：`pub tag_ids: Vec<String>`。
   - 抽出纯身份归并方法：`pub fn resolve_base_model_id(&self, raw_model: &str) -> Option<String>`（与 `resolve()` 的 Phase 1 完全共享同一实现，绝不重复分叉）：
     - `Ignore` / `Auto(None)` / 空白字符串 → `None`；
     - `Rebind(target)` / `Auto(Some(target))` → `Some(target.trim().to_string())`；
     - 未入账本 → `canonical_base_model(trimmed)`。
   - 新增：`pub fn base_tag_ids(&self, base_model_id: &str) -> &[String]`（通过 `self.row(base_model_id)` 返回切片，未命中返回 `&[]`）。
   - 新增：`pub fn resolve_tag_ids(&self, raw_model: &str) -> &[String]`（先调 `self.resolve_base_model_id(raw_model)`，若 `Some(base)` 则调用 `self.base_tag_ids(&base)`，否则 `&[]`）。

3. **更新 `usage.rs` & `application/conversations/usage_dto.rs` & `application/conversations/mod.rs`**：
   - `ModelPriceEntryDto` 新增：`#[serde(default)] pub tag_ids: Vec<String>`。
   - `ModelPricingCatalogDto` 新增：`#[serde(default)] pub model_tags: Vec<ModelTagDefinitionDto>`。
   - 在 `application/conversations/usage_dto.rs` 与 `application/conversations/mod.rs` re-export `ModelTagDefinitionDto, ModelTagTone, ModelTagUpsertInputDto, SessionModelTagSummaryDto`。

#### 3.3 Rust Store (`backend/asset_core/src/store/conversations/`)

1. **更新 `local_pricing_repo.rs`**：
   - `PRICING_COLUMNS`、`LocalModelPricing`、`row_to_pricing`、`From<LocalModelPricing> for LocalPricingRow` 加入 `tag_ids_json` / `tag_ids: Vec<String>`。
   - 新增：
     ```rust
     pub async fn upsert_local_model_tag_ids_sqlx(
         pool: &SqlitePool,
         tenant_id: &str,
         base_model_id: &str,
         tag_ids: &[String],
     ) -> StoreResult<()>
     ```
     - 若 `tag_ids.is_empty()`：仅当行已存在时将其 `tag_ids_json = NULL, updated_at = ?`，**若行不存在则直接 `return Ok(())`**（不凭空插空白无价行）。
     - 若 `tag_ids` 非空：按词典已校验顺序写入 `INSERT INTO local_model_pricing (tenant_id, base_model_id, provider, tag_ids_json, created_at, updated_at) VALUES (?, ?, '', ?, ?, ?) ON CONFLICT(tenant_id, base_model_id) DO UPDATE SET tag_ids_json = excluded.tag_ids_json, updated_at = excluded.updated_at`（绝不修改 `price_locked` / `ref_*` / `override_*`）。
   - 注意同步更新迁移测试或现有构造 `LocalModelPricing { .. }` 的测试夹具（若有）补齐 `tag_ids: Vec::new()`。

2. **新增 `model_tag_repo.rs`**（并在 `store/conversations/mod.rs` 声明 `pub mod model_tag_repo; pub use model_tag_repo::*;`）：
   - `pub const MODEL_TAGS_METADATA_KEY: &str = "model_tags_v1";`
   - `load_model_tags_sqlx(pool: &SqlitePool, tenant_id: &str) -> StoreResult<Vec<ModelTagDefinitionDto>>`
   - `save_model_tags_sqlx(pool: &SqlitePool, tenant_id: &str, tags: &[ModelTagDefinitionDto]) -> StoreResult<()>`
   - `delete_model_tag_sqlx(pool: &SqlitePool, tenant_id: &str, tag_id: &str) -> StoreResult<Vec<ModelTagDefinitionDto>>`：
     - 开启单事务 `let mut tx = pool.begin().await?;`；
     - 读并更新 `model_pricing_metadata['model_tags_v1']`，若目标 `tag_id` 不存在返回 `StoreError::NotFound(...)`；
     - 查询 `SELECT base_model_id, tag_ids_json FROM local_model_pricing WHERE tenant_id = ? AND tag_ids_json IS NOT NULL`，对每行解析并移除 `tag_id`；若有变动则 `UPDATE local_model_pricing SET tag_ids_json = ?, updated_at = ? WHERE tenant_id = ? AND base_model_id = ?`（全移除后写 SQL `NULL`）；
     - 提交事务并返回最新标签数组。

3. **更新 `usage_turn_repo.rs`**：
   - 原有 `load_distinct_usage_provider_models_sqlx` 与 `load_usage_provider_models_for_sessions_sqlx` **保持逐字节语义不变**。
   - 新增 `load_distinct_observed_provider_models_sqlx(pool: &SqlitePool, tenant_id: &str) -> StoreResult<Vec<DistinctUsageModelInfo>>`：
     - 用 `UNION` 或 `GROUP BY`（建议先查本地再在 SQL/Rust 中聚合：同模型在 `conversation_turns` 既有带 `usage_json.p` 的记录又有不带 `usage_json` 的记录或出现在 `web_record_turns` 时，优先保留非空 `provider`）：
       ```sql
       SELECT model, MAX(provider) AS provider
       FROM (
           SELECT TRIM(model) AS model,
                  COALESCE(TRIM(json_extract(usage_json, '$.p')), '') AS provider
           FROM conversation_turns
           WHERE tenant_id = ?1 AND model IS NOT NULL AND TRIM(model) != ''
           UNION ALL
           SELECT TRIM(model) AS model, '' AS provider
           FROM web_record_turns
           WHERE tenant_id = ?1 AND model IS NOT NULL AND TRIM(model) != ''
       )
       GROUP BY model
       ORDER BY provider ASC, model ASC
       ```
       （注：也可对每个 `(provider, model)` 去重并在 `provider = ''` 与非空并存时保留有效组或交给 `build_local_pricing_entries` 按 `normalize_raw_model` 合并，SQL 若按 `SELECT COALESCE(TRIM(json_extract(usage_json, '$.p')), '') AS provider, TRIM(model) AS model ... UNION ... ORDER BY provider DESC, model ASC` 则 `build_local_pricing_entries` 中 `by_key` 会自动先收入带非空 `provider` 的条目并在相同 `key` 冲突时保留非空 `provider`——两种方式均可，单测明确验证 `(provider="", model="x")` 与 `(provider="anthropic", model="x")` 同时存在时不丢非空 provider！）
   - 新增：
     ```rust
     pub async fn load_observed_provider_models_for_sessions_sqlx(
         pool: &SqlitePool,
         tenant_id: &str,
         session_ids: &[String],
         record_kind: crate::backend::domain::conversations::ConversationRecordKind,
     ) -> StoreResult<Vec<(String, String)>>
     ```
     - 当 `RecordKind::Session`：查 `conversation_turns INDEXED BY idx_conversation_turns_tenant_session`，`WHERE t.tenant_id = ? AND t.model IS NOT NULL AND TRIM(t.model) != '' AND t.session_id IN (...)` 返回 `(COALESCE(json_extract(t.usage_json, '$.p'), ''), TRIM(t.model))`；
     - 当 `RecordKind::Web`：查 `web_record_turns INDEXED BY idx_web_record_turns_tenant_session`，`WHERE t.tenant_id = ? AND t.model IS NOT NULL AND TRIM(t.model) != '' AND t.session_id IN (...)` 返回 `('', TRIM(t.model))`。

#### 3.4 Rust Application (`backend/asset_core/src/application/conversations/`)

- `AppService` 在 `conversation_pricing.rs` 新增并暴露以下 5 个异步方法：
  1. `pub async fn list_model_tags(&self) -> AppResult<Vec<ModelTagDefinitionDto>>`
  2. `pub async fn upsert_model_tag(&self, input: ModelTagUpsertInputDto) -> AppResult<Vec<ModelTagDefinitionDto>>`
     - 新建（`input.id` 为 `None` 或空白）：校验名称非空且 <= 32 字符、租户内忽略大小写不重名、当前总数 `< 50`；生成 `format!("tag_{}", uuid::Uuid::new_v4().simple())` 并追加到末尾。
     - 编辑（`input.id` 为 `Some(id)`）：查找同 `id` 标签更新 `name` / `color_tone`（同样校验忽略大小写不与其他标签重名）；若未找到返回 `AppError::NotFound`。
  3. `pub async fn delete_model_tag(&self, tag_id: String) -> AppResult<Vec<ModelTagDefinitionDto>>`
     - 校验 `tag_id` 非空，调用 `delete_model_tag_sqlx`（未找到映射为 `AppError::NotFound`）。
  4. `pub async fn reorder_model_tags(&self, tag_ids: Vec<String>) -> AppResult<Vec<ModelTagDefinitionDto>>`
     - 校验去空白、去重后的 `tag_ids` 数量与当前标签集合完全相等且每个 ID 均存在于当前词典（防止静默丢失或混入脏 ID），否则返回 `AppError::Validation`；按新顺序重排写回。
  5. `pub async fn set_model_tags(&self, model_id: String, tag_ids: Vec<String>) -> AppResult<ModelPricingStatusDto>`
     - 目标底座解析与防呆规则（`resolve_taggable_base_id`）：
       1. 校验 `model_id.trim()` 非空；
       2. 若 `resolver.is_ignored(clean_id)` → 返回 `AppError::Validation("已忽略的模型不能设置标签".to_string())`；
       3. 调用 `resolver.resolve_base_model_id(clean_id)`：
          - 若返回 `Some(base)` → 使用 `base`；
          - 若返回 `None` → 检查传入 `clean_id` 本身是否已经是 `local_model_pricing` 的主键行且 `canonical_base_model(clean_id).is_some()`，仅此时兜底允许；否则一律返回 `AppError::Validation("该模型尚未归并到规范底座，请先手动改绑底座后再打标签".to_string())`；
     - 标签校验：加载词典 `catalog = load_model_tags_sqlx(...)`，调用 `validate_and_dedup_tag_ids(&tag_ids, &catalog)`（若有未知 ID 返回 `AppError::Validation`）；
     - 持久化：调用 `upsert_local_model_tag_ids_sqlx(pool, tenant_id, &base_id, &ordered_ids)`，最后返回 `self.build_pricing_status().await`。
- 注意：上述第 1~4 个写方法建议在写入成功后调用 `self.runtime.notify_domain_events()`（或按既有 `conversation_pricing.rs` 一致风格处理；与 `set_model_pricing_lock` 一致返回新列表/`ModelPricingStatusDto`）。

#### 3.5 Desktop Tauri Commands (`desktop/src/adapters/tauri/commands/conversations/pricing.rs`)

新增 5 个命令（均遵循 snake_case / camelCase 既定参数风格，与 `pricing.rs` 同文件其它命令一致）：
- `list_model_tags(state) -> RuntimeAppResult<Vec<ModelTagDefinitionDto>>`
- `upsert_model_tag(state, input: ModelTagUpsertInputDto) -> RuntimeAppResult<Vec<ModelTagDefinitionDto>>`
- `delete_model_tag(state, tag_id: String) -> RuntimeAppResult<Vec<ModelTagDefinitionDto>>`
- `reorder_model_tags(state, tag_ids: Vec<String>) -> RuntimeAppResult<Vec<ModelTagDefinitionDto>>`
- `set_model_tags(state, model_id: String, tag_ids: Vec<String>) -> RuntimeAppResult<ModelPricingStatusDto>`

#### 3.6 Frontend Types & Services (`frontend/src/types/usage.ts`, `frontend/src/services/usage.ts`)

1. **`frontend/src/types/usage.ts`**：
   ```ts
   export type ModelTagTone =
     | "primary"
     | "update"
     | "create"
     | "remove"
     | "conflict"
     | "neutral";

   export interface ModelTagDefinition {
     id: string;
     name: string;
     colorTone: ModelTagTone;
   }

   export interface ModelTagUpsertInput {
     id?: string | null;
     name: string;
     colorTone: ModelTagTone;
   }
   ```
   - `ModelPriceEntry` 新增 `tagIds?: string[];`
   - `ModelPricingCatalog` 新增 `modelTags?: ModelTagDefinition[];`

2. **`frontend/src/services/usage.ts`**：
   - 新增：`listModelTags()`、`upsertModelTag(input)`、`deleteModelTag(tagId)`、`reorderModelTags(tagIds)`、`setModelTags(modelId, tagIds)`。
   - 非 Tauri 浏览器预览模式（`!isTauriRuntime()`）在 `mockPricingState` 中维护 `modelTags: ModelTagDefinition[]`（预置如 `[]` 或 1~2 条可删示例，确保 `ConversationPricingSettingsPanel.test.tsx` 等现有断言不受干扰——建议默认空数组 `[]` 且支持 mock CRUD）与 `modelTagAssignments: Record<string, string[]>`，并在 `buildMockLocalModels()` 回填 `tagIds`。

---

### 4. Phased Implementation Plan（按阶段严格串行执行，每阶段必过门禁）

#### Phase 1：SQLite Migration 与 Rust Domain / Store（`backend/asset_core`）

1. 新建 `backend/asset_core/migrations/20261130000001_local_model_pricing_tags.sql`（按 3.1 节写入 `ALTER TABLE` + 2 条部分覆盖索引）。
2. 新建 `backend/asset_core/src/domain/conversations/model_tags.rs` 与 `model_tags_tests.rs`，并在 `domain/conversations/mod.rs` 导出；按 3.2 节更新 `local_pricing.rs`、`usage.rs`（以及 `local_pricing_tests.rs` 验证 `resolve_base_model_id`、`resolve_tag_ids`、打标行不影响 `bundled` / 免费计费）。
3. 按 3.3 节：
   - 更新 `store/conversations/local_pricing_repo.rs` 与 `local_pricing_repo_tests.rs`（注意在测试里显式验证：`upsert_local_ref_price_sqlx` 与 `upsert_local_override_price_sqlx` **不会抹除**已存在的 `tag_ids_json`，且无价格有标签行写入时 `price_locked = 0`）；
   - 新建 `store/conversations/model_tag_repo.rs` 与 `model_tag_repo_tests.rs`，并在 `store/conversations/mod.rs` 导出；
   - 更新 `store/conversations/usage_turn_repo.rs` 与 `usage_turn_repo_tests.rs`，新增全量观测模型查询，保留原有计费查询测试全部通过。

#### Phase 2：Application 层收口、校准/同步补齐 & Desktop 契约刷新

1. 更新 `application/conversations/conversation_pricing_calibration.rs`（及 `conversation_pricing_calibration_tests.rs`）：`converge_pricing_rows_sqlx` 合并组内 `tag_ids` 并集写回规范 `canon` 行，防止旧非规范行删除时丢失标签。
2. 更新 `application/conversations/conversation_sync_pipeline.rs`（及 `conversation_pricing_sync_tests.rs`）：
   - `price_newly_synced_usage_models`（及 `Web` 同步分支，取消对 `RecordKind::Web` 的整函数早退，改为仅对 `Web` 或无 `usage_json` 模型跳过 `ensure_models_priced`，仍通过 `load_observed_provider_models_for_sessions_sqlx` 把新见到的 `raw_model` 以 `AutoBindingWriteMode::InsertMissingOnly` 写入 `local_model_bindings`）。
   - 验证：同时存在带 `usage_json` 与不带 `usage_json` 的本地轮次同步时，两者都进入 `local_model_bindings`，但只有前者发起定价；网页记录同理只入台账不触发查价。
3. 更新 `application/conversations/conversation_pricing_view.rs` & `conversation_pricing.rs` & `usage_dto.rs` & `mod.rs` & `conversation_pricing_tests.rs`：
   - `load_active_pricing_context` 加载 `model_tags`；
   - `build_pricing_status` / `get_model_pricing_catalog` 改调 `load_distinct_observed_provider_models_sqlx`；
   - `ModelPriceEntryDto.tag_ids` 从规范底座读取并按词典顺序排序；已打标孤儿底座在 `build_local_pricing_entries` 中保持可见；
   - 实现 `list_model_tags`、`upsert_model_tag`、`delete_model_tag`、`reorder_model_tags`、`set_model_tags`。
4. 更新 Desktop 层 4 处注册表并运行生成器：
   - `desktop/src/adapters/tauri/commands/conversations/pricing.rs`
   - `desktop/src/adapters/tauri/commands/mod.rs`
   - `desktop/src/adapters/tauri/commands/baseline_commands.txt`
   - `desktop/src/adapters/engine/transport_tests.rs`
   - `scripts/surface-matrix-exemptions.txt`
   - 执行 `pnpm gen:surface-matrix` 并检查 `pnpm check:surface-matrix`。
5. **Phase 1–2 后端门禁**：
   ```bash
   set -o pipefail && export TMPDIR=/tmp && pnpm check:surface-matrix && pnpm guards:test && pnpm rust:fmt && pnpm rust:clippy && pnpm rust:test 2>&1 | cat
   ```

#### Phase 3：前端 Types、Services 与模型价格页打标 UI（`frontend/src/`）

1. 更新 `frontend/src/types/usage.ts` 与 `frontend/src/services/usage.ts`（含 `usage.test.ts`）。
2. 在 `frontend/src/components/settings/` 下拆分清晰、单一职责的子组件（遵守 500 行关注线与 AssetIWeave UI 规范）：
   - `ModelTagEditorDialog.tsx`：使用 `<DialogFrame>`、`Input`、6 种 `ModelTagTone` 选择器（渲染语义 `<Badge>` 预览 + 中文标签：主色/提示/新增/警示/冲突/中性）、实时字数统计（上限 32）与错误提示，底栏采用标准 `h-10` 主/次按钮。
   - `ModelTagManagerBar.tsx`：渲染在 `ConversationPricingSettingsPanel` 中汇率卡片与模型资费表之间，包含：
     - 「模型标签管理」面板标题 + 「新建标签」按钮；
     - 按优先级从高到低展示的标签胶囊列表（含排序序号或左→右优先级提示）；
     - 每枚标签行/胶囊提供「编辑」「前移优先级」「后移优先级」「删除」（删除使用 `ConfirmDialog` 或清晰内联二次确认，明确提示“移除后将同步从已关联模型中解绑”）。
   - `ModelTagCell.tsx`：用在 `ModelPricingTable` 的「标签」列：
     - 展示当前行 `matchedModelId` 已挂载的语义色 `<Badge>`（`rounded-full`、`normal-case`）；若未打标显示轻量可点击 `+ 添加标签` 触发按钮；
     - 点击打开轻量浮层/Popover（推荐使用 `@radix-ui/react-popover` 或与现有 `ToolbarDropdownContent` 同风格的玻璃态弹层，支持 Esc / 点击外部关闭），顶部提示「标签按底座模型保存（`{matchedModelId}`），同底座原始写法同步生效」，内含当前全部可用标签的多选勾选按钮（含「管理标签…」无标签时的引导提示）；
     - 若 `entry.isIgnored` 或 `!entry.matchedModelId || entry.matchSource === "unmatched"`，禁用打标按钮并显示浅色提示 `需先改绑底座` / `已忽略`。
   - 更新 `ModelPricingTable.tsx`：
     - 表头新增 `<th scope="col" className="py-2.5 px-3">标签</th>`；
     - `colSpan` 从 `8` 改为 **`9`**；
     - `matchesModelPricingQuery` 或表内筛选同步允许按标签名命中该行的 `tagIds`；
     - 传入 `modelTags`、`onSetModelTags`、`savingModel`。
   - 更新 `ConversationPricingSettingsPanel.tsx`：
     - 加载 `catalog.modelTags` 并支持标签增删改、重排与 `setModelTags` 变更操作；
     - 操作完成后刷新 `catalog` 与 `status`，且通过 `useContext(QueryClientContext)` 安全触发会话查询缓存失效（无 `QueryClientProvider` 的纯组件单测不会报错）。
3. 补齐并运行前端测试（`usage.test.ts`、`ConversationPricingSettingsPanel.test.tsx`）与全量门禁。

---

## Testing Decisions

- **什么构成好测试**：只验证外部可观察行为与数据契约——SQLite 迁移幂等性、表/索引列结构、计费行为零回归、多拼写归并打标同源一致、删除标签事务清理完整、`AppService` 对脏文本/已忽略模型拒绝打标、前后端 DTO 序列化、Tauri Command 基线与 Surface Matrix 一致性、设置页用户创建/排序/删除/给模型打标的交互流。
- **核心测试接缝（Testing Seams） & 先例（Prior Art）**：
  - Domain 纯单测：`backend/asset_core/src/domain/conversations/model_tags_tests.rs`、`local_pricing_tests.rs`
  - Store SQLx 单测：`backend/asset_core/src/store/conversations/model_tag_repo_tests.rs`、`local_pricing_repo_tests.rs`、`usage_turn_repo_tests.rs`
  - Application & Calibration 单测：`backend/asset_core/src/application/conversations/conversation_pricing_tests.rs`、`conversation_pricing_calibration_tests.rs`、`conversation_pricing_sync_tests.rs`
  - Desktop 基线与契约测试：`desktop/src/adapters/tauri/commands/baseline_tests.rs`、`desktop/src/adapters/engine/transport_tests.rs`
  - Frontend UI & Service 测试：`frontend/src/services/usage.test.ts`、`frontend/src/components/settings/ConversationPricingSettingsPanel.test.tsx`、`frontend/src/architectureBoundaries.test.ts`
- **终验门禁（必须全部绿灯）**：
  1. Surface Matrix & Guards：`pnpm check:surface-matrix && pnpm guards:test`
  2. Rust 全量门禁：`set -o pipefail && export TMPDIR=/tmp && pnpm rust:fmt && pnpm rust:clippy && pnpm rust:test 2>&1 | cat`
  3. 前端全量门禁：`pnpm typecheck && pnpm lint && pnpm test && pnpm build && pnpm knip`

---

## Out of Scope

- **严禁新增任何 SQLite 表**（不得新建 `model_tags` 或 `model_tag_assignments` 表）。
- **严禁按原始写法/思考档位（如 `High` / `Low`）覆写标签**（一律严格按聚合后的规范底座模型 `base_model_id` 打标）。
- **暂不修改会话列表与会话详情展示 UI**（`AppSessionBrowser.tsx`、`ConversationsPage.tsx`、`ConversationTurn.tsx`、`list_conversation_sessions` / `get_conversation_session` 的列表和详情透出与筛选全部留在 [`02-spec-model-tags-conversation-discovery.md`](./02-spec-model-tags-conversation-discovery.md) / [#302](https://github.com/util6/assetiweave/issues/302)）。
- **不把模型标签暴露给 `aiwc` CLI 契约**（保持与现有定价管理命令相同的 Desktop-only 边界）。

---

## Further Notes

- **运行 Rust 测试必须带 `TMPDIR=/tmp` 且运行 `--workspace`**：否则默认临时目录在 `$HOME` 下会触发无关路径规范化测试误报。
- **运行单个 Vitest 测试**：使用 `npx vitest run --config frontend/vite.config.ts frontend/src/components/settings/ConversationPricingSettingsPanel.test.tsx`。
- **Mock 兼容性注意**：由于 `ConversationPricingSettingsPanel.test.tsx` 可能对 `@/services/usage` 进行全模块/部分 spy，确保新增方法在 `ModelPricingTableProps` 中采用合理默认值或可选 prop 时也不影响仅测试价格同步的现有用例（`modelTags = []` 时管理栏正常渲染空状态而不阻断下方资费表）。
