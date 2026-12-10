# 05 实施说明：对话清理 CLI 与受控级联清理

> 上游 Spec：[04-spec-conversation-hygiene-cli-and-cleanup-skill.md](04-spec-conversation-hygiene-cli-and-cleanup-skill.md)；父 issue：#286。
> 前序工单：#305（存储原语与墓碑）、#306（`data candidates`）、#307（`data cleanup`）；本文档对应 #310，只描述已落地事实。

本文不是新 Spec，而是把这次实现沉淀成可核对的事实：命令长什么样、三类候选怎么判、墓碑为什么存在、
检索索引为什么只能 bump 修订号、记忆保护为什么这么写、Spec 里哪些假设已经被现实推翻、以及哪些边界仍然敞着。
所有命令与字段都以当前代码为准，核对样本见文末「验证」。

## 1. 落地的命令形态

两个子命令都挂在既有的 `aiwc conversation data` 维护命令族下，与 `audit` / `repair` / `rollback` / `compact` 同级，
不新增 engine 契约、Tauri 命令或前端 surface（理由见 §7）。

### 1.1 `aiwc conversation data candidates`（只读）

`Usage: aiwc conversation data candidates [OPTIONS]`

| 参数 | 值域 / 默认 | 说明 |
| --- | --- | --- |
| `--format <FORMAT>` | `table`（默认）/ `json` | 全局输出格式；`json` 走标准 `{"ok":true,"data":...}` 信封 |
| `--source <SOURCE>` | 可选 | 只盘点指定对话来源 |
| `--category <CATEGORY>` | 可重复；空 = 三类全要 | 取值 `missing_migrated`、`missing_stale`、`low_value_noise`；兼容 `-` 与大小写；未知值直接校验失败 |
| `--claimed-native-id <ID>` | 可重复 | 已被 T3 线程认领的原生会话标识；**不传就永远不会判出 `missing_migrated`** |
| `--stale-grace-days <DAYS>` | 默认 `14` | `missing` 会话的保留宽限期 |
| `--low-value-max-turns <TURNS>` | 默认 `1` | 低价值判定的轮次上限（`turn_count <=` 才可能命中） |
| `--low-value-max-chars <CHARS>` | 默认 `8` | 首轮字符阈值，**严格小于**才算短（`chars().count() < 8`） |
| `--low-value-max-bytes <BYTES>` | 默认 `4096` | 估算体积护栏，**达到或超过即不判噪声**；两个子命令同名同义同默认 |
| `--low-value-keyword <KEYWORD>` | 可重复；空 = 内置词表 | 整体覆盖内置探活词表，不清空合并 |
| `--limit <LIMIT>` | 默认 `100` | 返回条数上限；应用层把 `0` 也视为「不截断」 |
| `--offset <OFFSET>` | 默认 `0` | 分页偏移 |

只读承诺（`backend/asset_core/src/application/conversations/conversation_cleanup_candidates.rs:6-17`）：
不写会话事实、不写墓碑、不 bump 检索修订号、不改写 `.state/projects/*.json` 与 `projects/*.md` 投影。
唯一例外是 CLI 引导阶段自身的 fold/converge/repair 与 `app_settings` 标记，那是全局启动语义，不属于本命令。

### 1.2 `aiwc conversation data cleanup`（默认干跑）

`Usage: aiwc conversation data cleanup [OPTIONS]`

| 参数 | 值域 / 默认 | 说明 |
| --- | --- | --- |
| `--session <ID>` | 可重复；与 `--category` 互斥 | 只接受完整 `conversation-session-<hash>` 或 8 位短 ID（**不接受 `external_id`**） |
| `--category <CATEGORY>` | 可重复；与 `--session` 互斥 | 复用 candidates 的分类判定；**不分页，命中多少删多少** |
| `--source <SOURCE>` | 可选 | 只在 `--category` 路径生效；`--session` 路径仅回显到 `requested.source_id`，不影响解析 |
| `--claimed-native-id <ID>` | 可重复 | 只在 `--category missing_migrated` 时有用 |
| `--stale-grace-days <DAYS>` | 默认 `14` | 同 candidates |
| `--low-value-max-turns <TURNS>` | 默认 `1` | 同 candidates |
| `--low-value-max-chars <CHARS>` | 默认 `8` | 同 candidates |
| `--low-value-max-bytes <BYTES>` | 默认 `4096` | 同 candidates（#307 要求参数与判定一致，不在清理路径写死） |
| `--low-value-keyword <KEYWORD>` | 可重复 | 同 candidates |
| `--dry-run` | flag | 显式干跑同义词：即使带了 `--yes` 也不写 |
| `--yes` | flag | 唯一允许写入的开关 |
| `--force-referenced` | flag | 允许删除被项目记忆锚点引用的会话（默认跳过） |

