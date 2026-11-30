# Spec 03：独立「模型管理」设置父类、原始/底座三页拆分与 UI 视觉统一

> **GitHub Issue**：[#304](https://github.com/util6/assetiweave/issues/304)（`enhancement`、`ready-for-agent`）  
> **执行受众**：面向 Flash / `implement` 执行流水线的确定性实施规格书。  
> **前置基线与关联工单**：承接并收口 [#301](https://github.com/util6/assetiweave/issues/301)（[`01-spec-model-tags-zero-table-storage-and-settings.md`](./01-spec-model-tags-zero-table-storage-and-settings.md)）与 [#302](https://github.com/util6/assetiweave/issues/302)（[`02-spec-model-tags-conversation-discovery.md`](./02-spec-model-tags-conversation-discovery.md)）：重构 #301 遗留的混杂模型设置页，并将 #302 新增的会话工具栏「管理模型标签…」深链直连至新「模型标签」子页、统一复用 #302 的 `ModelTagBadge` 视觉语言。

---

## Problem Statement

在 [#301](https://github.com/util6/assetiweave/issues/301) 与 [#302](https://github.com/util6/assetiweave/issues/302) 落地后，模型管理的数据层早已明确拆分为两类领域对象——**原始模型绑定台账（`local_model_bindings`）**与**规范底座模型（`local_model_pricing`）**，但前端设置界面与部分跨层交互仍沿用历史单页结构，暴露出三类核心问题：

1. **设置入口归属错位**：全局设置中仍把模型能力混在「对话记录 → 模型价格与计费（`conversations.pricing`）」单个页面里，同时堆砌汇率同步、标签词典 CRUD、原始模型匹配/改绑/忽略、单价编辑锁价与底座打标五类职责，认知负荷过高；模型管理本身属于跨工作区的基础能力，应独立成与「通用」「工作台」「Agent」「对话记录」并列的设置父类。
2. **类与对象边界混淆**：现有 `ConversationPricingSettingsPanel` + `ModelPricingTable` 以**原始模型（`raw_model`）**为表格行展开，却在每一条原始模型行上直接操作只属于**规范底座模型（`base_model_id`）**的单价锁定与模型标签：
   - 当同一底座模型（如 `gemini-4-neon`）对应 4 条不同原始写法时，表格被迫重复展示 4 份完全相同的单价与标签编辑入口，且锁价后还会把原始模型的匹配来源徽章从「自动匹配」覆盖为「自定义锁定」，混淆“绑定关系来源”与“底座价格锁定状态”；
   - 原有忽略入口仅放开给未匹配行，无法忽略被算法误匹配（如 `auto`、`default`）的非异常原始模型；
   - 按底座模型直接锁价（`set_model_pricing_lock`）与打标（`set_model_tags`）时，若某底座恰好同时是某条自定义改绑目标或存在同名原始模型改绑，后端校验路径可能被 `ledger_rebind_target` 或 `canonical_base_model` 误伤。
3. **UI 视觉不一致与 Emoji 违和**：
   - 在 `ModelPricingTable.tsx`、`ModelRebindPickerDialog.tsx` 与 `ConversationPricingSettingsPanel.tsx` 的锁价徽章、表头说明、价目预览与成功提示中混入了 `🔒` / `🔓` emoji 以及 `【】` 方头括号，破坏全仓统一使用的 Lucide 线性图标与精致 Mac 工业质感；
   - 大块静态设置容器与整张数据表格误用了带 `hover:translate-y-[var(--theme-hover-lift)]` 悬停上浮动画的 `Panel variant="default"`，导致鼠标划过表格时整块区域跟随跳动；
   - 表格顶部手写 `h-9` 裸搜索框与行内参差不齐的 `h-7` / `h-8` 矮按钮偏离 `DataToolbar` / `ToolbarSearch` / `PillTabs` 黄金参考系（`AgentSettingsPanel.tsx` 与 `ConversationsPage.tsx`）；
   - 状态列在同一单元格堆叠 2～3 枚重复语义徽章（如「已定价（免费）+ 已忽略」），且存在大量散落的 `text-[11px]` 魔法字号与 `destructive` / `status-remove` 语义混用。

---

## Solution

保持**零 SQLite 表变更、零 Tauri 命令变更、向后兼容既有 DTO 与深链**，从设置信息架构、后端双实体视图与前端 UI 规范三个维度一次收口：

1. **建立独立「模型管理（`models`）」父类，按对象边界拆分为 3 个子页面**：
   - **`models.bindings`（模型匹配 / Model Mapping）** — 操作对象：**原始模型（`RawModelBindingEntryDto`）**。专注于维护「原始模型 ↔ 底座模型」的算法自动匹配展示、手动改绑、恢复自动与忽略/恢复原始模型（放开至任意非忽略原始模型），不含任何单价、锁价或标签操作，也不混入孤儿底座。
   - **`models.pricing`（底座价格 / Base Model Pricing）** — 操作对象：**规范底座模型（`BaseModelEntryDto`）**。顶部保留「参考汇率与在线同步」卡片（复用 ADR-0017 任务中心进度驱动），下方表格按**唯一规范底座模型**去重成行，展示覆盖的关联原始模型列表、生效人民币单价、行内改价（自动锁定）与解锁回落参考价。
   - **`models.tags`（模型标签 / Model Tags）** — 操作对象：**标签词典 + 规范底座模型（`BaseModelEntryDto`）**。顶部为「模型标签管理」词典预览栏（仅展示前 5 个高优先级标签，`管理全部…` 打开词典详情弹窗完成搜索、CRUD 与优先级重排），下方表格按**唯一规范底座模型**成行（每行最多展示 3 枚已选标签 + `+N` 胶囊，点击打开底座标签详情弹窗），无需再通过“同底座原始写法同步生效”的补丁话术弥补对象错位。
   - **兼容路由与深链对接**：保留 `SettingsPanelId` 中的 `"conversations.pricing"`（标记 `@deprecated`）并在 `normalizeSettingsPanelId` 中归一化为 `"models.pricing"`；会话用量页 `UsageHeader` 按钮直达 `"models.pricing"`，#302 会话工具栏筛选下拉「管理模型标签…」直达 `"models.tags"`。
2. **后端零新表、零新命令、权威双实体输出**：
   - 在 `ModelPricingCatalogDto` 追加权威 `raw_models: Vec<RawModelBindingEntryDto>` 与 `base_models: Vec<BaseModelEntryDto>`（保留 `local_models` 向后兼容）；在 `ModelPricingStatusDto` 追加 `raw_models_count` 与 `base_models_count`（保留 `local_models_count`）。
   - `raw_models` 的 `match_source` 严格收敛为纯绑定来源（`"auto_matched" | "manual_rebind" | "unmatched" | "ignored"`），绝不被 `user_override` 污染；`base_models` 由 `LocalPricingResolver` 在服务端完成按规范底座去重聚合、关联原始模型汇总及孤儿有效/已打标底座保留。
   - 修复 `AppService::normalize_lock_base_id` 与 `AppService::resolve_taggable_base_id` 在按 `base_model_id` 直写时的边界问题。
3. **AssetIWeave UI 全面视觉统一与 Emoji 清零**：
   - 全量清零 `🔒` / `🔓` emoji 与 `【】` 括号，改用 Lucide `<Lock />` / `<Unlock />` 线性图标及 `「」` 统一文案；
   - 三页统一对齐 `AgentSettingsPanel.tsx` 的 `mx-auto w-full max-w-5xl space-y-5 pb-8` 版心与呼吸节奏，静态面板改用无上浮跳动的 `Panel variant="muted"` / 静态玻璃容器；
   - 三页列表工具栏统一采用「左侧 `<PillTabs size="sm">` 分段筛选 + 右侧 `<ToolbarSearch>` 标准搜索框」；
   - 状态列收敛为每行单枚带图标的语义徽章，标签徽章统一复用 #302 的 `ModelTagBadge` 视觉语言，价格数字开启 `font-mono tabular-nums`，按钮与图标动作回归标准 `Button` 规格与 `<Tooltip>`。

---

## User Stories

1. 作为 AssetIWeave 用户，我希望在全局设置侧栏看到独立于「对话记录」的**「模型管理」**父类分组，并清晰分为**「模型匹配」「底座价格」「模型标签」**三个子页面，使每一页只聚焦一类职责与对象。
2. 作为需要核对算法自动归并准确度的用户，我希望在**「模型匹配」**页面只看到本地真实出现过的原始模型列表（不包含已孤立的底座行），清楚查看每条原始模型被自动匹配或手动改绑到了哪个底座模型，而不会被“自定义锁定”等价格状态误导匹配来源。
3. 作为处理脏数据或误匹配原始模型的用户，我希望在**「模型匹配」**页面不仅能改绑和忽略未匹配的文本，还能对任意非忽略原始模型（即使算法将其自动匹配到了某个底座）执行「忽略」，并在需要时随时「恢复」，同时支持按 `全部 / 未匹配 / 手动改绑 / 已忽略` 分段筛选。
4. 作为维护模型计费单价的用户，我希望在**「底座价格」**页面看到按**规范底座模型**去重聚合后的唯一行，在「关联原始模型」列一眼看清该底座覆盖了哪些原始写法（以及独立孤儿底座），并在该行一次编辑单价或解锁回落参考价，不再在多条原始别名行上重复操作。
5. 作为在 #301 / #302 工作流中高频使用标签分类高价值会话的用户，我希望在**「模型标签」**页面上方直接管理标签词典及展示优先级，并在下方以**规范底座模型**为单位直接勾选/取消多标签，点击会话列表工具栏的「管理模型标签…」时能直接落在这个页面。
6. 作为在「底座价格」或「模型标签」页面发现仍有未匹配原始模型的用户，我希望页面给出轻量提示条并提供一键跳转到「模型匹配」页面的按钮，顺畅完成“先绑定底座 → 再调价或打标”的工作流。
7. 作为对桌面 UI 精致度有要求的用户，我希望设置页内彻底消除违和的 `🔒`/`🔓` emoji、悬停整表抖动、参差矮按钮与重复状态徽章，锁价、标签与搜索工具栏与「Agent 设置」及「对话记录」保持完全一致的 AssetIWeave UI 玻璃态线性风格。
8. 作为仍通过旧版快捷入口或会话用量页进入设置的用户，我希望从用量页「模型资费设置」按钮进入时直达「底座价格」，且历史 `"conversations.pricing"` 面板标识仍能无感自动跳转到「底座价格」。
9. 作为插件与底层契约维护者，我希望本次重构零数据库迁移、零新增 Tauri 命令、不破坏现有 `local_models` / `ModelPricingCatalog` 兼容契约，并确保所有前端架构边界门禁与 `knip` 无用代码检测零告警通过。

---

## Implementation Decisions

### 1. Locked Decisions（全部已拍板，执行时严禁擅自更改）

| 决策项 | 锁定结论 |
|---|---|
| **设置父类与三子页布局** | 在 `GlobalSettingsDialog` 侧栏将 `models`（「模型管理」/ `Models`）设为独立顶层分组，置于 `agents` 之后、`conversations` 之前，并从 `conversations` 下移除旧 `conversations.pricing`。下设 3 个子页面：<br>1. `models.bindings`：「模型匹配」/ `Model Mapping`（操作对象：原始模型）<br>2. `models.pricing`：「底座价格」/ `Base Model Pricing`（操作对象：规范底座模型 + 汇率同步）<br>3. `models.tags`：「模型标签」/ `Model Tags`（操作对象：标签词典 + 规范底座模型） |
| **旧面板 ID 与外部深链路由** | - `SettingsPanelId` 新增 `"models.bindings" \| "models.pricing" \| "models.tags"`；保留 `"conversations.pricing"` 为 `@deprecated`，在 `normalizeSettingsPanelId` 中自动映射为 `"models.pricing"`。<br>- `UsageHeader.tsx`（「模型资费设置」）跳转 `"models.pricing"`。<br>- `ConversationsPage.tsx` 工具栏下拉「管理模型标签…」（#302 引入）跳转 `"models.tags"`。 |
| **后端零迁移、零新命令** | **0 SQLite migration、0 新增/修改 Tauri Command**。`get_model_pricing_catalog` 与 `get_model_pricing_status` 保持原命令名与豁免口径，只在返回 DTO 中追加字段。 |
| **双实体权威视图契约** | - `ModelPricingCatalogDto` 追加 `raw_models: Vec<RawModelBindingEntryDto>` 与 `base_models: Vec<BaseModelEntryDto>`，保留 `local_models` 与 `model_tags` 向后兼容。<br>- `ModelPricingStatusDto` 追加 `raw_models_count` 与 `base_models_count`，保留 `local_models_count`。<br>- **绝不新增**名为 `models` 或 `modelsCount` 的 JSON 字段（防止破坏既有负向契约测试）。 |
| **`raw_models` 纯净绑定语义** | `raw_models` 仅来源于 `ctx.bindings ∪ distinct_local`，**绝不包含孤儿底座行**；`match_source` 仅表达绑定语义：`"auto_matched" \| "manual_rebind" \| "unmatched" \| "ignored"`，绝不因底座锁价而变成 `"user_override"`。 |
| **任意非忽略原始模型均可忽略** | 在「模型匹配」页中，放开「忽略」操作至**所有 `!entry.isIgnored` 的原始模型**（不再仅限于未匹配/脏文本），忽略后该原始模型归入「已忽略」筛选并支持随时「恢复」。 |
| **`base_models` 聚合与孤儿策略** | 按 `same_pricing_base` 聚合所有非忽略 `raw_models.matched_model_id`，汇总去重排序后的 `raw_models: Vec<String>`；孤儿有效/已打标 `local_model_pricing` 行（非仅对应已忽略原始模型）以 `raw_models: []` 补入 `base_models`。 |
| **跨页引导规则** | 当存在 `unmatchedRawCount > 0` 时，「底座价格」与「模型标签」表头下方展示轻量信息条，提示“有 N 个原始模型尚未匹配到底座”，并提供按钮跳转 `models.bindings`。 |
| **标签有限展示与详情弹窗** | 1. **上方标签词典栏（`ModelTagManagerBar`）**：默认仅预览前 **5** 个高优先级标签（`#1 ~ #5`）与总数徽章；超出时显示 `+N 更多，查看全部` 胶囊，右上角始终提供 `管理全部 (N)…` 与 `+ 新建标签` 入口。<br>2. **词典管理详情弹窗（`ModelTagDictionaryDialog`）**：`<DialogFrame layer="nested">` 承载完整标签词典，支持按标签名搜索、定高滚动列表（展示 `#优先级`、标签胶囊、已绑定底座计数、上移/下移、编辑、删除）与 `+ 新建标签`（子弹窗使用 `layer="top"`）。<br>3. **表格标签列（`ModelTagCell`）**：每行最多仅展示 **3** 枚按词典优先级排序的已绑定标签（复用 `ModelTagBadge` 样式 + `+N` 溢出胶囊，未打标显示 `+ 选择标签`），点击单元格打开底座标签详情弹窗。<br>4. **底座标签详情弹窗（`BaseModelTagsDetailDialog`）**：`<DialogFrame layer="nested">` 承载单底座多标签配置，展示底座 ID、厂商与关联原始模型摘要、已绑定标签区（可点 `×` 移除）、标签搜索框 + 全部标签定高滚动勾选列表、快捷 `+ 新建标签`（`layer="top"`），以及 `清空标签` / `完成` 标准 `h-10` 底栏。 |
| **UI 视觉统一与 Emoji 清零** | 1. 彻底清除所有 `🔒` / `🔓` emoji 与 `【】` 括号，改用 Lucide `<Lock />` / `<Unlock />` 与 `「」`；<br>2. 大卡片与表格容器使用静态玻璃风格（`Panel variant="muted"` 或静态容器，禁止用带 `hover:translate-y` 的 `Panel variant="default"` 包裹大表格），统一 `mx-auto w-full max-w-5xl space-y-5 pb-8` 版心；<br>3. 筛选工具条统一使用 `左侧 <PillTabs size="sm"> + 右侧 <ToolbarSearch>`；<br>4. 状态列收敛为每行单枚语义徽章；标签渲染复用 `ModelTagBadge` 样式；数字列开启 `tabular-nums`；<br>5. 清除 `text-[11px]` 等魔法字号，统一使用标准排版与语义 Token。 |
| **旧文件与基线清理** | 移除被替代的 `ConversationPricingSettingsPanel.tsx`、`ModelPricingTable.tsx`、`ConversationPricingSettingsPanel.test.tsx`，并同步从 `scripts/native-title-baseline.json` 删除 `ModelPricingTable.tsx` 条目。 |

---

### 2. Flash 执行防踩坑红线（Hard Guardrails — 动手前必读）

1. **兼容字段与禁止字段红线**：
   - `ModelPricingCatalogDto` 必须继续保留 `local_models`、`ModelPricingStatusDto` 必须继续保留 `local_models_count`，以便所有存量 Rust 测试（#254 / #301）继续编译与通过；
   - **严禁**把新字段命名为 `models` 或 `modelsCount`——`conversation_pricing_tests.rs` 与 `usage.test.ts` 中存在显式断言 `!object.contains_key("models")` / `expect("models" in catalog).toBe(false)`。
2. **Surface Matrix 零漂移红线**：
   - 不新增、不修改、不删除任何 Tauri Command 名称与签名，不修改生成文件；Phase 1 与终验必须通过 `pnpm check:surface-matrix`。
3. **底座直写防误伤红线（`conversation_pricing.rs`）**：
   - **`save_model_price_entry`**：新「底座价格」表格保存单价时传 `rawModel: ""`、`matchedModelId: base.baseModelId`、`modelPatterns: [base.baseModelId]`；`normalize_entry_base_id` 在 `raw_model` 为空时直接回落 `entry_base_id(entry)` 写入目标规范底座。
   - **`normalize_lock_base_id(&self, model_id: &str)`**：必须**先**检查 `model_id` 是否为任意活跃 `Rebind` 绑定的 `target_base_model_id`，或是否已存在于 `local_model_pricing` 且自身就是规范名（`canonical_base_model(model_id).as_deref().map(normalize_raw_model) == Some(normalize_raw_model(model_id))`）；命中即直接返回该底座 ID，避免在同名原始模型被改绑别处时误解锁其他底座，同时**绝不能破坏**既有单测 `locking_a_display_name_locks_the_canonical_base_only`（展示名 `"Gemini 4 Neon (High)"` 仍必须归并锁定到 `"gemini-4-neon"`）。
   - **`resolve_taggable_base_id(&self, ctx, clean_id)`**：必须**先**检查 `clean_id` 是否为任意活跃 `Rebind` 绑定的 `target_base_model_id`，命中即直接返回该目标 ID（防止带日期或自定义后缀的改绑目标被 `canonical_base_model` 截断写错 key）；其余继续走 `is_ignored` → `resolve_base_model_id` → 既有规范行校验，确保既有单测中“已忽略模型拒绝打标”“脏文本拒绝打标”继续通过。
4. **前端 `QueryClientContext` 安全获取（严禁 `useQueryClient()`）**：
   - `ModelManagementSettingsPanel.test.tsx` 等组件单测直接渲染面板而不包裹 `QueryClientProvider`。必须保持 `useContext(QueryClientContext)` 可选读取，仅在非空时执行 `void queryClient.invalidateQueries({ queryKey: ["tenant"] })`。
5. **删除旧文件时必须同步更新 `native-title-baseline.json`**：
   - `frontend/src/architectureBoundaries.test.ts` 会对 `scripts/native-title-baseline.json` 中列出的每个文件路径执行 ESLint 文件扫描；删除 `ModelPricingTable.tsx` 时若未同步删除该 JSON 中的 `"frontend/src/components/settings/ModelPricingTable.tsx": 5`，`pnpm test` 必挂。
6. **AssetIWeave UI & ESLint 双门禁红线**：
   - 全新及修改的 `.tsx` 文件严禁新增任何原生 `title=` 属性（全部使用 `<Tooltip>` 或 `aria-label`）；
   - 严禁使用 `rounded-sm` / `rounded-md`、裸 `truncate` / `line-clamp-*`（统一 `<TruncatedText>`）、硬编码 Hex/RGB 或 Tailwind 默认调色盘（如 `bg-gray-*` / `text-blue-*`）；
   - 弹窗统一使用 `<DialogFrame>`，底栏按钮保持 `h-10`（`variant="outline"` / `variant="default"`）；分段切换统一使用 `<PillTabs size="sm">`；
   - 新文件与重构文件均控制在 **500 行以内**。
7. **Rust 与 Vitest 运行环境约束**：
   - Rust 命令必须显式带 `TMPDIR=/tmp` 且运行 `--workspace`；
   - 单个 Vitest 运行命令：`npx vitest run --config frontend/vite.config.ts <path>`。

---

### 3. Exact Data Contract & Symbol Inventory（跨层精确契约）

#### 3.1 Rust Domain DTOs & Resolver (`backend/asset_core/src/domain/conversations/`)

1. **`usage.rs`**：
   - **`RawModelBindingEntryDto`**：
     ```rust
     #[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
     #[serde(rename_all = "camelCase")]
     pub struct RawModelBindingEntryDto {
         pub provider: String,
         pub raw_model: String,
         #[serde(default)]
         pub matched_model_id: Option<String>,
         pub match_source: String,
         #[serde(default)]
         pub is_ignored: bool,
         #[serde(default)]
         pub is_manual_rebind: bool,
     }
     ```
   - **`BaseModelEntryDto`**：
     ```rust
     #[derive(Debug, Clone, Serialize, Deserialize, JsonSchema, PartialEq)]
     #[serde(rename_all = "camelCase")]
     pub struct BaseModelEntryDto {
         pub base_model_id: String,
         pub provider: String,
         #[serde(default)]
         pub raw_models: Vec<String>,
         pub currency: String,
         pub input_per_million: f64,
         pub cache_read_per_million: f64,
         pub cache_write_per_million: f64,
         pub output_per_million: f64,
         pub reasoning_per_million: f64,
         #[serde(default)]
         pub raw_currency: Option<String>,
         #[serde(default)]
         pub raw_input_per_million: Option<f64>,
         #[serde(default)]
         pub raw_output_per_million: Option<f64>,
         #[serde(default)]
         pub price_locked: bool,
         #[serde(default)]
         pub tag_ids: Vec<String>,
     }
     ```
   - **`ModelPricingStatusDto`**：保留 `local_models_count`，新增 `#[serde(default)] pub raw_models_count: usize` 与 `#[serde(default)] pub base_models_count: usize`。
   - **`ModelPricingCatalogDto`**：保留 `local_models` 与 `model_tags`，新增 `#[serde(default)] pub raw_models: Vec<RawModelBindingEntryDto>` 与 `#[serde(default)] pub base_models: Vec<BaseModelEntryDto>`。
2. **`local_pricing.rs`**：
   - `LocalPricingResolver` 新增公开方法：
     ```rust
     pub fn resolve_base_effective(&self, provider: &str, base_model_id: &str) -> ResolvedLocalPrice {
         self.price_base(provider, base_model_id)
     }
     ```
3. **`application/conversations/usage_dto.rs` & `application/conversations/mod.rs`**：
   - 同步 re-export `RawModelBindingEntryDto` 与 `BaseModelEntryDto`。

#### 3.2 Rust Application Views & Write Paths (`backend/asset_core/src/application/conversations/`)

1. **`conversation_pricing_view.rs`**：
   - 新增 `pub(super) struct PricingCatalogViews { pub(super) local_models: Vec<ModelPriceEntryDto>, pub(super) raw_models: Vec<RawModelBindingEntryDto>, pub(super) base_models: Vec<BaseModelEntryDto> }` 及 `pub(super) fn build_pricing_catalog_views(ctx: &ActivePricingContext, distinct_local: Vec<DistinctUsageModelInfo>) -> PricingCatalogViews`。
   - **`raw_models` 构建与排序规则**：
     - 仅遍历 `collect_raw_model_candidates(ctx, distinct_local)`（`ctx.bindings ∪ distinct_local`，按 `normalize_raw_model` 去重），不追加孤儿底座。
     - `match_source` 仅从绑定语义映射：`Ignored` → `"ignored"`（`matched_model_id = None, is_ignored = true, is_manual_rebind = false`）；`ManualRebind` → `"manual_rebind"`（`is_manual_rebind = true`）；其他带非空 `base_model_id` → `"auto_matched"`；其余 → `"unmatched"`。
     - 排序：未匹配（`!is_ignored && matched_model_id.is_none()`）置顶 → 已匹配 → 已忽略置底；同组按 `provider`（ASCII 忽略大小写再精确）→ `raw_model`（ASCII 忽略大小写再精确）。
   - **`base_models` 构建与排序规则**：
     - 聚合所有非忽略且 `matched_model_id` 非空的 `raw_models`，用 `same_pricing_base` 合并同底座（若既有累加 key 为带日期后缀而新 key 恰好是其剥离日期的规范名，切换为无日期规范名），去重并排序 `raw_models: Vec<String>`。
     - 补入满足 `row.is_effective() || !ordered_tag_ids(ctx, &row.tag_ids).is_empty()`、未出现在上述底座集合且非「仅对应已忽略原始模型」的孤儿 `ctx.local_rows`（`raw_models: Vec::new()`）。
     - `provider` 优先取 `ctx.resolver.row(&base_model_id)` 的非空 `provider`，否则取关联原始模型首个非空 `provider`，否则 `""`。
     - 单价调用 `ctx.resolver.resolve_base_effective(&provider, &base_model_id)` 并用 `round_cny` 取两位小数；`tag_ids` 按 `model_tags` 词典顺序返回。
     - 排序：未定价（`!price_locked && input_per_million <= 0.0 && output_per_million <= 0.0`）置顶 → `provider` → `base_model_id`。
2. **`conversation_pricing.rs`**：
   - `build_pricing_status` 与 `get_model_pricing_catalog` 改调 `build_pricing_catalog_views` 并填充全部计数与列表字段；
   - 按 2.3 节红线更新 `normalize_lock_base_id` 与 `resolve_taggable_base_id`。

#### 3.3 Frontend Types & Mock Service (`frontend/src/`)

1. **`frontend/src/types/usage.ts`**：
   - 新增：
     ```ts
     export type RawModelMatchSource =
       | "ignored"
       | "manual_rebind"
       | "auto_matched"
       | "unmatched";

     export interface RawModelBindingEntry {
       provider: string;
       rawModel: string;
       matchedModelId?: string | null;
       matchSource: RawModelMatchSource | string;
       isIgnored: boolean;
       isManualRebind: boolean;
     }

     export interface BaseModelEntry {
       baseModelId: string;
       provider: string;
       rawModels: string[];
       currency: string;
       inputPerMillion: number;
       cacheReadPerMillion: number;
       cacheWritePerMillion: number;
       outputPerMillion: number;
       reasoningPerMillion: number;
       rawCurrency?: string | null;
       rawInputPerMillion?: number | null;
       rawOutputPerMillion?: number | null;
       priceLocked: boolean;
       tagIds: string[];
     }
     ```
   - `ModelPricingCatalog` 增加 `rawModels?: RawModelBindingEntry[]`、`baseModels?: BaseModelEntry[]`；
   - `ModelPricingStatus` 增加 `rawModelsCount?: number`、`baseModelsCount?: number`。
2. **`frontend/src/services/usage.ts`**：
   - 在 `!isTauriRuntime()` 浏览器预览模式下补全 `buildMockRawModels()` 与 `buildMockBaseModels()`（与后端聚合/排序语义一致，含多原始写法聚合到同一底座、孤儿锁定底座、未匹配与已忽略原始模型）；
   - `getModelPricingCatalog()` 返回 `rawModels` 与 `baseModels`；`buildMockPricingStatus()` 返回 `rawModelsCount` 与 `baseModelsCount`。

#### 3.4 Settings Schema, Navigation, i18n & Deep Links (`frontend/src/`)

1. **`frontend/src/store/settings/settingsSchema.ts`**：
   - `SettingsPanelId` 移除作为活跃面板使用的旧定位并新增 3 个新 ID，保留 `"conversations.pricing"` 为 `@deprecated`：
     ```ts
     export type SettingsPanelId =
       | "general.appearance"
       | "general.memory"
       | "general.promptOptimization"
       | "general.typography"
       | "general.storage"
       | "workspace.menu"
       | "workspace.shortcuts"
       | "agents.market"
       | "agents.settings"
       | "models.bindings"
       | "models.pricing"
       | "models.tags"
       /** @deprecated Kept for links from older desktop builds. */
       | "general.agents"
       | "conversations.sessions"
       | "conversations.translation"
       | "conversations.adapters"
       /** @deprecated Replaced by models.pricing. */
       | "conversations.pricing";
     ```
2. **`frontend/src/i18n/resources/zh/settings.ts` & `en/settings.ts`**（双语严格对称）：
   - 新增键：
     - `"settings.group.models"`: `"模型管理"` / `"Models"`
     - `"settings.scope.models"`: `"模型管理"` / `"Model settings"`
     - `"settings.section.modelBindings"`: `"模型匹配"` / `"Model Mapping"`
     - `"settings.section.modelPricing"`: `"底座价格"` / `"Base Model Pricing"`
     - `"settings.section.modelTags"`: `"模型标签"` / `"Model Tags"`
   - 移除已无引用的 `"settings.section.conversationPricing"`。
3. **`frontend/src/components/settings/GlobalSettingsDialog.tsx`**：
   - `normalizeSettingsPanelId`：
     ```ts
     function normalizeSettingsPanelId(panelId: SettingsPanelId): SettingsPanelId {
       if (panelId === "general.agents") return "agents.market";
       if (panelId === "conversations.pricing") return "models.pricing";
       return panelId;
     }
     ```
   - `settingGroups` 在 `agents` 之后、`conversations` 之前插入 `models` 分组，panels 顺序为：`models.bindings`（`Link2`）、`models.pricing`（`Coins`）、`models.tags`（`Tags`）；从 `conversations.panels` 中移除 `conversations.pricing`。
   - 内容区渲染：
     ```tsx
     {(activePanel === "models.bindings" ||
       activePanel === "models.pricing" ||
       activePanel === "models.tags") && (
       <ModelManagementSettingsPanel
         onOpenPanel={openPanel}
         view={
           activePanel === "models.bindings"
             ? "bindings"
             : activePanel === "models.tags"
               ? "tags"
               : "pricing"
         }
       />
     )}
     ```
4. **外部深链更新**：
   - `frontend/src/components/conversations/usage/UsageHeader.tsx`：`openSettings("models.pricing")`
   - `frontend/src/pages/conversations/ConversationsPage.tsx`：`onManageModelTags={() => onOpenSettings("models.tags")}`

#### 3.5 Frontend Components Split & UI Polish (`frontend/src/components/settings/`)

三页内容统一包装在 `<div className="mx-auto w-full max-w-5xl space-y-5 pb-8">` 中，禁止整块表格使用会触发悬停位移的 `Panel variant="default"`：

1. **新增 `modelManagementAdapters.ts`**：
   - `resolveCatalogViews(catalog: ModelPricingCatalog | null): { rawModels: RawModelBindingEntry[]; baseModels: BaseModelEntry[] }`：优先直读 `catalog.rawModels` 与 `catalog.baseModels`；若兼容测试 fixture 仅提供旧 `catalog.localModels`，在内存中按 `matchedModelId` 派生 `rawModels`（过滤无意义占位）与去重 `baseModels`，确保向下兼容。
   - 纯函数：`getRawMatchSourceMeta(entry)`、`getBasePricingStatusMeta(base)`（返回 `label`、`tone`、`locked` 布尔标识，**零 emoji**）、`matchesRawBindingQuery(entry, query)`、`matchesBaseModelQuery(base, query, modelTags)`、`buildBaseModelPriceSavePayload(base, prices)`。
   - 共享小展示组件 `BaseModelAliasesCell`（或独立轻量文件）：0 条原始模型显示 `独立底座` 胶囊；1 条显示 `<TruncatedText>`；多条显示 `N 个原始模型` 中性胶囊 + `<Tooltip>` 列出完整原始模型列表。
2. **新增 `ModelPricingSyncCard.tsx`**：
   - 静态玻璃容器（`Panel variant="muted"` + 静态边框），渲染汇率设置与在线同步控件、任务中心阶段进度条、以及语义化的 `PanelNotice`（`status-create` / `status-update` / `status-remove`，无 emoji、无 `【】`）。
3. **新增 `ModelBindingsTable.tsx`**（页面 1：**模型匹配**，`RawModelBindingEntry`）：
   - 顶栏标题「原始模型与底座匹配」、统计胶囊（`原始模型: N 条`、若有未匹配则显示 `未匹配: K 条` 提示胶囊）。
   - 工具栏：左侧 `<PillTabs size="sm">`（`全部` / `未匹配` / `手动改绑` / `已忽略`），右侧 `<ToolbarSearch placeholder="搜索原始模型、匹配底座或厂商..." />`。
   - 5 列表格：`厂商`、`原始模型名`、`匹配底座模型`、`匹配方式`（单枚纯绑定语义 `<Badge>`：`自动匹配` / `手动改绑` / `未匹配` / `已忽略`）、`操作`（`改绑`、`恢复自动`、`忽略` [所有 `!entry.isIgnored` 行可用]、`恢复` [已忽略行可用]）。
   - 15 条/页分页（按钮使用标准 `size="icon-sm"` + `<Tooltip>`，无 `title=`）。
4. **新增 `BaseModelPricingTable.tsx`**（页面 2：**底座价格**，`BaseModelEntry`）：
   - 若 `unmatchedRawCount > 0` 且提供 `onOpenBindings`，显示静态提示条与「前往模型匹配」按钮。
   - 工具栏：左侧 `<PillTabs size="sm">`（`全部` / `未定价` / `已锁定`），右侧 `<ToolbarSearch placeholder="搜索底座模型、关联原始模型或厂商..." />`。
   - 8 列表格：`厂商`、`底座模型`、`关联原始模型`、`输入单价 (¥/1M)`、`输出单价 (¥/1M)`、`缓存读单价 (¥/1M)`、`状态`（单枚带 Lucide `<Lock />` 图标的语义 `<Badge>`：`自定义锁定` / `免费锁定` / `参考价生效` / `未定价`，彻底移除 `🔒`/`🔓` emoji）、`操作`（行内编辑、保存/取消、已锁定时显示 `<Unlock /> 解锁`）。价格数字使用 `font-mono tabular-nums`。
   - 15 条/页分页。
5. **新增 `BaseModelTagsTable.tsx`**（页面 3：**模型标签**，`BaseModelEntry`）：
   - 若 `unmatchedRawCount > 0` 且提供 `onOpenBindings`，显示静态提示条与「前往模型匹配」按钮。
   - 工具栏：左侧 `<PillTabs size="sm">`（`全部` / `已打标` / `未打标`），右侧 `<ToolbarSearch placeholder="搜索底座模型、关联原始模型、标签或厂商..." />`。
   - 4 列表格：`厂商`、`底座模型`、`关联原始模型`、`模型标签`（直接渲染 `<ModelTagCell />`）。
   - 15 条/页分页。
6. **重构 `ModelRebindPickerDialog.tsx`**：
   - Props 切换为 `{ targetEntry: RawModelBindingEntry; baseModels: BaseModelEntry[]; saving: boolean; error?: string | null; onSelect: (targetModelId: string | null) => Promise<void>; onClose: () => void }`。
   - 候选列表直接遍历 `baseModels`（移除客户端基于原始模型的去重 hack），展示厂商胶囊、`baseModelId`、关联原始模型数副行（如有）、`当前` 标记及 `<Lock />` + 价格预览（无 emoji）；保留手动输入底座 ID 绑定框与 `<DialogFrame>` 标准 `h-10` 底栏按钮；移除不再使用的旧导出函数。
7. **重构 `ModelTagCell.tsx`、`ModelTagManagerBar.tsx` 并新增双详情弹窗（`ModelTagDictionaryDialog.tsx`、`BaseModelTagsDetailDialog.tsx`）**：
   - `ModelTagCell.tsx`：Props 切换为 `{ baseModel: BaseModelEntry; modelTags: ModelTagDefinition[]; saving: boolean; onSetModelTags?: (baseModelId: string, tagIds: string[]) => Promise<void>; onOpenCreateTag?: () => void }`；直接针对 `baseModel.baseModelId` 打标，移除「需先改绑底座 / 已忽略」分支；单元格内仅展示最多 **3** 枚高优先级已绑定标签（复用 `ModelTagBadge` 样式）+ 超出 `+N` 胶囊（未打标展示 `+ 选择标签`），点击整格打开 `<BaseModelTagsDetailDialog />`；清除散落 `text-[11px]` 与原生 `title=`。
   - `BaseModelTagsDetailDialog.tsx`（新增）：基于 `<DialogFrame layer="nested">` 实现单底座多标签详情选择器，头部显示 `baseModelId`、厂商胶囊与关联原始模型摘要；上区展示「已绑定标签」（可点击 `×` 直接解绑）；下区提供 `<ToolbarSearch>` 过滤全部标签、定高可滚动勾选列表（含 `#优先级` 与 `ModelTagBadge`）、快捷 `+ 新建标签` 入口，以及底部 `清空标签` / `完成`（`h-10`）按钮。
   - `ModelTagManagerBar.tsx`：改用静态玻璃容器（无悬停上浮），顶部展示 `共 N 个` 胶囊、`管理全部 (N)…` 与 `+ 新建标签` 按钮；卡片主体仅预览前 **5** 个高优先级标签（`#1 ~ #5`）与超出时的 `+N 更多，查看全部` 触发胶囊，点击预览项或管理入口打开 `<ModelTagDictionaryDialog />`；复用 `ModelTagBadge` 展示标签，去除过重的嵌套边框。
   - `ModelTagDictionaryDialog.tsx`（新增）：基于 `<DialogFrame layer="nested">` 实现完整标签词典管理弹窗，内置 `<ToolbarSearch>` 按标签名筛选、定高可滚动有序列表（展示 `#优先级`、标签胶囊、已绑定底座计数，以及 `size="icon-sm"` + `<Tooltip>` 的上移/下移/编辑/删除按钮）与 `+ 新建标签` 按钮；同步为 `ModelTagEditorDialog.tsx` 增加可选 `layer?: DialogLayer`（默认 `"nested"`），当从词典弹窗或底座详情弹窗内新建/编辑标签、或触发删除 `ConfirmDialog` 时传入 `layer="top"`。
8. **新增 `ModelManagementSettingsPanel.tsx` 并删除旧文件**：
   - 统一封装状态加载、Task Center 价格同步订阅与轮询兜底、`taskInvalidationRegistry`、`useContext(QueryClientContext)` 失效会话缓存及全部变更动作；根据 `view`（`"bindings" | "pricing" | "tags"`）组合渲染对应页面；变更提示统一用「」替代【】，禁止任何 emoji。
   - 删除 `ConversationPricingSettingsPanel.tsx`、`ModelPricingTable.tsx`、`ConversationPricingSettingsPanel.test.tsx`，同步清理 `scripts/native-title-baseline.json`。

---

### 4. Phased Implementation Plan（按阶段严格串行执行，每阶段必过门禁）

#### Phase 1：后端双实体 DTO、视图聚合与底座直写修复（`backend/asset_core`）

1. 更新 `domain/conversations/usage.rs`（`RawModelBindingEntryDto`、`BaseModelEntryDto`、扩展 `ModelPricingCatalogDto` / `ModelPricingStatusDto`）与 `domain/conversations/local_pricing.rs`（`resolve_base_effective`），并在 `application/conversations/usage_dto.rs` 与 `mod.rs` re-export。
2. 重构 `application/conversations/conversation_pricing_view.rs` 实现 `build_pricing_catalog_views`，同时生成 `local_models`、`raw_models`（纯绑定来源 + 无孤儿底座）与 `base_models`（去重聚合 + 关联原始写法 + 孤儿底座）。
3. 更新 `application/conversations/conversation_pricing.rs`：接入 `build_pricing_catalog_views`，并修复 `normalize_lock_base_id` 与 `resolve_taggable_base_id` 对活跃改绑目标和规范底座行直写的边界。
4. 在 `application/conversations/conversation_pricing_tests.rs` 补齐双实体聚合、纯绑定 `match_source`、孤儿底座分离、底座直写价格/锁价/打标等单测。
5. **Phase 1 门禁**：
   ```bash
   set -o pipefail && export TMPDIR=/tmp && pnpm check:surface-matrix && pnpm guards:test && pnpm rust:fmt && pnpm rust:clippy && pnpm rust:test 2>&1 | cat
   ```

#### Phase 2：前端类型、Mock 服务、设置分组导航与深链路由（`frontend/src/`）

1. 更新 `frontend/src/types/usage.ts` 与 `frontend/src/services/usage.ts`（含 `usage.test.ts` 验证 `rawModels`、`baseModels` 与状态计数）。
2. 更新 `frontend/src/store/settings/settingsSchema.ts`、`frontend/src/i18n/resources/zh/settings.ts`、`frontend/src/i18n/resources/en/settings.ts`。
3. 更新 `frontend/src/components/settings/GlobalSettingsDialog.tsx`（新增 `models` 父类与 3 子页、兼容 `conversations.pricing -> models.pricing`）、`frontend/src/components/conversations/usage/UsageHeader.tsx`（直达 `models.pricing`）、`frontend/src/pages/conversations/ConversationsPage.tsx`（直达 `models.tags`）。

#### Phase 3：三页 UI 组件拆建、视觉统一、Emoji 清零与旧文件清理（`frontend/src/` & `scripts/`）

1. 新建 `modelManagementAdapters.ts`、`ModelPricingSyncCard.tsx`、`ModelBindingsTable.tsx`、`BaseModelPricingTable.tsx`、`BaseModelTagsTable.tsx`、`ModelTagDictionaryDialog.tsx`、`BaseModelTagsDetailDialog.tsx`、`ModelManagementSettingsPanel.tsx`。
2. 重构 `ModelRebindPickerDialog.tsx`、`ModelTagCell.tsx`、`ModelTagManagerBar.tsx`、`ModelTagEditorDialog.tsx`（支持可选 `layer?: DialogLayer`）。
3. 删除 `ConversationPricingSettingsPanel.tsx`、`ModelPricingTable.tsx`、`ConversationPricingSettingsPanel.test.tsx`，同步从 `scripts/native-title-baseline.json` 移除 `ModelPricingTable.tsx` 条目。

#### Phase 4：前端测试重写、全局导航测试更新与终验门禁

1. 新增 `frontend/src/components/settings/ModelManagementSettingsPanel.test.tsx`（完整覆盖 `bindings` / `pricing` / `tags` 三视图交互、筛选、分页、跨页跳转、Task Center 同步、标签词典 5 条截断 + `ModelTagDictionaryDialog`、表格 3 枚截断 + `BaseModelTagsDetailDialog` 与零 emoji 断言）。
2. 更新 `frontend/src/components/settings/ModelRebindPickerDialog.test.tsx`（适配 `BaseModelEntry[]`）与 `frontend/src/components/settings/GlobalSettingsDialog.sync.test.tsx`（验证「模型管理」父类、3 个子页、以及 `conversations.pricing` 兼容跳转）。
3. **终验全量门禁（必须全部绿灯）**：
   ```bash
   set -o pipefail && export TMPDIR=/tmp && pnpm check:surface-matrix && pnpm guards:test && pnpm rust:fmt && pnpm rust:clippy && pnpm rust:test 2>&1 | cat
   pnpm typecheck && pnpm lint && pnpm test && pnpm build && pnpm knip
   ```

---

## Testing Decisions

- **什么构成好测试**：只验证外部可观察行为、数据契约与架构边界——双实体视图在多别名/孤儿底座/已忽略模型/手动改绑边界下的数据一致性、直写底座价格/锁价/标签的持久化往返、旧字段向后兼容与禁止字段守卫、全局设置分组与兼容路由跳转、三页各自的筛选/分页/改绑/忽略/编辑/锁价/标签交互流、以及零原生 `title=`、零裸截断类、零 emoji 与无用代码门禁。
- **核心测试接缝（Testing Seams） & 先例（Prior Art）**：
  - 后端应用层：`backend/asset_core/src/application/conversations/conversation_pricing_tests.rs`
  - 前端服务层：`frontend/src/services/usage.test.ts`
  - 前端设置组件：`frontend/src/components/settings/ModelManagementSettingsPanel.test.tsx`、`ModelRebindPickerDialog.test.tsx`、`GlobalSettingsDialog.sync.test.tsx`
  - 前端架构与样式边界：`frontend/src/architectureBoundaries.test.ts`

---

## Out of Scope

- **严禁新增或修改任何 SQLite 表或数据库迁移文件**。
- **严禁新增、删除或改名 Tauri Command**（保持 `get_model_pricing_catalog` 等现有命令契约与 Surface Matrix 稳定）。
- **严禁将模型价格、绑定或标签管理暴露给 `aiwc` CLI 契约**。
- **不修改 [#302](https://github.com/util6/assetiweave/issues/302) 已合入的会话列表/详情左栏模型标签聚合算法与筛选语义**（仅将「管理模型标签…」深链从 `conversations.pricing` 更新为 `models.tags`）。
- **不引入自定义任意 Hex 调色盘**（标签色调继续严格绑定主题 `ModelTagTone` 6 种语义色）。

---

## Further Notes

- **与 [#301](https://github.com/util6/assetiweave/issues/301) / [#302](https://github.com/util6/assetiweave/issues/302) 的演进关系**：[#301](https://github.com/util6/assetiweave/issues/301) 建立了零新表模型标签存储与定价设置打标底座，[#302](https://github.com/util6/assetiweave/issues/302) 完成了会话列表与详情左栏标签消费闭环；本 Spec 03 是该系列的最终架构与体验收口，把设置页升级为独立的「模型管理」父类与「模型匹配 / 底座价格 / 模型标签」三页分离结构，并统一全页面视觉与图标规范。
- **运行 Rust 测试必须携带 `TMPDIR=/tmp` 且运行 `--workspace`**，否则默认临时目录位于 `$HOME` 下会触发路径规范化测试误报。
- **单个 Vitest 测试命令**：`npx vitest run --config frontend/vite.config.ts frontend/src/components/settings/ModelManagementSettingsPanel.test.tsx`。
