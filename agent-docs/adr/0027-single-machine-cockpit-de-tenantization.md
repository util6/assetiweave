# ADR-0027: 单机本地 Cockpit 架构与彻底去租户化

- **状态**: Accepted
- **日期**: 2026-12-14
- **关联议题**: [#433](https://github.com/util6/assetiweave/issues/433)（子任务 #434 – #439）
- **修订关系**: 修订 [ADR-0025](./0025-declarative-plugin-enablement-and-cross-process-state-sync.md) 中的 `state_revisions` 域与多租户写事务规则

## 背景与动机

AssetIWeave 是本地优先（Local-first）的个人 AI 资产与会话工作台，运行在用户本机的单机桌面与 CLI 环境中。早期演进中引入的多租户基础设施（`tenants`、`tenant_memberships`、`tenant_state`、`principals` 表，全部 44 张存量业务与状态表的 `tenant_id` 列/复合主键，前端 `TenantSwitcher` / `QueryScopeProvider`，以及 `aiwc tenant` 命令树）在实际产品形态中始终只有一个 `"default"` 租户：

1. **所有跨层边界被迫透传无意义的 `tenant_id`**：Tauri 命令、Engine 路由、Frontend Query Keys、Task Center、Background Tasks 与 Store Repo 均需维护 `tenant_id` 与切换协调逻辑。
2. **多表外键与复合主键阻碍演进**：大量 SQLite 表以 `(tenant_id, ...)` 作为主键或唯一键，不仅增加迁移与查询复杂度，还引入了额外的 `state_revisions` 跨租户广播复杂度。
3. **双轨状态与启停协调冗余**：`tenants` 域失效、运行时工作空间热切换（`TenantActivation` / `RequestContextSnapshot`）与本地路径隔离使系统出现不必要的复杂状态机。

因此，自 #433 起，AssetIWeave 明确收敛为**单机本地 Cockpit 架构**：全链路彻底移除多租户模型与交互面。

## 决策内容

### 1. 存储层完全扁平化（SQLite Schema Convergence）
- 历史迁移（`20261214000001` – `20261214000004`）分四阶段将 Conversation、Memory 及全部业务表中的 `tenant_id` 列与外键依赖移除，恢复自然主键与单机唯一索引。
- 删除 `tenants`、`tenant_memberships`、`tenant_state`、`principals` 四张多租户元数据表。
- `state_revisions` 收敛为以 `domain TEXT NOT NULL PRIMARY KEY` 为主键的单机修订表，仅保留五个核心业务域：
  `conversations`、`adapters`、`accounts`、`asset_sources`、`settings`（移除 `tenants` 域）。
- 写事务通过 `bump_state_revision_sqlx(tx, domain)` 在同一 SQLite 事务内推进对应域修订号（不再存在按租户分桶或全租户广播）。

### 2. 桌面与引擎通信收敛（Desktop & Engine Surface）
- 删除 Tauri 租户命令：`list_tenants`、`get_active_tenant`、`create_tenant`、`switch_tenant`，并从 Engine 命令注册表与 `baseline_commands.txt` 永久移除。
- `desktop/src/state_invalidation` 门铃不再解析当前激活租户或追踪租户切换（`Observation::TenantChanged` 已移除），统一发射 `state-invalidated { domains }`。
- `AppRuntime` 移除工作空间热切换与 `RequestContextSnapshot` 租户映射，直接以 `ArcSwap<Arc<dyn AgentExecutionPort>>` 持有本地执行端口。

### 3. CLI 与前端单机化（CLI & Frontend Surface）
- 删除 `aiwc tenant` 整条子命令树及参数解析。
- 前端移除 `TenantSwitcher`、`QueryScopeProvider`、`useQueryScope` 及 `useAppUiStore` 中的 `activeTenantId` / `tenants`。
- TanStack Query Keys 与 `TaskCenter` 不再以租户维度隔离缓存；`StateInvalidationBridge` 仅消费事件中的 `domains` 列表驱动精准失效。
- 本地 Skill 库路径统一收口为单机路径，不再按租户分片目录。

### 4. 防回流护栏（Zero-Tenant Guard）
- 仓库新增静态守卫 `scripts/check-no-tenants.mjs` 并接入 `pnpm guards:test`：
  - 全局禁止重新引入 `QueryScope`、`useQueryScope`、`TenantSwitcher`、`create_tenant`、`switch_tenant`、`list_tenants`、`get_active_tenant`、`aiwc tenant`、`tenant_state`、`tenant_memberships`。
  - 前端（`frontend/src`）与 CLI（`backend/cli/src`）交互面严格禁止新增 `tenant_id` / `tenantId`（仅保留极少数过渡期反序列化可选字段白名单）。

## 影响与约束

- **不可逆单机假设**：后续新功能默认单机单用户数据模型，严禁在 SQLite 业务表、Tauri 命令、Engine 路由、CLI 参数或前端 Query Key 中再次引入 `tenant_id`。
- **顶层路径注入边界（未来演进约束）**：`AppService`、记忆存储与对话搜索索引严格保持由顶层构造注入数据库路径与数据根目录（不在业务深处硬编码全局主目录）。未来如需物理强隔离，直接采用「一空间一目录 / 一 SQLite 文件」（Vault 模式）；如需跨机迁移与多机数据溯源，仅在根表引入轻量来源标识（如 `origin_id`），永不复辟全表多租户。
- **历史迁移只读**：`20261214000001` 之前的历史迁移文件保持不可变；需要验证历史 schema 迁移回放的单元测试（如 `database_tests.rs`）显式列入守卫白名单，严禁扩散至生产代码。