候选盘点与受控清理共用同一份噪声 / 宽限期判定参数（应用层
`ConversationNoisePolicyParams` + `#[serde(flatten)]`，CLI 侧 `ConversationNoisePolicyArgs`
+ `#[command(flatten)]`），`conversation_cleanup.rs` 直接把整块 `params.noise` 透传给候选盘点，
不再逐字段搬运，也不会把 `low_value_max_bytes` 写死为 `None`。

写入条件严格是 `confirm && !dry_run`（`conversation_cleanup.rs:160`）。其余情况一处都不落：
不删行、不写墓碑、不 bump 修订号，`deleted` 全零、`index_status` 为 `dry_run`。

目标选择的三条硬约束（都在应用层校验，CLI 只是透传）：

1. `--session` 与 `--category` 必须且只能给一个，都不给直接报错（绝不静默全选）；
2. `--category` 命中 0 条是错误，不允许「空集合成功」；
3. 短 ID 命中多条会话时报 `ambiguous` 错误并要求改传完整 ID。

### 1.3 JSON 契约

`data candidates` 的 `data`（`ConversationCleanupCandidateReport`）：

```
schema_version, tenant_id, source_id?, requested_categories[],
stale_grace_days, low_value_max_turns, low_value_max_chars, low_value_max_bytes,
limit, offset, total_count, returned_count,
summary{category_counts{missing_migrated,missing_stale,low_value_noise},
        estimated_bytes, reclaimable_bytes, protected_count},
items[]{
  category, session_id, short_id, external_id, title, source_id, adapter_id,
  first_prompt?, turn_count, estimated_bytes, missing, execution_origin,
  memory_referenced, protected
}
```

口径要点：

- `summary` 统计的是「分类筛选后、分页前」的全集；`total_count` 与 `returned_count` 分别对应分页前后；
- `estimated_bytes` 是 SQL 侧按 BLOB 长度累加 `turns.prompt/process/response` 与 `parts.content/attrs_json/translated_text`，
  不需要加载正文，因此可安全用于「可回收体积」估算；
- `reclaimable_bytes` 只累加未被保护的候选，`protected_count` 单独计数；
- `source_id`、`first_prompt` 在缺省时被 `skip_serializing_if` 省略，脚本请按可选字段处理。

`data cleanup` 的 `data`（`ConversationCleanupReport`）：

```
schema_version, dry_run, confirm,
requested{mode(sessions|categories), session_ids[], categories[], source_id?, force_referenced},
resolved_count,
deleted{sessions, subagent_sessions, turns, parts},
targets[]{session_id, short_id, external_id, source_id, category?, memory_referenced},
skipped_protected[]{session_id, short_id, external_id, category?, reason, anchor_hint},
not_found[],
tombstoned_count,
search_revision?, index_status,
post_check?{orphan_turns, orphan_parts}
```

`resolved_count` 是「保护过滤之后真正进入删除」的目标数，不等于 `requested` 里的条数；
`deleted.sessions` 包含被级联带走的子代理会话，`deleted.subagent_sessions` 是其中作为后代被带走的那部分；
`search_revision` 在干跑或索引状态表尚无行时省略；`post_check` 只在真正提交后出现。

## 2. 三类候选怎么判

判定顺序固定为 `missing_migrated` → `missing_stale` → `low_value_noise`，一条会话只归一个分类，
因此 `summary.category_counts` 可以直接相加（`conversation_cleanup_candidates.rs:19-20`）。

### 2.1 `missing_migrated`

`missing = 1` 且 `external_id` 命中调用方传入的 `claimed_native_ids`。

认领集合由外部计算后传入，AssetIWeave 不会自己去读 T3 编排库（职责分层，见 Spec 04 的 Implementation Decisions §1）。
这也意味着：**不传 `--claimed-native-id` 时该类恒为空**，这些会话会退化为「是否够 `missing_stale`」的判定。

### 2.2 `missing_stale`

`missing = 1`、未命中认领集合，且 `now - reference_time >= stale_grace_days * 86400`。

