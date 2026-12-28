# ADR-0025: 声明式插件开关真相源与零膨胀跨进程状态同步

- **状态**: Accepted (Spec 02 / #331；2026-12-05 修订：收口至 SQLite `plugin_enablements` 单表)
- **日期**: 2026-12-04（修订：2026-12-05）
- **关联 Issue**: [#331](https://github.com/util6/assetiweave/issues/331)
- **关联 Spec**: [Spec 01 #330](https://github.com/util6/assetiweave/issues/330)（`plugin_manager` 底座与 `com.assetiweave.*` 品牌 ID）为本决策的前置依赖
- **关系说明**:
  - 补充 [ADR-0017](./0017-unified-background-task-pipeline-and-dual-track-elimination.md)：`state-invalidated` 与 `task-updated` 是两条互不混用的广播轨道，本 ADR 只定义前者。
  - 替代「插件启停写在 SQLite `enabled` 列」的历史实现（含 `conversation_sources.enabled` 与适配器表 `enabled` 的业务判定语义）。

---

## 1. 背景与问题 (Context)

常驻桌面端与短命 `aiwc` 进程协同工作时，出现四类状态割裂：

1. **开关真相源分裂**：对话解析器启用态分散在多张表与桌面端内存快照中，对账或包异常还会单向把底层标志置 0 且永不还原，表现为「设置页显示已启用、同步却 4ms 空跑」。
2. **概念过度暴露**：`conversation_sources` 只是内部同步水位表，却被暴露成用户概念、前端接口与 `aiwc conversation source` 命令，出现「插件开着、内部源关着」的精分状态。
3. **跨进程无同步**：`aiwc` 改库后，常驻桌面端受内存快照与前端缓存限制，必须手动刷新或重启。
4. **空跑静默成功**：0 启用插件时毫秒级返回成功，误导用户以为已同步。

若把 UI 刷新信号写入持久化领域事件表（`domain_event_outbox`），事件日志会随日常高频操作无界膨胀；若继续在库内维护插件开关，则会再次形成双写脑裂。

---

## 2. 决策 1：SQLite `plugin_enablements` 表是插件启停的唯一声明式真相源

> **2026-12-05 演进修订**：初版方案曾以 `$ASSETIWEAVE_HOME/plugins.json` 承载声明列表并辅以桌面端文件监听；实际运行中手工编辑 JSON 尾逗号易触发静默回落全禁用，且文件与 SQLite `state_revisions` 跨进程事务割裂，增加双源脑裂面。现已全面收口到独立的 SQLite 声明表 `plugin_enablements`，并退役运行时 `plugins.json` 读写与桌面端 `PluginsFileChannel` 文件监听器。

- 表结构：独立表 `plugin_enablements (plugin_id TEXT NOT NULL PRIMARY KEY, enabled INTEGER NOT NULL CHECK (enabled IN (0, 1)), updated_at TEXT NOT NULL)`，专门记录用户声明，**绝不复用** `conversation_adapters.enabled`、`app_extensions.runtime_status` 或 `conversation_sync_cursors`。
- 作用域：**本机全局**（主键为规范化后的品牌包 ID `com.assetiweave.*`，经 `plugin_manager::normalize_plugin_id` 统一规范，且在同一事务内清理旧别名行），不按租户拆分。
- 判定：同步管线、插件市场目录与适配器列表、`set_conversation_adapter_enabled`、`aiwc conversation adapter enable/disable` 一律直接查询 `plugin_enablements`，**不得**在常驻进程中缓存启用集合作为第二真相源。
- 初始化与一次性旧文件导入：由 `app_settings` 中一次性标记 `conversation.plugin_enablements_initialized_v1` 守卫。升级首次启动若存在且合法的遗留 `$ASSETIWEAVE_HOME/plugins.json`，**仅只读导入一次**（保留用户显式清空的 `[]` 意图）；文件缺失或损坏时才按当前已安装且有效的适配器播种一次，此后永不覆盖或反写。
- 对账边界：启动对账（含 `#338` 旧品牌 manifest 兼容自愈）、包异常检测**严禁**反向篡改 `plugin_enablements`；磁盘上缺失/损坏的已启用插件在同步时按请求过滤范围记为「不可用跳过」原因，修复后自动恢复，历史已同步会话永不隐藏；且插件市场列表对所有 `installed = true` 条目恒常渲染启停 `Switch`（不再受缺失的 `installed_adapter` 投影门控）。
- 网页账号边界：网页同步执行条件为「所属网页插件在 `plugin_enablements` 中启用」**且** `accounts.status == Active`；账号级启停仍由 SQLite `accounts.status` 管理。

**为什么收口到独立 SQLite 表**：将用户声明与 `bump_state_revision_all_tenants_sqlx(..., StateDomain::Adapters)` 纳入**同一个 `BEGIN IMMEDIATE` SQLite 事务**，彻底消除文件写与 DB 版本推进之间的时序窗口；消除 JSON 语法误伤和额外 OS 文件监听器（`notify` / `PluginsFileChannel`），让桌面端、脚本市场、同步引擎与 `aiwc` 共享 100% 一致的事务级真相与 `PRAGMA data_version` 推送通路。

---

## 3. 决策 2：SQLite 只承载业务记录、账号资产、同步游标与内部数据流

- 历史大表（`conversation_sessions`、`web_record_sessions`、`conversation_session_observations`、`conversation_cleanup_tombstones`、`conversation_usage_daily`）的 `source_id` 列**保留为内部流分区键**，兼容存量数据与唯一约束；本地适配器延续 `<adapter_id>-live`，网页账号延续账号绑定分区键。
- 原 `conversation_sources` 的六个纯内部游标字段（`last_synced_at`、`last_sync_status`、`synced_adapter_hash`、`synced_card_contract_version`、`synced_payload_policy_version`、`synced_projection_version`）下沉至 `conversation_sync_cursors(tenant_id, stream_key, adapter_id, ...)`，**无 `enabled` 列**。
- 迁移完成后 `DROP TABLE conversation_sources`；`aiwc conversation source` 子树、Tauri 命令、Engine 注册项与前端源 UI 一并退场，业务代码由 `scripts/check-no-conversation-sources.mjs` 守卫零残留。
- 仍需持久化的只有「数据流身份」（`id` / `adapter_id` / `name` / `kind` / `location` / `config_json`），落在内部表 `conversation_streams`：它是执行器输入，不是用户概念，没有 `enabled` 列，也没有任何 CLI/API/UI 暴露面。
- 参与同步与否由 `plugin_enablements` 声明决定；`conversation_streams` 仅回答「从哪儿读」，不回答「要不要读」。

---

## 4. 决策 3：固定行数 `state_revisions` 与只读门铃，而非事件日志

- 表结构（每个租户每个域一行，长期个位数行、数百字节）：

  ```sql
  CREATE TABLE state_revisions (
    tenant_id TEXT NOT NULL,
    domain TEXT NOT NULL,
    revision INTEGER NOT NULL DEFAULT 0,
    updated_at TEXT NOT NULL,
    PRIMARY KEY (tenant_id, domain)
  );
  ```

- 六个域为存储层标识，禁止与前端 UI 域混用：`conversations`、`adapters`、`accounts`、`asset_sources`、`settings`、`tenants`。
- 所有经 `AppService` 提交的对应域写事务，**必须在同一事务内**执行 `revision = revision + 1`；`tasks`、`domain_event_outbox`、`domain_event_consumer_offsets` 等内部表写入永不递增。
- 桌面宿主持有**唯一一条独立只读连接**（`SQLITE_OPEN_READ_ONLY`，绝不从共享读写池借用，避免池内多连接 `PRAGMA data_version` 漂移）：
  - 窗口获焦：立即读取活跃租户的六行版本并与内存基线逐域比对；
  - 窗口可见：每 2 秒读取一次 `PRAGMA data_version`，未变则零开销返回，变化后再比对六行；
  - 仅当版本真正递增时更新基线并发射一条聚合事件。

**为什么不是事件日志**：`domain_event_outbox` 是领域事件的持久化真相，不是 UI 刷新信号通道。把每次写操作追加进去会让日志表随日常操作无界膨胀；固定行数版本表把「是否变化」压缩成一次主键读，天然免疫内部表写入造成的假刷新。

---

## 5. 决策 4：`state-invalidated` 是独立广播轨道，前端单一映射

- 事件契约：`state-invalidated`，载荷 `{ tenantId: string, domains: string[] }`，单次聚合、域顺序稳定、同一版本只发一次。
- 插件启停与包变更（包括包目录注册/激活/卸载与 `plugin_enablements` 切换）均通过 `bump_state_revision_all_tenants_sqlx(..., StateDomain::Adapters)` 推进全部租户的 `adapters` 版本；原 `plugins.json` 文件监听通道（`PluginsFileChannel`）及 `"plugins"` 载荷扩展已退役。
- 前端 `StateInvalidationBridge` 全局只挂一次：事件 `tenantId` 与当前活跃租户不一致则整条丢弃；域 → QueryKey 前缀映射收敛在 `frontend/src/app/query/stateDomains.ts` 单一事实源（`conversations` 同时覆盖会话查询与 `usageKeys.root`，`adapters` 覆盖适配器列表与脚本市场目录 `adapterPackages`），任务失效与事件失效共用一份映射。
- 只失效事件列出的域，**禁止**无参 `invalidateQueries()` 全量刷新。
- 严守 ADR-0017：不新增任何 `*-task-updated` 私有任务进度轨道，`state-invalidated` 专职跨域失效。

---

## 6. 后果与约束 (Consequences)

**收益**

- 开关声明与状态版本号同一事务提交，桌面端、脚本市场、同步引擎与 `aiwc` 看到的结果 100% 一致，零脑裂窗口。
- 跨进程变更通过唯一的 `PRAGMA data_version` 门铃在 ~2 秒内（获焦即时）自动呈现，无需独立 OS 文件监听器，也不受外部文件格式误改影响。
- 数据库体积不随日常高频操作膨胀：版本表固定六行，事件日志保持领域语义。

**代价与红线**

- 任何「把开关写回 `conversation_adapters.enabled` / `conversation_streams`」、「恢复运行时 `plugins.json` 双写」或「在常驻进程缓存启用集合」的实现都视为架构回退，必须在评审中拒绝。
- 任何把 UI 刷新信号写入 `domain_event_outbox` 的实现视为违规。
- `state_revisions` 的递增必须与业务写入同事务；跨事务的「先写业务、后补版本」会产生漏报窗口。
- 全局资源操作（如 `tenants`、`app_extensions` 与 `plugin_enablements`）必须通过 `bump_state_revision_all_tenants_sqlx` 推进全部租户修订，确保任何活跃租户窗口都能及时失效刷新；`settings` 表仍按当前或全局机制遵循同事务递增约定。

---

## 7. 演进附注（2026-12-28 · ADR-0031 Wave 3 / #559）

随统一内部 AI 过程编排底座（ADR-0031）落盘主库 5 张编排账本表（`capability_runs`、`capability_run_tasks`、`capability_run_attempts`、`capability_run_gates`、`capability_automations`），在单机无租户 `state_revisions` 表中新增第 6 个存储域 **`orchestration`**（`StateDomain::Orchestration`，`StateDomain::ALL` 长度扩展为 6）。所有 `ai_orchestration::runs` 业务写事务须在 `BEGIN IMMEDIATE` 同事务内推进 `StateDomain::Orchestration`；裸 `*_tx` 原语禁止内置推进。前端在 `frontend/src/app/query/stateDomains.ts` 中将 `"orchestration"` 精确映射至 `orchestrationKeys.root()`（`["orchestration"]`），绝不使用无参全量刷新。
