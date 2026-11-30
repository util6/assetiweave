# Spec 02：会话列表与详情左栏模型标签展示及高价值轮次筛选

> **GitHub Issue**：[#302](https://github.com/util6/assetiweave/issues/302)（`enhancement`、`ready-for-agent`）  
> **前置依赖**：Blocked by [#301](https://github.com/util6/assetiweave/issues/301)（需先完成 [`01-spec-model-tags-zero-table-storage-and-settings.md`](./01-spec-model-tags-zero-table-storage-and-settings.md) 中的 `model_tags_v1`、`local_model_pricing.tag_ids_json`、`LocalPricingResolver::resolve_base_model_id` / `resolve_tag_ids`、`SessionModelTagSummaryDto`、`ModelTagDefinitionDto` 与设置页打标闭环）。  
> **执行受众**：面向 Flash / `implement` 执行流水线的确定性实施规格书。

---

## Problem Statement

在 Spec 01 完成“在模型价格设置页按规范底座模型维护标签”的闭环之后，标签仍然只在设置页可见，尚未进入用户日常高频消费的「会话记录」与「网页记录」浏览工作区：

1. **Session 列表无法区分规划价值**：`ConversationSessionListItem` 仅返回标题、路径、短 ID 与 `turn_count`。当同一项目或同一应用下存在数十条会话时，用户无法从列表卡片一眼识别出哪些会话曾经调用过高价值（例如打了「规划」标签）的模型，也无法按标签过滤会话列表。
2. **Session 详情左栏无法快速跳到高价值轮次**：尽管 #293 已经将详情左栏收口为严格的 1:1 扁平 `TurnListItem`，但左栏目前只显示 `#N` 序号与（可选）`系统` 徽章，既看不出该轮用的是哪类标签模型，也无法在长会话（例如 30+ 轮混合规划与执行）中一键筛出打了「规划」标签的高价值轮次。
3. **系统回调轮容易污染 Session 级聚合**：得益于 #294，系统触发轮已标记 `prompt_kind = "system"`。若不区分系统轮与常规轮，系统通知轮里携带的模型标签会直接把普通执行会话“误判成高价值规划会话”；同时展示聚合与列表筛选必须保持严格等价的判定口径，否则会出现「筛选出来的 Session 卡片上却不显示该标签」的分裂体验。

---

## Solution

充分利用 #293（1:1 `Turn` 模型）与 #294（`prompt_kind = "system"` 语义隔离）以及 Spec 01 的零新表归并底座，把模型标签透出到会话发现与阅读全链路：

1. **后端零重复计算、无标签租户零开销短路**：
   - 在 `ConversationSessionListItem` 新增可选 `model_tags: Vec<SessionModelTagSummaryDto>`；在 `ConversationSessionDetail` 新增可选 `resolved_model_tags: BTreeMap<String, Vec<ModelTagDefinitionDto>>`（单会话内去重字典，避免每个 Turn 重复序列化相同标签对象）。
   - 未创建任何模型标签的租户在应用层直接短路返回，**不产生任何额外 SQL 查询**。
   - 已创建标签时：Session 列表通过 1 条按 `session_id IN (...)` 走 `(tenant_id, session_id)` 索引的批量聚合 SQL，在内存中经 `LocalPricingResolver` 与 Spec 01 `aggregate_session_model_tags` 一次性完成归并、排序与回填（同时覆盖 `Session` 与 `Web`）。
2. **后端展示聚合与列表筛选严格数学等价（非系统轮优先、全系统轮回退）**：
   - `ConversationSessionListParams` 新增可选 `model_tag_ids`；后端在内存中先经 `LocalPricingResolver` 找出当前命中目标标签集合（多选 OR 语义）的全部规范化原始模型名 `matching_raw_models_norm`，再以 SQL `EXISTS`（命中常规非系统轮的模型，或在该 Session 全是系统轮时回退命中全部轮次）作用于全量分页前查询，确保跨分页筛选精准且列表卡片必定展示对应标签。
3. **前端工作区与左栏筛选闭环（严格遵循 AssetIWeave UI）**：
   - **Session 列表卡片（`AppSessionBrowser`）**：在 `SessionMetaChips` 最前面渲染高价值模型标签胶囊（按词典优先级排序，超出 3 个折叠为 `+N`，Tooltip 展示具体命中模型与轮次分布）；未打标模型静默不展示，突出高价值信号。
   - **Session 列表工具栏（`ConversationsPage` + `ModelTagFilterDropdown`）**：在 `DataToolbar` 增加支持多选的模型标签筛选下拉，底部提供「管理模型标签…」直达「模型价格设置页」，并处理深链导航被过滤拦截时的自动清空保护。
   - **Session 详情左栏（`SessionTurnWorkspace` / `TurnListItem`） & 右侧正文头部（`ConversationTurn`）**：左栏 `#N` 后紧跟该轮模型标签胶囊；当会话内存在已打标轮次时，在左栏头部下方渲染轻量标签筛选条，与现有 `全部 / 隐藏系统` `PillTabs` **正交 AND 叠加**；右侧正文头部在裸模型名胶囊旁同步展示对应标签胶囊，保持左右视线一致。

---

## User Stories

1. 作为经常回看历史规划会话的用户，我希望在 **Session 列表卡片**的元信息行一眼看到该会话命中的高价值模型标签（按我设置的优先级排序，如「规划」排最前），且未被我打标的普通执行模型不要在列表里制造视觉噪音。
2. 作为管理上百条会话的用户，我希望在 **Session 列表工具栏**按模型标签多选过滤（例如只看含「规划」或「架构」标签的会话），筛选作用于全部会话而不只是当前内存页，并在筛选菜单里能一键跳转到模型价格设置页去补充打标。
3. 作为阅读数十轮混合模型长会话的用户，我希望在 **Session 详情左侧轮次列表**中直接看到每一轮的 `#N` 序号旁附带对应的模型标签胶囊，并能通过左栏顶部的标签筛选胶囊一键筛出高价值轮次点击查看。
4. 作为同时使用「隐藏系统」与「模型标签」过滤长会话的用户，我希望这两个筛选条件正交生效（先过滤系统轮、再统计与筛选标签，且点击搜索命中跳转被隐藏的系统轮或标签轮时自动穿透解除对应筛选），绝不出现选中项丢失或死状态。
5. 作为浏览混杂后台任务回调轮会话的用户，我希望如果某会话的普通人类/代理交互轮只用了执行模型，仅某条 `<task-notification>` 系统触发轮带了其他模型，Session 列表默认聚合与列表筛选不会把系统触发轮算进来（除非整个会话全是系统轮）。
6. 作为在详情右侧阅读单个轮次正文的开发者，我希望在 Prompt 块头部的裸模型名胶囊旁同样看到对应的模型标签胶囊，与左侧栏保持一致的视觉锚点。
7. 作为尚未配置任何模型标签的用户，我希望会话列表与会话详情界面视觉与性能与改造前完全一致，零新增多余空白控件、零多余 SQL 查询。

---

## Implementation Decisions

### 1. Locked Decisions（全部已拍板，执行时严禁擅自更改）

| 决策项 | 锁定结论 |
|---|---|
| **展示与筛选统一口径（#294 联动）** | 若某 Session 存在至少 1 条非系统轮（`COALESCE(json_extract(process, '$.prompt_kind'), '') <> 'system'`），Session 级 `model_tags` 聚合与 `model_tag_ids` 列表筛选**均仅考察非系统轮**；仅当该 Session 全部轮次均为 `prompt_kind = 'system'` 时，才回退考察全部轮次（Web 记录同理：若无 `prompt_kind = 'system'` 即天然走非系统分支，完全共享同一逻辑）。 |
| **多选筛选语义** | - Session 列表工具栏 `model_tag_ids`：多选之间为 **OR** 语义（会话命中任意一个选中标签即匹配）。<br>- Session 详情左栏：单选焦点标签胶囊（`全部` + 各命中标签），并与左栏 `全部 / 隐藏系统` `PillTabs` 按 **AND** 正交组合。 |
| **零重复序列化详情字典** | `ConversationSessionDetail` 新增 `resolved_model_tags: BTreeMap<String, Vec<ModelTagDefinitionDto>>`，以 `turn.model.trim()` 为键缓存本会话出现过且有标签的模型结果；不向每条 `ConversationTurn` 重复嵌入完整标签对象数组。 |
| **单值/空列表查询短路** | 1. 租户未配置任何标签（`load_model_tags_sqlx` 为空）时：`hydrate_session_list_model_tags` 与 `hydrate_session_detail_model_tags` **立即短路返回**；此时若列表请求携带了非空 `model_tag_ids`（例如跨端缓存未清），反查结果直接判空返回 `Ok(Vec::new())`。<br>2. 仅请求了 `model_tag_ids`（即使输入 8 位短 ID）：列表查询必须跳过无过滤条件的 `direct_id_query` 快捷分支（或对短 ID 结果也附加过滤与 hydrate）。规格明确要求：在 `list_conversation_sessions` 与 `list_web_record_sessions` 中，只要 `model_tag_ids` 解析非空即走过滤路径，且最终所有返回路径一律执行 `hydrate_session_list_model_tags`。 |
| **Controller 边界规范** | `selectedModelTagIds`、`toggleModelTagFilter`、`clearModelTagFilters` 必须统一放在 `frontend/src/hooks/conversations/useConversationsController.ts`，严禁在 `ConversationsPage.tsx` 直接写 `setSelectedModelTagIds` 等被 `architectureBoundaries.test.ts` 禁止的模式。 |
| **多语言双语一致** | 全部新增文案必须成对补充进 `frontend/src/i18n/resources/zh/conversations.ts` 与 `en/conversations.ts`，严禁任何硬编码中文/英文 UI 字符串。 |

### 2. Flash 执行防踩坑红线（Hard Guardrails — 动手前必读）

1. **禁止写新的数据库迁移**：
   - Spec 02 **0 SQLite migration**；所需索引与字段均已在 Spec 01 的 `20261130000001_local_model_pricing_tags.sql` 就位。
2. **Rust Struct 补齐构造点与 serde 默认值**：
   - `ConversationSessionListItem.model_tags` 必须标注 `#[serde(default, skip_serializing_if = "Vec::is_empty")]`。
   - `ConversationSessionDetail.resolved_model_tags` 必须标注 `#[serde(default, skip_serializing_if = "BTreeMap::is_empty")]`。
   - 全仓所有显式字面量构造 `ConversationSessionListItem { ... }` / `ConversationSessionDetail { ... }` 的代码（尤其注意：**`store/conversations/conversation_repo/import_records.rs`** 第 71 行与第 135 行、`store/conversations/conversation_repo/sessions.rs` 第 333 行、`store/conversations/web_record_repo/list.rs` 第 84 行与第 362 行，以及 `conversation_repo_tests.rs` 等测试构造器）必须补齐 `model_tags: Vec::new()` / `resolved_model_tags: BTreeMap::new()`。
3. **前端可选字段保护存量测试**：
   - `ConversationSessionListItem.model_tags?: SessionModelTagSummary[]` 与 `ConversationSessionDetail.resolved_model_tags?: Record<string, ModelTagDefinition[]>` 均定义为**可选属性（`?`）**，防止既有 190+ 前端测试文件中未写该字段的 fixture 编译失败；组件读取时统一 `?? []` / `?? {}`。
4. **前端单测没有 `services/usage` mock 时的降级安全性**：
   - `ConversationsPage.tsx` 若通过 `useQuery(modelTagsQueryOptions(activeScope))` 拉取可用标签列表，在非 Tauri 的 Vitest 测试中会触发 `services/usage.ts::listModelTags()`。确保 `listModelTags()` 在非 Tauri 环境下安全返回数组（不抛错），且若部分单测重写了 `@tauri-apps/api/core` 的 `invoke` mock 而未 stub `list_model_tags` 时，应在 `modelTagsQueryOptions` / `listModelTags` 或测试中确保不会阻断会话浏览主流程（推荐：在 `modelTagsQueryOptions` 内用温和策略或确保 `listModelTags` 遵循与 `usage.ts` 现有函数一致的 `!isTauriRuntime()` 判断；同时若旧测试模拟了 Tauri 环境且 reject 未知 command，检查是否应在 `modelTagsQueryOptions` 中针对命令未注册错误安全返回 `[]` 或补齐测试 mock——可在 Spec 中明确：**在 `ConversationsPage.tsx` 中用 `const availableModelTags = modelTagsQuery.data ?? [];` 容错，不因标签查询失败阻断页面主流程**）。
5. **会话切换与系统筛选状态隔离（复用 #294 已验证修复）**：
   - `SessionTurnWorkspace` 中左栏标签选中态必须绑定当前 `session.id`（例如 `selectedSidebarTagState: { sessionId: string; tagId: string } | null`，仅当 `state?.sessionId === currentSessionId` 时生效），严禁跨会话残留上一个 Session 的筛选 ID。
   - 先由 `turns` + `systemFilterActive` 得到 `systemFilteredTurns`，基于 `systemFilteredTurns` 计算当前会话各标签的命中轮次分布（`sidebarTagCounts`）；若当前 `selectedSidebarTagId` 不再出现在 `sidebarTagCounts` 中自动回落为 `"all"`；再对 `systemFilteredTurns` 叠加 `selectedSidebarTagId` 得到 `displayedTurns`。
   - **搜索命中穿透**：当 `activeSearchTarget` 发生变化且目标 `turnId` 在 `turns` 中存在、却被 `systemFilterActive` 或 `selectedSidebarTagId` 隐藏时，同时清除对应筛选（解除 `hiddenSystemSessionId` 与 `selectedSidebarTagState`），确保搜索跳转 100% 落在目标轮次并滚动高亮。
   - **隐藏选中项自切**：若用户切换标签或系统筛选导致当前 `selectedTurnId` 不在 `displayedTurns` 中（且 `displayedTurns.length > 0`），自动调用 `onTurnSelect(displayedTurns[0]!.turn.id)` 切换预览内容。
6. **`architectureBoundaries.test.ts` & ADR-0009 守卫红线**：
   - 严禁在 `ConversationsPage.tsx` 新增 `setSelected*` 状态 setter（所有 `selected*` 状态控制权属于 `useConversationsController.ts`）。
   - 严禁使用 `rounded-sm`/`rounded-md`（标签徽章必须 `rounded-full`，菜单/按钮 `rounded-xl`），严禁硬编码 Hex/RGB，严禁使用裸 `truncate`/`line-clamp-*`（统一 `<TruncatedText>`），严禁新增裸原生 `title=` 属性（提示统一用 `<Tooltip>` 或已有组件）。
7. **单文件行数与测试组织**：
   - `ConversationsPage.tsx` 体积已较大，本次前端新增组件**必须拆出**为独立文件（`ModelTagBadge.tsx`、`ModelTagFilterDropdown.tsx`、`SessionTurnSidebarTagFilter.tsx`），不继续把大段新 JSX 塞进 `ConversationsPage.tsx`。
   - 后端聚合与 hydrated 辅助函数拆进 `application/conversations/conversation_records/session_model_tags.rs`（同级 `session_model_tags_tests.rs`），Store SQL 拆进 `store/conversations/conversation_repo/model_tags.rs`（同级 `model_tags_tests.rs`）。

---

### 3. Exact Data Contract & Filtering Math（跨层精确契约）

#### 3.1 后端读写模型与参数 (`backend/asset_core`)

1. **`domain/conversations/read_models.rs`**：
   - `ConversationSessionListItem`：
     ```rust
     #[serde(default, skip_serializing_if = "Vec::is_empty")]
     pub model_tags: Vec<SessionModelTagSummaryDto>,
     ```
   - `ConversationSessionDetail`：
     ```rust
     #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
     pub resolved_model_tags: BTreeMap<String, Vec<ModelTagDefinitionDto>>,
     ```
2. **`application/conversations/params.rs`**：
   - `ConversationSessionListParams` 新增：
     ```rust
     #[serde(default, alias = "modelTagIds")]
     pub model_tag_ids: Option<Vec<String>>,
     ```
3. **`store/conversations/conversation_repo/model_tags.rs`**（并在 `conversation_repo/mod.rs` 导出）：
   - `SessionModelTurnCount`（等同或可零成本转换为 Domain `SessionModelCountInput`）：
     ```rust
     #[derive(Debug, Clone, PartialEq, Eq)]
     pub struct SessionModelTurnCount {
         pub session_id: String,
         pub raw_model: String,
         pub non_system_count: usize,
         pub total_count: usize,
     }
     ```
   - `load_session_model_turn_counts_sqlx(pool, tenant_id, record_kind, session_ids: &[String]) -> StoreResult<HashMap<String, Vec<SessionModelTurnCount>>>`：
     - `session_ids.is_empty()` 直接返回 `Ok(HashMap::new())`。
     - 用 `sqlx::QueryBuilder` 展开字面量 `IN (?, ?, ...)` 走 `(tenant_id, session_id)` 索引（若 `session_ids.len() > 400` 分 chunk 批量查避免超 SQLite 绑定上限）：
       - 表名与提示索引依据 `record_kind`：
         - `ConversationRecordKind::Session` → `FROM conversation_turns t INDEXED BY idx_conversation_turns_tenant_session`
         - `ConversationRecordKind::Web` → `FROM web_record_turns t INDEXED BY idx_web_record_turns_tenant_session`
       - 查询语句骨架：
         ```sql
         SELECT t.session_id,
                TRIM(t.model) AS raw_model,
                SUM(CASE WHEN COALESCE(json_extract(t.process, '$.prompt_kind'), '') <> 'system' THEN 1 ELSE 0 END) AS non_system_count,
                COUNT(*) AS total_count
         FROM <table> t INDEXED BY <idx>
         WHERE t.tenant_id = ?
           AND t.model IS NOT NULL AND TRIM(t.model) != ''
           AND t.session_id IN (?, ?, ...)
         GROUP BY t.session_id, TRIM(t.model)
         ```

#### 3.2 SQL 列表过滤与聚合展示等价规则（核心一致性契约）

当过滤参数包含规范化非空原始模型列表 `matching_models_json`（每个元素为 `LOWER(TRIM(raw_model))`，由 Rust 内存中经 `LocalPricingResolver` 解析目标标签反推得到）时：
- 在 `store/conversations/conversation_repo/sessions.rs`（`ConversationSessionListFilter.matching_raw_models_norm: Option<&'a [String]>`）与 `store/conversations/web_record_repo/list.rs`（`matching_raw_models_norm: Option<&[String]>`）的 `WHERE` 子句中追加：
  ```sql
  AND (
      ?N IS NULL
      OR EXISTS (
          SELECT 1
          FROM <turns_table> mt
          WHERE mt.tenant_id = s.tenant_id
            AND mt.session_id = s.id
            AND mt.model IS NOT NULL
            AND TRIM(mt.model) != ''
            AND LOWER(TRIM(mt.model)) IN (SELECT value FROM json_each(?N))
            AND (
                COALESCE(json_extract(mt.process, '$.prompt_kind'), '') <> 'system'
                OR NOT EXISTS (
                    SELECT 1
                    FROM <turns_table> ns
                    WHERE ns.tenant_id = s.tenant_id
                      AND ns.session_id = s.id
                      AND COALESCE(json_extract(ns.process, '$.prompt_kind'), '') <> 'system'
                )
            )
      )
  )
  ```
- 若上层反推 `Some(empty_slice)`：绑定 `"[]"` 时 `EXISTS` 必为假，或在 `sessions.rs` Application 层直接短路返回 `Ok(Vec::new())`（推荐 Application 层直接短路，省去无效 SQL）。
- 当 `ConversationSessionListFilter` 与 `aggregate_session_model_tags` 对照验证时：**任何情况下都保证「筛选命中 ⇔ 列表卡片 `model_tags` 存在对应标签」**。

#### 3.3 Application Hydrator (`application/conversations/conversation_records/session_model_tags.rs`)

1. **`resolve_matching_raw_models_for_tags(pool, tenant_id, requested_tag_ids: Option<&[String]>) -> AppResult<Option<Vec<String>>>`**：
   - 去空白、去重；为空返回 `Ok(None)`；
   - 加载 `catalog = load_model_tags_sqlx(...)`，若 `catalog.is_empty()` 或请求标签在 `catalog` 中全不存在 → 返回 `Ok(Some(Vec::new()))`；
   - 加载 `pricing_rows = load_local_model_pricing_sqlx(...)`，找出 `row.tag_ids` 与 `requested_tag_ids` 有交集的底座集合 `matched_bases: HashSet<String>`（用 `normalize_model_name` 比对）；若为空 → 返回 `Ok(Some(Vec::new()))`；
   - 加载 `resolver = load_local_pricing_resolver_sqlx(...)`，收集 `load_distinct_observed_provider_models_sqlx` 与 `load_local_model_bindings_sqlx` 的全部 `raw_model`；
   - 凡 `resolver.resolve_base_model_id(&raw)` 落在 `matched_bases` 内的，收集 `normalize_raw_model(&raw)` 并去重返回 `Ok(Some(vec))`。
2. **`hydrate_session_list_model_tags(pool, tenant_id, record_kind, items: &mut [ConversationSessionListItem]) -> AppResult<()>`**：
   - 若 `items.is_empty()` 直接 `Ok(())`；
   - `let catalog = load_model_tags_sqlx(pool, tenant_id).await?;` 若为空直接 `Ok(())`；
   - 加载 `resolver` 与 `counts_map = load_session_model_turn_counts_sqlx(...)`；
   - 为每条 `item` 计算并赋值 `item.model_tags = aggregate_session_model_tags(...)`。
3. **`hydrate_session_detail_model_tags(pool, tenant_id, detail: &mut ConversationSessionDetail) -> AppResult<()>`**：
   - 收集 `detail.turns` 内所有去重非空 `turn.model.trim()`；若为空直接 `Ok(())`；
   - `let catalog = load_model_tags_sqlx(pool, tenant_id).await?;` 若为空直接 `Ok(())`；
   - 加载 `resolver`，对每个唯一 `raw_model` 计算 `ordered = resolve_ordered_tags(resolver.resolve_tag_ids(&raw_model), &catalog)`；仅当 `!ordered.is_empty()` 时插入 `detail.resolved_model_tags.insert(raw_model, ordered)`。

#### 3.4 前端契约 (`frontend/src/types/index.ts`, `services/conversations.ts`, `app/query/conversationQueries.ts`, `hooks/conversations/useConversationsController.ts`)

1. **`frontend/src/types/index.ts`**：
   - 从 `./usage` 引入/导出 `ModelTagDefinition`、`ModelTagTone`；
   - 新增：
     ```ts
     export interface SessionModelTagSummary {
       id: string;
       name: string;
       colorTone: ModelTagTone;
       turnCount: number;
       matchedModels?: string[];
     }
     ```
   - `ConversationSessionListItem` 新增：`model_tags?: SessionModelTagSummary[];`
   - `ConversationSessionDetail` 新增：`resolved_model_tags?: Record<string, ModelTagDefinition[]>;`
2. **`frontend/src/services/conversations.ts`**：
   - `ConversationSessionListParams` 新增 `model_tag_ids?: string[] | null;`；
   - `listConversationSessions` 与 `listWebRecordSessions` 非 Tauri fallback 同样按 `params.model_tag_ids` 对 `session.model_tags` 做 OR 过滤，保持离线预览行为一致。
3. **`frontend/src/app/query/conversationQueries.ts`**：
   - 新增 `conversationKeys.modelTags(scope)` 与 `modelTagsQueryOptions(scope)`（调用 `listModelTags()`）；
   - `conversationKeys.sessions`、`loadAllConversationSessionPages`、`conversationSessionsQueryOptions` 增加可选尾参 `modelTagIds: readonly string[] = []`（规范化为去空、排序、去重后的数组后再进 queryKey 和请求参数，防无效缓存键分裂）。
4. **`frontend/src/hooks/conversations/useConversationsController.ts`**：
   - 新增状态 `const [selectedModelTagIds, setSelectedModelTagIds] = useState<string[]>([]);`
   - 新增方法：`toggleModelTagFilter(tagId: string)`、`clearModelTagFilters()`（并在 `recordKind` 切换或需要时暴露清晰接口；且当设置页删改标签导致 `selectedModelTagIds` 出现已不存在的 `tagId` 时在页面用合法 ID 对账清理，防止永久筛选成空列表！）。

---

### 4. Phased Implementation Plan（按阶段严格串行执行）

#### Phase 1：Rust 读写契约、聚合 Hydrator 与列表筛选（`backend/asset_core`）

1. 更新 `domain/conversations/read_models.rs`（`ConversationSessionListItem.model_tags`、`ConversationSessionDetail.resolved_model_tags`）与 `application/conversations/params.rs`（`ConversationSessionListParams.model_tag_ids`）。
2. 新建 `store/conversations/conversation_repo/model_tags.rs`（+ `model_tags_tests.rs`），并在 `conversation_repo/mod.rs` 导出；更新 `store/conversations/conversation_repo/sessions.rs`、`import_records.rs`、`prefixes.rs`（若涉及 `list_conversation_sessions_by_id_fragment_sqlx` 保持兼容）及 `store/conversations/web_record_repo/list.rs` 增加 `matching_raw_models_norm` 筛选与新字段默认初始化；同时检查全仓所有 `ConversationSessionListItem { .. }` / `ConversationSessionDetail { .. }` 字面量构造点并补齐默认值。
3. 新建 `application/conversations/conversation_records/session_model_tags.rs`（+ `session_model_tags_tests.rs`）实现 3.3 节 3 个服务辅助函数，并接入 `conversation_records/sessions.rs` 的：
   - `list_conversation_sessions`（当 `model_tag_ids` 非空时优先走过滤路径而不走跳过过滤的 `direct_id_query` 快捷分支，并调 `hydrate_session_list_model_tags`）
   - `list_web_record_sessions`（同上，覆盖 Web 记录）
   - `get_conversation_session` & `get_web_record_session`（返回前调 `hydrate_session_detail_model_tags`）
4. 注意检验是否触及 Tauri/Engine Surface：由于只是向 `ConversationSessionListParams` 追加可选字段及向返回模型追加可选字段，无需新增 Tauri Command 或变更 `baseline_commands.txt`，但需运行 `pnpm check:surface-matrix` 确认无意外漂移。
5. **Phase 1 后端门禁**：
   ```bash
   set -o pipefail && export TMPDIR=/tmp && pnpm check:surface-matrix && pnpm guards:test && pnpm rust:fmt && pnpm rust:clippy && pnpm rust:test 2>&1 | cat
   ```

#### Phase 2：前端 Types / Services / Queries / Controller（`frontend/src/`）

1. 按 3.4 节更新 `frontend/src/types/index.ts`、`frontend/src/services/conversations.ts`（含 `conversations.test.ts`）。
2. 按 3.4 节更新 `frontend/src/app/query/conversationQueries.ts` 与 `conversationQueries.test.ts`。
3. 按 3.4 节更新 `frontend/src/hooks/conversations/useConversationsController.ts` 与 `useConversationsController.test.tsx`。
4. **双语 i18n 文案（`frontend/src/i18n/resources/{zh,en}/conversations.ts`）**：
   - `conversation.toolbar.modelTags`：`"模型标签"` / `"Model tags"`
   - `conversation.toolbar.modelTagsAll`：`"全部标签"` / `"All tags"`
   - `conversation.toolbar.modelTagsEmpty`：`"暂无可用标签"` / `"No tags yet"`
   - `conversation.toolbar.modelTagsManage`：`"管理模型标签…"` / `"Manage model tags…"`
   - `conversation.session.modelTagTooltip`：`"{{tag}} · {{count}} 轮（{{models}}）"` / `"{{tag}} · {{count}} turns ({{models}})"`
   - `conversation.session.moreModelTags`：`"+{{count}}"` / `"+{{count}}"`
   - `conversation.turnSidebar.tagFilterAria`：`"按模型标签筛选轮次"` / `"Filter turns by model tag"`
   - `conversation.turnSidebar.tagFilterAll`：`"全部 ({{count}})"` / `"All ({{count}})"`
   - `conversation.turnSidebar.tagFilterItem`：`"{{tag}} ({{count}})"` / `"{{tag}} ({{count}})"`
   - `conversation.turn.emptyForModelTagFilter`：`"当前标签下暂无匹配的轮次。"` / `"No turns match the selected model tag."`

#### Phase 3：会话浏览与详情左栏 UI 组件与页面接入（`frontend/src/`）

1. **新增共享标签胶囊组件 `frontend/src/components/conversations/ModelTagBadge.tsx`**：
   - `ModelTagBadge`：封装 Foundation `<Badge tone={colorTone}>`（`rounded-full normal-case tracking-normal`），支持 `size: "xs" | "sm"`；传入 `turnCount` / `matchedModels` 时用 `<Tooltip>` 包裹展示分布明细（严禁使用原生 `title=`）。
   - `ModelTagBadgeGroup`：接收标签列表与 `maxVisible`（列表卡片默认 `3`，左栏单轮卡片默认 `2`，正文头部可 `3`），按顺序截取前 `maxVisible` 个展示，超出部分折叠为 `Badge(tone="neutral")` 的 `+N` 胶囊并在 `<Tooltip>` 中列出完整折叠标签详情。
2. **新增工具栏筛选组件 `frontend/src/components/conversations/ModelTagFilterDropdown.tsx`**：
   - 沿用 `DataToolbar.tsx` 的 `DropdownMenuPrimitive` / `ToolbarDropdownButton` / `ToolbarDropdownContent` / `ToolbarDropdownCheckItem` 风格。
   - 展示：默认 `全部标签`、多选复选框行（带对应语义色小圆点）、已选时的 `清除筛选`、底部分割线 + **`管理模型标签…`** 按钮（点击关闭下拉并调用 `onManageModelTags()` → 触发 `onOpenSettings("conversations.pricing")`）。
3. **接入 Session 列表（`AppSessionBrowser.tsx` & `ConversationsPage.tsx`）**：
   - `AppSessionBrowser.tsx` 的 `SessionMetaChips` 在 `originBadge` / `ShortIdChip` 位置的最前面（紧靠左侧最醒目位置，或放在 `originBadge` 后、`ShortIdChip` 前）渲染 `ModelTagBadgeGroup`；`session.model_tags` 为空时不渲染任何节点。
   - `ConversationsPage.tsx`：
     - 用 `useQuery(modelTagsQueryOptions(activeScope))` 获取当前可用模型标签（`const availableModelTags = modelTagsQuery.data ?? [];`）；
     - 同步生效标签集合清理：若 `availableModelTags` 加载完毕且 `selectedModelTagIds` 中含已删除的 ID，过滤回收避免幽灵条件锁死列表；
     - 在 `DataToolbar` 的 `leading` 区域接入 `ModelTagFilterDropdown`；
     - 将 `selectedModelTagIds` 传入 `conversationSessionsQueryOptions(...)` 及 `refreshCatalog()` 的 `fetchQuery` 参数中；
     - **深链导航防拦截**：当 `navigationTarget` 在当前 `sessions` 找不到对应 `sessionId` 且 `selectedModelTagIds.length > 0` 时，不立即报错“会话不存在”，而是先调用 `clearModelTagFilters()` 等会话目录无过滤刷新后再决定打开或报错。
4. **接入 Session 详情左栏与正文头部（`ConversationsPage.tsx` & `ConversationTurn.tsx`）**：
   - 抽取轻量组件 `frontend/src/components/conversations/SessionTurnSidebarTagFilter.tsx`（使用主题语义胶囊样式 + 选中态高光，遵守 `rounded-full` 标尺）。
   - 更新 `ConversationsPage.tsx` 的 `SessionTurnWorkspace`：
     - 基于 `systemFilteredTurns` 与 `session.resolved_model_tags` 统计当前可见轮次命中的标签计数列表 `sidebarTagEntries`（按 `resolved_model_tags` 携带的定义或出现顺序合并去重）；
     - 若 `sidebarTagEntries.length > 0`（或当前在过滤态），在左栏 `ColumnPanel` 头部下方、滚动列表上方渲染 `SessionTurnSidebarTagFilter`；
     - `displayedTurns` = `selectedSidebarTagId ? systemFilteredTurns.filter(...) : systemFilteredTurns`（正交 AND）；若为空渲染 `t("conversation.turn.emptyForModelTagFilter")`；
     - 按 2.5 红线绑定 `currentSessionId`，支持搜索命中自动穿透解除筛选以及选中项消失自动切到第一条可见轮次；
     - `TurnListItem` 在 `#N`（与可选 `系统` 徽章）后渲染 `<ModelTagBadgeGroup size="xs" maxVisible={2} />`。
   - 更新 `ConversationTurn.tsx`：
     - `TurnPreview` 从 `session.resolved_model_tags?.[turnDetail.turn.model?.trim() ?? ""] ?? []` 取出当前轮标签传入 `ConversationTurn`（`modelTags?: readonly ModelTagDefinition[]`）；
     - 在 `ConversationTurn` Prompt 块头部现有裸 `model.turn.model` `Badge` 紧邻右侧渲染 `<ModelTagBadgeGroup size="sm" maxVisible={3} />`。
5. 补齐并运行前后端全量测试与质量门禁。

---

## Testing Decisions

- **什么构成好测试**：所有测试只断言外部可观察契约——SQLite 查询在非系统/全系统轮边界下返回与列表筛选完全一致的结果集、无标签零开销路径、`ConversationSessionDetail.resolved_model_tags` 字典精简度、React 渲染卡片与过滤交互、搜索跳转自动穿透、多语言 key 对齐及架构边界守卫。
- **核心测试接缝（Testing Seams） & 先例（Prior Art）**：
  - Store & Application 单测：`backend/asset_core/src/store/conversations/conversation_repo/model_tags_tests.rs`、`backend/asset_core/src/application/conversations/conversation_records/session_model_tags_tests.rs`、`conversation_repo_tests.rs`、`web_record_repo_tests.rs`
  - 前端 Query / Controller / UI 单测：`frontend/src/app/query/conversationQueries.test.ts`、`frontend/src/hooks/conversations/useConversationsController.test.tsx`、`frontend/src/pages/conversations/ConversationsPage.test.tsx`、`frontend/src/components/conversations/ConversationTurn.test.tsx`、`frontend/src/architectureBoundaries.test.ts`
- **终验门禁（必须全部绿灯）**：
  1. Surface Matrix & Guards：`pnpm check:surface-matrix && pnpm guards:test`
  2. Rust 全量门禁：`set -o pipefail && export TMPDIR=/tmp && pnpm rust:fmt && pnpm rust:clippy && pnpm rust:test 2>&1 | cat`
  3. 前端全量门禁：`pnpm typecheck && pnpm lint && pnpm test && pnpm build && pnpm knip`

---

## Out of Scope

- **严禁新增任何 SQLite migration**（一切 Schema 与索引变更必须在 Spec 01 内完成）。
- **严禁在 `ConversationsPage.tsx` 或前端任意组件中重写 `canonical_base_model` 规则或直接消费原始字符串做客户端归并**（所有身份归并与标签映射必须出自 Rust `LocalPricingResolver`）。
- **不在全局搜索弹窗（`ConversationSearchDialog`）新增高价值标签筛选维度**（本 Spec 聚焦 Session 列表、工具栏筛选与 Session 详情左/右侧定位，避免搜索索引再做代际重建）。
- **暂不在 `aiwc` CLI 输出或大纲中新增 `model_tags` 字段**（保持 CLI 契约稳定）。

---

## Further Notes

- **运行单个 Vitest 测试**：务必使用 `npx vitest run --config frontend/vite.config.ts <path>`。
- **运行 Rust 测试**：必须显式携带 `TMPDIR=/tmp` 且运行 `--workspace`。
- **与 Spec 01（[#301](https://github.com/util6/assetiweave/issues/301)）的严格串行关系**：Spec 02 强依赖 [#301](https://github.com/util6/assetiweave/issues/301) 中的 `model_tags.rs`、`model_tag_repo.rs`、`local_pricing.rs::resolve_tag_ids`、`load_distinct_observed_provider_models_sqlx` 与 `listModelTags` 前端服务先行合入后再开始实施。