`reference_time` 取 `updated_at`（标 `missing` 时会被刷新）与 `imported_at` 中较晚且可解析的那个；
两者都不可解析时**保守地不判僵尸**。默认 14 天的取向是「宁可多留」，因为误删一条仍在被引用的历史会话
比多占几 MB 磁盘贵得多。

### 2.3 `low_value_noise`

必须同时满足：

1. 不是 `missing`（僵尸会话走前两类，不重复计入噪声）；
2. `turn_count <= low_value_max_turns`（默认 1，含空会话）；
3. 无「实质产出」——不存在 `turns.process.items` 非空、`parts.kind ∈ {tool, file_change, subagent}`，也没有派生过子代理（不存在任何会话的 `execution_purpose.parent_session_id` 指向它）；
4. `estimated_bytes < low_value_max_bytes`（默认 4096，**严格小于**）；
5. 首轮命中探活词表，或规范化后字符数 `< low_value_max_chars`（默认 8）；无首轮文本（`first_prompt = None`）时视为命中（对应空壳会话）。

### 2.4 默认值与取值理由

| 参数 | 默认 | 理由 |
| --- | --- | --- |
| `stale_grace_days` | 14 | 覆盖「出差/休假两周再回来同步」的常见间隔；`missing` 只是「本次对账没看到」，不等于源头已删 |
| `low_value_max_turns` | 1 | 只碰单轮会话；两轮以上通常已经构成「提问 + 跟进」，不属明显噪声 |
| `low_value_max_chars` | 8 | `hi` / `你好` / `ping` 这一档；`修复登录` 这类四字短指令靠词表兜不住，因此阈值不能再放大 |
| `low_value_max_bytes` | 4096 | **防「短问候 + 长产出」误伤**：一句 `hi` 也可能换来几千字的有效结论；4096 明显高于普通探活往返，只有真正没内容的往返才会低于它 |
| 词表 | `hi/hello/hey/ping//ping/pilot_ok/connection test/connectivity test/ping test/test connection/你好/在吗/测试连通/连通性测试` | 刻意排除 `test`、`ok` 这类可作正常短指令的词；需要更激进的规则时用 `--low-value-keyword` 整体覆盖 |

「实质产出」查询只对「非 missing 且轮次数已达阈值」的会话发起一次批量 SQL，不为单条会话回查
（`conversation_cleanup_candidates.rs:217-227`）。

## 3. 墓碑表

### 3.1 为什么需要

适配器是只读的：它每次都从源头重新发现会话并 upsert 回来。人工删掉一条会话后，只要源头文件还在，
下一次全量同步就会把它重新建出来——清理变成「删了又回来」。`conversation_cleanup_tombstones`
（迁移 `20261130000002_conversation_cleanup_tombstones.sql`）按「租户 + 来源 + 外部标识」记住一次人工清理，
导入路径在建会话前先查墓碑，命中则整会话跳过（`conversation_repo/import_single.rs:23-33`）。

### 3.2 结构与作用范围

- 主键 `(tenant_id, source_id, external_id)`，**刻意不加外键**：来源行可以删除/重建，但「这条外部会话被人主动遗忘过」必须独立留存；
- 会话主键 `session_id` 会随来源重建变化，因此身份绑在外部标识上，而不是内部 ID；
- `category` / `reason` 只是审计线索（清理时写 `manual conversation data cleanup` 与命中分类），不参与判定；
- 同一身份重复清理只更新分类、原因与时间（`ON CONFLICT DO UPDATE`），不会堆多行；
- 作用范围只有 AssetIWeave 自己的落库路径。**适配器仍然只读**，第三方宿主磁盘上的 `.jsonl` / SQLite 不会被本能力删改；
- 墓碑与删除在同一事务内提交，删除失败则墓碑一起回滚（`cleanup_tests.rs` 有专门的回滚用例）。

### 3.3 已知边界：只记根会话

级联删除会带走全部后代子代理会话，但墓碑**只为调用方显式点名的根会话写入**
（`delete_conversation_sessions_cascade_sqlx_tx` 里 `tombstoned` 来自 `root_rows`；测试名就叫
`cascade_delete_reports_unknown_ids_and_only_tombstones_deleted_roots`）。

后果：若某个子代理会话的 `external_id` 仍被适配器上报，它可能在下次同步时被重新导入成一条
`user_visible = 0` 的隐藏行。实际风险较低（父会话已被墓碑拦住，同步不会再产出它的子会话派生），
但这条边界是真实的：**清理不是「永久封锁一整棵子树」，只是封锁被点名的那些外部身份。**

## 4. 清理与检索索引的收敛关系

### 4.1 为什么只能 bump `source_revision` 并把 `health` 置 `stale`

删除发生在 SQLite；Tantivy 索引是派生代际目录，由后台重建任务整代物化。
现有索引收敛契约只有两个入口：确认索引可用，或调度一次整代重建
（`ensure_conversation_search_index_current`）。它没有「按已删除会话 id 从活跃索引里抹掉文档」的公共通道：

- 底层 `apply_session_documents` 确实用 `delete_term(session_id)` 做「同会话替换」，
  但那条路径的前提是**能从 SQLite 重算出该会话的新文档**；会话已被删除时没有文档可重算；
- 活跃代以只读 mmap 服务搜索，写入需要 writer lease + 新代际，不适合在清理事务里顺手改。

因此级联删除在同一事务内只做两件事：`source_revision + 1`，并在 `health = 'ready'` 时置为 `'stale'`
（`search_index_repo.rs:150-164`）。提交后再调用既有收敛入口，由后台重建从 SQLite 重新物化，
被删会话自然不再出现在索引里。

代价与取舍：索引会在一段时间内停留在 `stale`，直到整代重建完成。这比在一个删除事务里自造索引写入逻辑安全得多，
也避免了两套索引一致性口径。

**收敛时机要说清楚**：重建是 `Managed` 异步任务，`data cleanup` 只负责调度、不等待完成；
CLI 是 In-Process CLI 运行时，进程退出后刚调度的任务可能随运行时一起结束，索引就保持 `stale`。
真正可靠的收敛点是下次桌面端启动（`desktop/src/lib.rs` 的启动钩子调用同一个 `ensure_conversation_search_index_current`），
或再次执行清理时新调度的任务跑完。`data repair` 同样只 bump 修订号、不等待重建。
`index_status = stale_scheduled` 的准确含义是「已尝试调度」，不是「已经重建完成」。

### 4.2 `index_status` 的取值

`ConversationCleanupReport.index_status` 是「删除提交后我观察到的索引状态」，取值：

| 值 | 含义 |
| --- | --- |
| `dry_run` | 干跑/零写入；索引没有被触碰 |
| `noop` | 确认执行但没有可删目标（全部 not_found 或全部被保护）；无需收敛 |
| `ready` | 索引健康且 `indexed_revision == source_revision`（重建已完成或本就同步） |
| `stale_scheduled` | 已向后台流水线提交重建任务（**不代表已完成**）；CLI 退出可能让该任务随运行时结束 |
| `missing` / `stale` / `failed` / `disabled` | 原样透出 `conversation_search_index_state.health`（重建调度失败或索引处于不可用态） |

`post_check.orphan_turns` / `orphan_parts` 复用 `data audit` 的孤儿口径，只统计不落审计账本。

## 5. 记忆保护

- **引用来源**：只认项目记忆主题树节点上的 `source_session_id`（`MemoryTreeNode.source_session_id`）。
  一次装载全部项目状态，得到 `HashSet`，业务层不再逐条回查（`memory_session_reference_index`）。
- **为什么纯读装载**：候选盘点与清理都是「看」和「删会话」的动作，没有理由顺手改写记忆。
  `load_all_project_states_readonly` 走 `read_project_state_merged_readonly`，在内存里合并历史 slug，
  不写 `.state/projects/*.json`、不删除历史 slug 文件、不刷新 `projects/*.md` 投影。
  这保证「查一次清理候选」不会把用户的记忆目录搅动一遍。
- **短 ID 兜底的方向性取舍**：匹配时同时看完整 `session_id` 与 8 位短 ID。
  短 ID 理论上可能碰撞，但碰撞只会让一条**没有被引用**的会话被误标为 `PROTECTED` 而跳过删除；
  不会反向把被引用的会话当成未引用而删掉。**误保护可以重跑，误删无法回退**，方向必须朝保守一侧。
- 默认跳过，只有 `--force-referenced` 才放行；跳过的候选会带 `reason` 与 `anchor_hint`
  （提示用 `aiwc memory project state` 查 `source_session_id`）。

## 6. Spec 里有、当前 schema 里没有的项

Spec 04 在清理契约里写了「同步失败记录」与「记忆处理水位」随会话一并清理。实现时核对 schema，这两张表都已不存在：

| Spec 假设 | 现实 | 本实现怎么处理 |
| --- | --- | --- |
| 删除会话时清理「同步失败记录」 | 曾经承载失败细节的 `conversation_session_observations`（`error_code` / `retryable` / `last_failure_at` 等）已在 `20261110000001_drop_conversation_session_observations.sql` 整体 DROP，失败改由 sync 结果与任务错误上报；`conversation_sync_deltas` 也已在 `20261028000001_converge_watermarks_and_drop_deprecated_tables.sql` 中 `DROP TABLE IF EXISTS`，`store::database_tests::acceptance_spec_104_conversation_domain_table_inventory` 断言该表零残留，代码中无读写契约 | 不做。级联只覆盖事实表与检索修订号，没有遗留账本行可清理 |
| 删除会话时清理 `memory_session_watermarks` | 该表已在 `20261124000002_drop_memory_session_watermarks.sql` 删除，水位收敛到单文件 `.state/watermarks.json`（`memory_session_watermark_index`） | 不做，也不在清理路径碰该文件。文件里可能残留指向已删会话的僵尸条目，属无害冗余（列表按现存会话查水位），不做主动回收 |
| 「自动检测被记忆锚点引用并清理水位」 | 引用检查已落地；水位无 DB 行可删 | 只做引用检查与 `PROTECTED` 跳过 |

另一处被现实调整的假设：Spec 希望后端「自动识别迁移残留」，实现改为**只提供 `--claimed-native-id` 入参**，
由调用方（CLI 脚本 / 清理 Skill）从 T3 编排库算出认领集合再传入。这保持了「AssetIWeave 不读第三方编排库」的边界。

## 7. 决策记录

### 7.1 为什么选 Rust CLI 原生能力，而不是注册 engine 契约

参照对象是 `aiwc conversation data compact`：一个低频、高危、纯本地维护动作，直接在 Rust CLI 经 `AppService`
in-process 执行，不进入 engine 方法表。

理由：

1. **复用面最大、改动面最小**：`AppService` 已是唯一业务编排边界，CLI 直接调用即可，无需为两个方法新增
   engine method、DTO schema 导出、Tauri 命令、surface matrix 与前端 service，一次改动落在三处代码而不是七处；
2. **清理是人工、低频、带确认的维护动作**，没有桌面 UI 的即时交互诉求；先落地 CLI 契约能让清理 Skill 立即可用；
3. **契约冻结成本**：engine contract 与 `cli/internal/schema/contract.json` 是生成物，一旦加入就要长期维护
   schema 兼容与 surface matrix 覆盖；在需求形态尚未稳定（尤其是「认领集合由外部传入」这一点）时不宜冻结；
4. **与既有先例同构**：`compact` 同样没有 engine/Tauri 入口，运维手册也是直接写 CLI 命令，清理沿用它最不容易出现两套语义。

明确没做的事（与 Spec 04 的 Out of Scope 一致）：不改 engine 契约、不碰第三方宿主 SQLite、不做后台自动清理。

### 7.2 未来接桌面 UI 需要补的注册点

按依赖顺序：

1. **engine 命令注册**：`desktop/src/adapters/engine/registry/conversations/sessions.rs`
   增加 `command!("list_conversation_cleanup_candidates", "conversation.data.candidates", ..., Read, App, false, ConversationCleanupCandidateParams, ServiceAsync => |service, params| service.list_conversation_cleanup_candidates(params).await, ...)`
   与 `command!("cleanup_conversations", "conversation.data.cleanup", ..., HighRiskWrite, App, false, ConversationCleanupParams, ServiceAsync => |service, params| service.cleanup_conversations(params).await, ...)`；
   若拆新文件，记得在 `desktop/src/adapters/engine/registry/conversations/mod.rs` 的 `COMMANDS` 里 extend。
2. **重新生成 CLI 契约**：`pnpm cli:contract`（依赖先 `pnpm engine:build`），刷新 `cli/internal/schema/contract.json`，
   Go CLI 侧由 contract 驱动，不需要手改。
3. **Tauri 命令**：`desktop/src/adapters/tauri/commands/conversations/maintenance.rs` 增加
   `#[tauri::command] fn list_conversation_cleanup_candidates` / `cleanup_conversations`，
   并在 `desktop/src/adapters/tauri/commands/mod.rs` 的 invoke handler 列表注册。
4. **surface 映射**：`desktop/src/adapters/engine/surface_mapping.rs` 增加 canonical method ↔ Tauri 命令条目，
   然后跑 `pnpm gen:surface-matrix` 刷新 `agent-docs/generated/surface-matrix.md`（生成物，禁止手改）。
5. **前端服务层**：在 `frontend/src/services/` 对应 conversation service 增加两个方法，按 `HighRiskWrite` 走二次确认。
6. **风险等级**：`cleanup` 必须标 `HighRiskWrite`，`candidates` 标 `Read`；两者的确认语义要与 CLI 的
   「默认干跑 + `--yes`」保持一致，避免 UI 上出现「点一下就删」。

## 8. 已知限制

1. **子代理会话没有墓碑**（§3.3）：父会话被封锁，子会话若仍被上报可能以隐藏行重新落库。
2. **`--session` 不接受 `external_id`**：只认完整 `conversation-session-<hash>` 或 8 位短 ID。
   想按外部标识清理，只能走 `--category` + 认领集合，或先从 `data candidates --format json` 里取 `session_id`。
3. **WAL 与未 checkpoint 的漏判风险**：墓碑与删除写入 `app.db-wal`，清理不主动 checkpoint。
   若另一个常驻进程（桌面端/同步任务）持着清理前的读快照继续工作，它看不到墓碑，仍可能把会话重新导入；
   只拷贝 `app.db` 而漏掉 `-wal` 的备份也会看起来「墓碑丢了」。清理前建议先停掉同步，清理后再打开桌面端。
   物理空间同理：删除只释放逻辑页，文件不缩小，需要 checkpoint 或 `aiwc conversation data compact --yes` 才真正回收磁盘。
4. **干跑与实际执行之间有窗口**：candidates 基于一次读快照，执行 `--yes` 时会重新解析目标；
   但两次之间若发生同步，分类结果可能变化。高危场景先预览、再确认，必要时紧接着重跑一次 candidates 复核。
5. **`--source` 只在 category 路径生效**（§1.2）；`--session` 时它只是回显。
6. **`cleanup --category` 与 `candidates` 共用分类阈值**：两个子命令的噪声 / 宽限期参数同名同义同默认（含 `--low-value-max-bytes`），调用方预览时用什么阈值，执行时就用什么阈值；放宽判定后直接删的风险由「默认干跑 + 先预览」控制，而不是靠写死阈值。
7. **`--session` 解析是 O(全表)**：为了支持短 ID，会一次性取出该租户全部会话 id 建索引；十万级会话下仍是可接受的一次性开销，但不宜在循环里反复调用。
8. **并行跑测试时既有墙钟基准偶发红（#311）**：`acceptance_spec_104_sync_and_detail_latency_benchmark`
   在并行负载下会抖过 10ms 阈值，单跑必过。与清理能力无关，但会让 `cargo nextest` 的「全绿」信号不稳；
   排查清理回归时请单跑或用 `--test-threads` 隔离。
9. **索引收敛不在 CLI 内完成**：`data cleanup --yes` 结束时索引通常仍是 `stale`（`stale_scheduled` 只是「已调度」）。
   已删文档可能残留在活跃索引代里，直到下次桌面端启动或下一次重建任务跑完。若在意搜索立刻干净，
   清理后重新启动一次桌面端，或接受「索引暂时落后」这一事实。

## 9. 验证

- 命令与字段核对：用本 worktree 构建的 `./target/debug/aiwc conversation data candidates --help`、
  `... cleanup --help` 与 `--format json` 实际输出逐项比对本文档；`data --help` 的 Commands 列表已含 `candidates` 与 `cleanup`。
- 行为契约测试：`backend/cli/tests/conversation_cleanup_cli_tests.rs`
  （JSON 契约、分类准确性、参数校验、干跑零写入、`--yes` 级联、记忆保护与 `--force-referenced`、help 中的 `Read-only`/`Destructive.` 断言）。
- 存储层测试：`backend/asset_core/src/store/conversations/conversation_repo/cleanup_tests.rs`
  （墓碑幂等与租户/来源隔离、全量同步不复活、级联计数、只有根会话写墓碑、事务回滚）。
- 应用层测试：`backend/asset_core/src/application/conversations/conversation_cleanup_tests.rs` 与
  `conversation_cleanup_candidates_tests.rs`（干跑零写入、分类复用、短 ID 解析与歧义、空/冲突选择拒绝）。
- 文档守卫：仓库的 `pnpm guards:test` 只覆盖图标与 agent catalog 发布校验，不检查 Markdown 内容；
  本工单另以「按 `--help` 实测逐条比对」代替文档守卫（见提交说明）。
