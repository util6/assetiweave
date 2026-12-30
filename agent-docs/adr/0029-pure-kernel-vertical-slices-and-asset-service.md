# ADR-0029: 纯横切内核 asset_core、纵切业务切片 crate 与 asset_service 组合根

- **状态**: Accepted
- **日期**: 2026-12-22
- **关联议题**: [#496](https://github.com/util6/assetiweave/issues/496)（子任务 #497–#510）
- **修订关系**:
  - **2026-12-24 终态修订（Spec #511 / #512–#523）**：切片内部四层横切改为能力纵切并禁重建四层目录；抽离独立 `conversation_search` crate 独占 `tantivy`/`tantivy-jieba`；根 `Cargo.toml` 统一 `[workspace.dependencies]`；`AppService` 收敛为强类型领域访问器并移除纯透传 delegates。详见文末「修订记录」。
  - 取代 [ADR-0016](./0016-domain-oriented-backend-module-boundaries.md) 中的单 crate 四层横切决策（`application`/`domain`/`store`/`infrastructure`）；保留其单向分层与禁止反向依赖的精神，并升级为物理 crate 边界
  - 延续 [ADR-0004](./0004-engine-stdio-protocol-and-appservice-authority.md)（`AppService` 唯一业务编排边界）、[ADR-0017](./0017-background-pipeline-task-framework.md)（后台流水线）、[ADR-0025](./0025-declarative-plugin-enablement-and-cross-process-state-sync.md)（`plugin_enablements` 与单事务 `state_revisions`）、[ADR-0026](./0026-browser-companion-local-web-bridge.md)（本地网页桥接）、[ADR-0027](./0027-single-machine-cockpit-de-tenantization.md)（单机本地 Cockpit 无租户）、[ADR-0028](./0028-skill-domain-schema-git-portability-and-mount-drivers.md)（Skill 域收敛）

## 背景与动机

`backend/asset_core` 自 ADR-0016 起采用单 crate 四层横切架构（`application` / `domain` / `store` / `infrastructure`）。经过 444+ 次迭代演进，虽然纵向四层依赖仍被部分守卫，但水平业务域隔离已经严重退化：

1. **业务域形成不可约强连通分量（SCC）**：8 个业务切片通过跨域调用互相缠绕，任何单一业务域都无法独立编译、测试或演进。
2. **`AppService` 在 76 个文件中分散出 78 个 `impl AppService` 块**：业务编排入口退化为全局共享命名空间，无法通过编译器阻断跨切片隐式调用。
3. **`AppRuntime`（18 个字段）与数据库迁移混入具体业务类型**：所谓“运行时/基础设施”实际持有 Skill、Conversation、Memory、Web Bridge 等业务状态，内核边界名存实亡。
4. **旧词法守卫脆弱且存在静默死路径**：28 条规则中有 16 个死路径，漏检分组导入 `Store -> Infrastructure`（`usage_query.rs:9-12`）与通过 `crate::` / `super::` 的绕过。

因此，本 ADR 将后端收敛为**纯横切内核 `asset_core` + 纵切业务切片 crate + 顶层进程内组合根 `asset_service`**，并以物理 crate DAG 与结构化门禁替代脆弱的目录约定：`asset_core` 只保留零业务的横切内核能力，业务切片按领域独立成 crate 且只能单向依赖内核，`asset_service` 独占 `AppService` 与跨切片事务编排，外围宿主只经 `asset_service` 消费能力。

## 决策内容

### 1. 目标 Crate 拓扑与单向 DAG 依赖矩阵

| 层级 | Crate | 允许的工作区直接依赖 | 独占/收口重依赖 | 导出约束 |
| --- | --- | --- | --- | --- |
| 底座 | `agent_contracts` | `workspace-hack` | 无（吸收 `AgentSessionRef`、`AgentInfoView`、`AgentSessionContextView`、`AgentSessionTerminalView`） | 公开轻契约 |
| 底座 | `plugin_manager` | `workspace-hack` | `tar`、`flate2`（`cli` 自更新亦使用） | 既有契约 |
| 底座 | `asset_core`（纯内核） | `agent_contracts`、`workspace-hack` | 无（零业务切片、`agent_engine`、`plugin_manager`、`tantivy`、`axum`、`quick-xml`、`zstd`、`globset`、`regex`、`base64`、`futures`） | 8 个内核目录：`contracts/`、`db/`、`runtime/`、`tasks/`、`events/`、`extensions/`、`host/`、`maintenance/` |
| 切片 | `brand_icons` | `asset_core`、`workspace-hack` | `quick-xml`（`plist` 为 Tauri 传递依赖） | 默认私有 + 精选 `pub use` |
| 切片 | `skills` | `asset_core`、`workspace-hack` | `globset` | 默认私有 + 精选 `pub use` |
| 切片 | `accounts` | `asset_core`、`workspace-hack` | 无（零 `conversations` / `agent_engine` 依赖；通过端口 trait 与 `*_tx(&mut SqliteConnection)` 原语支持组合根原子编排） | 默认私有 + 精选 `pub use` |
| 切片 | `conversations` | `asset_core`、`agent_contracts`、`plugin_manager`、`workspace-hack` | `zstd`（独占）、`rquickjs`（独占），`futures`（与 `agent_engine` 共用）/ `sqlx` / `rusqlite` / `reqwest`（`zip` 仅 dev-dep） | 默认私有 + 精选 `pub use` |
| 切片 | `conversation_search` | `asset_core`、`conversations`、`workspace-hack` | `tantivy`、`tantivy-jieba`（零直接 SQL DML，经 `conversations` 精选仓储原语与 `asset_core::contracts::ConversationSearchPort` 协作） | 默认私有 + 精选 `pub use` |
| 切片 | `memory` | `asset_core`、`agent_contracts`、`conversations`、`workspace-hack` | `regex`（与 `agent_engine` 共用；通过 `SourceRootLookupPort` + `GenerationSkillLibraryPort` 零 `skills` 写耦合） | 默认私有 + 精选 `pub use` |
| 切片 | `web_bridge` | `asset_core`、`accounts`、`conversations`、`workspace-hack` | `axum`（独占），`base64`（与 `agent_providers` 共用） | 默认私有 + 精选 `pub use` |
| 切片 | `agent_engine` | `agent_contracts`、`workspace-hack` | 无状态协议驱动 + ACP/Sandbox 引擎（零旧四层与运行时会话流） | 默认私有 + 精选 `pub use`（`acp/`、`drivers/`、`primitives/`、`process_exec.rs`、`sandbox/`） |
| 切片 | `agent_providers` | `agent_contracts`、`plugin_manager`、`workspace-hack`（`agent_engine` 仅 dev-dep） | `aes-gcm`、`base64`（与 `web_bridge` 共用） | 默认私有 + 精选 `pub use` |
| 组合根 | `asset_service` | `asset_core` + 8 个业务切片 + `agent_contracts` + `workspace-hack`（`agent_engine`、`agent_providers` 仅 dev-dep；`desktop-slices` 特性门控 `brand_icons` / `web_bridge`） | 持有 `navigation_state` / `rail_menu_items` / `header_tab_items` / `sub_nav_items` 4 张工作台导航表及 `agents/` 会话流投影 | 命名空间子模块导出：`asset_service::{skills, conversations, conversation_search, accounts, memory, brand_icons, web_bridge, ai_orchestration, workbench, agents, kernel}`，**严禁根部扁平 `pub use *`** |
| 宿主 | `desktop`、`backend/cli` | `asset_service`（及共享内核/契约、`agent_providers`、`agent_engine`、`plugin_manager`；`cli` 生产禁 `sqlx` 且关闭 `desktop-slices`） | 禁直连 8 个业务切片 crate | `deny.toml` `wrappers` + `scripts/workspace-dep-policy.json` 锁死 |

- **横切底座（零业务切片依赖）**：
  - `agent_contracts`：吸收 `AgentSessionRef`、`AgentInfoView`、`AgentSessionContextView`、`AgentSessionTerminalView`。
  - `plugin_manager`：保持独立，`tar` / `flate2` 仅在此 crate。
  - `asset_core`：直接复用原名并清空全部业务，最终仅依赖 `agent_contracts` + `workspace-hack`，收敛为 8 个纯内核目录：`contracts/`、`db/`、`runtime/`、`tasks/`、`events/`、`extensions/`、`host/`、`maintenance/`。
- **纵切业务切片**：
  - `brand_icons` -> `asset_core`（独占 `quick-xml`，`plist` 为 Tauri 传递依赖）。
  - `skills` -> `asset_core`（合并 `catalog` + `mounting` + `scanner` + `target_catalog`，独占 `globset`）。
  - `accounts` -> `asset_core`（零 `conversations` 与 `agent_engine` 依赖）。
  - `conversations` -> `asset_core`、`agent_contracts`、`plugin_manager`（独占 `zstd`、`rquickjs`；`futures` 与 `agent_engine` 共用，`sqlx`、`rusqlite`、`reqwest` 收口重依赖；`zip` 仅 dev-dep）。
  - `conversation_search` -> `asset_core`、`conversations`（独占 `tantivy`、`tantivy-jieba`；零直接 SQL DML，通过 `ConversationSearchPort` 接入组合根）。
  - `memory` -> `asset_core`、`agent_contracts`、`conversations`（`regex` 与 `agent_engine` 共用；经 `SourceRootLookupPort` + `GenerationSkillLibraryPort` 零 `skills` 写耦合）。
  - `web_bridge` -> `asset_core`、`accounts`、`conversations`（独占 `axum`；`base64` 与 `agent_providers` 共用）。
- **既有独立切片**：`agent_engine`（无状态协议驱动 + ACP/Sandbox，默认私有 + 精选 `pub use`）、`agent_providers`（Provider 控制面，默认私有 + 精选 `pub use`）。
- **顶层进程内组合根**：`asset_service` -> `asset_core` + 8 个业务切片 + `agent_contracts`（`agent_engine`、`agent_providers` 仅 dev-dep，`desktop-slices` 特性门控 `brand_icons` / `web_bridge`）；持有 `navigation_state` / `rail_menu_items` / `header_tab_items` / `sub_nav_items` 4 张工作台导航表及 `agents/` 会话流投影。
- **外围宿主**：`desktop`、`backend/cli`（生产禁 `sqlx`）及未来 `server` / `mobile`，仅经 `asset_service` 消费业务切片能力。

### 2. 命名规范与保留名禁令

- 不引入 `core_kernel` / `core_contracts` 等叠名，不新增 `aiw_` 前缀（保持与 `agent_contracts`、`agent_engine`、`agent_providers`、`plugin_manager`、`cli` 一致的无前缀风格）。
- 严禁将任何 crate 或顶层模块命名为 `core`、`std`、`alloc`、`proc_macro`、`test`（规避遮蔽 `::core` 引发 `E0433`）。
- 不设模糊的 `app` 或 `system` crate（`app` 留给终端应用，原 `system` 按真实归属拆解）。

### 3. 切片内部组织与精选导出规则

- 小切片（`brand_icons`、`accounts`、`web_bridge`）内部保持扁平（如 `model.rs`/`store.rs`/`service.rs` 等单文件模块）。
- 大切片（`skills`、`conversations`、`memory`）与 `conversation_search` 内部统一采用**能力域纵切**（如 `skills` 的 `catalog/`/`mounting/`/`defaults/`/`scanner/`、`conversations` 的 `model/`/`storage/`/`sync/`/`records/`/`pricing/`/`search/`/`adapters/`/`maintenance/`/`translation/`、`memory` 的 `model/`/`storage/`/`recent/`/`recall/`/`workflows/`、`conversation_search` 的 `engine/` 等）；**严禁任何纵切业务 crate 重建 `domain/`、`store/`、`infra/`、`service/` 四层横切目录**（`service.rs` 等单文件合法，由 `no-horizontal-layer-dirs` 守卫永久锁定）。
- 所有切片 crate 与 `asset_service` 默认私有模块 + 精选 `pub use`；**严禁根部扁平 `pub use *` 通配再导出与跨切片 `prelude.rs`**（`LEGACY_PRELUDE_ALLOWLIST = []`）；`asset_service` 仅通过命名空间子模块（`asset_service::{skills, conversations, conversation_search, accounts, memory, brand_icons, web_bridge, workbench, agents, kernel}`）对外暴露类型，并通过强类型领域访问器（`service.skills()` / `conversations()` / `memory()` / `accounts()` / `brand_icons()` / `web_bridge()` / `conversation_search()`）消费切片，禁止回潮纯透传 delegates。

### 4. ADR-0025 单事务 `*_tx(&mut SqliteConnection)` 与单次 Revision Bump 约定

- 跨切片复用的底层仓储事务原语统一使用 `conn: &mut sqlx::SqliteConnection`（不再使用 `&mut Transaction<'_, Sqlite>`）；调用方传入 `&mut *tx` 以零开销适配 `Transaction` / `PoolConnection` / savepoint。
- 裸 `*_tx` 原语**不内置 `bump_state_revision_sqlx`**；由开启 `begin_immediate(pool)` 的应用层编排者在 `tx.commit()` 前对每个受影响的 `StateDomain` **恰好 bump 1 次**，彻底杜绝双倍 +2 修订缺陷。
- 该约定同时根治现存 `web_bridge/{ingest,accounts}.rs` 与 `store/accounts/account_repo.rs` 导致的 `StateDomain::Accounts` 双倍 +2 缺陷。

### 5. 吸收与舍弃的参考架构原则

来自 `docs/knowledge/deepseek-harness-architecture-reference.md`：

- **保留**：
  1. 单一 SQLite 真相源留在 `asset_core` 内核，不将存储插件化（不开放 Storage Plugin）。
  2. 切片核心不变量留在切片内，采集器、目标解析、执行器等易变实现外置为 Provider。
  3. `asset_service` 只管组合与选择，不定义业务语义（Composition controls implementation, not semantics）。
  4. 事件仅触发下游响应，禁止反向改写上游切片真相表。
- **舍弃**：不在 Rust 核心引入 Cordis 风格进程内动态热卸载容器。

### 6. 四层防漂移硬约束

1. **Cargo Workspace DAG + Rust 孤儿规则 `E0116`**：编译器物理阻断逆向依赖、循环依赖与分散 `impl AppService`。
2. **`deny.toml` + `scripts/check-workspace-dep-policy.mjs`**：`cargo-deny` 的 `[bans]` + `wrappers` + 保留名封禁；`scripts/check-workspace-dep-policy.mjs` 依托 `cargo metadata --no-deps` 校验直连依赖，免疫 `workspace-hack` 对 `zstd` / `base64` 的传递干扰。
3. **`clippy.toml` + `scripts/table-ownership.json`**：`disallowed-methods` 依托 rustc 真实语义路径（免疫 `use ... as`）；表归属清单登记 57 张常驻表 + 6 张过渡表，拦截跨切片 SQL 写入。
4. **守卫接线 + 动态元数据 + 分支保护**：守卫接入 `guards:test` / `verify:changed` / CI，依赖图通过 `cargo metadata --no-deps` 动态推导，并在 GitHub `main` 分支启用 Branch Protection（需管理员配合开启）。

## 影响与约束

### `asset_core` 8 个纯内核目录终态清单与职能

| 目录 | 职能 |
| --- | --- |
| `contracts/` | 内核级稳定契约、跨切片端口 trait、轻量值对象与错误类型（零业务实现） |
| `db/` | SQLite 连接池、迁移执行与 `MigrationHook` 生命周期、`begin_immediate` / `bump_state_revision_sqlx` 等事务原语 |
| `runtime/` | 零业务 `KernelRuntime`、`ShutdownState`、`RuntimeConfig`、设置快照与停机门闸 |
| `tasks/` | ADR-0017 后台任务流水线运行时、阶段上下文、取消与任务投影内核 |
| `events/` | 领域事件 outbox、dispatcher、consumer offset 与投递调度内核 |
| `extensions/` | 扩展与插件状态投影、健康检查及通用扩展契约（不承载任何业务切片语义） |
| `host/` | 宿主文件系统、路径锚点、进程与平台适配原语，以及只读/零写启动支撑 |
| `maintenance/` | 数据库备份、空间回收、空闲维护与日志运维等通用维护能力 |

### T01–T14 Expand-Contract 演进路线

| 工单 | Issue | 阶段 | 内容 |
| --- | --- | --- | --- |
| T01 | #497 | Expand | 落档 ADR-0029 架构规范与 AGENTS 指引指针 |
| T02 | #498 | Expand | 修绿主干边界门禁、清除死路径并将边界检查与 `rust:deny` 接入主守卫流水线 |
| T03 | #499 | Expand | 净化 `asset_core` 横切底座：剥离业务反向依赖与生产死依赖 |
| T04 | #500 | Expand | 斩断跨业务域 4 处双向循环、修复 Store 反向泄漏并建立只读跨域端口 |
| T05 | #501 | Expand | 上线结构化防漂移门禁：SQL 表归属清单、Clippy 禁用规则、`deny.toml` 策略与动态依赖路由 |
| T06 | #502 | Expand | 拆分 `AppRuntime` 与 `AppService`：落地零业务 `KernelRuntime`、`AppHost` 与分域服务骨架 |
| T07 | #503 | Expand | 建立顶层组合根 crate `asset_service` 并收口 `desktop` 与 `cli` 调用入口 |
| T08 | #504 | Expand | 探路抽离首个纵切业务 crate：`brand_icons`（独占 `quick-xml`） |
| T09 | #505 | Expand | 抽离 `skills` 纵切 crate（合并 catalog、mounting、扫描器与目标目录） |
| T10 | #506 | Expand | 抽离 `accounts` 纵切 crate（含凭据读取边界） |
| T11 | #507 | Expand | 抽离 `conversations` 纵切 crate（独占 `tantivy`、`tantivy-jieba` 与 `zstd`） |
| T12 | #508 | Expand | 抽离 `memory` 纵切 crate（独占 `regex`） |
| T13 | #509 | Expand | 抽离 `web_bridge` 纵切 crate（独占 `axum`） |
| T14 | #510 | Contract | 全量 Contract 收口：删除 `crate::backend::` 别名、扁平导出与旧四层空壳，锁死纯内核 `asset_core` |

### 已知兼容要求

- `AppService` 仍为 Tauri 与 Engine 唯一业务收口（ADR-0004）；终态唯一业务编排边界随 T07–T14 迁至 `backend/asset_service`，对外契约保持零漂移。
- `desktop` / `cli` 只读启动零写盘不变量不变（`bootstrap_readonly_runtime` 零建目录、零写盘、零迁移、零种子）。
- 迁移文件留在 `asset_core/migrations/`，并经 `MigrationHook` 接收 `conversations` 的 Pre/Post 钩子。
- 本 ADR 仅固化目标架构与边界约束，实施按 T01–T14 分阶段推进，每阶段必须保持主干绿灯与既有行为兼容。

## 修订记录（2026-12-24）

本修订对应治理 Spec #511（T01–T12，工单 #512–#523），将 ADR-0029 从「切片间隔离」推进到「切片内部与工作区依赖治理」终态：

### 1. Phase 1：切片内部能力纵切（#513–#519）

- `skills`、`memory`、`conversations` 三个大切片移除 `domain/`、`store/`、`infra/`、`service/` 四层横切目录，按能力域重组：
  - `skills` -> `catalog/`、`mounting/`、`defaults/`、`scanner/` + 根级 `service.rs` / `runtime.rs` / `ports.rs` / `sql.rs` / `query_helpers.rs` / `target_catalog.rs`。
  - `memory` -> `model/`、`storage/`、`recent/`、`recall/`、`workflows/` + 根级 `service.rs` / `runtime.rs` / `params.rs` / `types.rs` / `public.rs` / `tasks.rs` / `event_handlers.rs`。
  - `conversations` -> `model/`、`storage/`（含 `conversation_repo/`、`three_tier/`、`web_record_repo/`）、`sync/`、`records/`、`pricing/`、`search/`（后抽离）、`adapters/`（含 `runner/`、`conversation_script_catalog/`）、`maintenance/`、`translation/` + 根级 `service.rs` / `runtime.rs` / `params.rs`。
- 全部旧内部 `prelude.rs` 物理删除并改为显式导入，`LEGACY_PRELUDE_ALLOWLIST = []`；`scripts/check-crate-export-policy.mjs` 新增 `no-horizontal-layer-dirs` 规则，永久禁止 7 个纵切 crate 重建四层目录（`service.rs` 单文件合法）。
- 测试文件统一镜像命名（`dir/mod.rs` -> `dir/<dir>_tests.rs`），`asset_core` 最后 2 个历史 `tests.rs` 迁移后 `LEGACY_UNMIRRORED_TESTS_RS_ALLOWLIST = []`。

### 2. Phase 2：`conversation_search` 独立切片（#520）

- 抽离 `backend/conversation_search` 独立 crate，独占 `tantivy` 与 `tantivy-jieba`；`conversations` 不再直接依赖检索索引引擎，仅保留切面类型与通过精选仓储原语/`ConversationSearchPort` 协作的查询编排。
- 在 `asset_core::contracts` 新增窄端口 `ConversationSearchPort`（及 `NoopConversationSearchPort`），`asset_service` 组合根负责端口绑定。
- `deny.toml` 的 `wrappers`、`scripts/workspace-dep-policy.json` 工作区 DAG、`scripts/change-impact.mjs` 业务域映射（`conversation_search` 归入 `conversations` 域）同步更新。

### 3. 根 `[workspace.dependencies]` 统一（#512）

- 根 `Cargo.toml` 新增 `[workspace.dependencies]`，统一钉版 33 项跨 crate 共享第三方依赖（`sqlx` / `reqwest` / `zip` 在根关闭 `default-features`）；全部成员 `Cargo.toml` 统一改为 `{ workspace = true }` 并保留各自显式 `features`。
- `workspace-hack` 经 `cargo hakari generate` / `manage-deps --yes` 同步，`pnpm workspace-hack:check` 防漂移。

### 4. `AppService` 强类型访问器与 delegates 收口（#521–#522）

- 小域与其余纯透传 delegates（`accounts`、`brand_icons`、`web_bridge`、`skills`、`conversations_*`、`memory_*`）全部移除，调用方统一经强类型领域访问器（`service.accounts()`、`service.skills()`、`service.conversations()`、`service.memory()`、`service.brand_icons()`、`service.web_bridge()`、`service.conversation_search()`）消费切片能力。
- `delegates/` 仅保留真正的跨切片编排（`agents.rs`、`ai_translation.rs`），并由 `scripts/check-asset-service-delegates.mjs` 守卫永久防回潮（行数预算 ≤400、禁止 `self.<slice>.<method>(...)` 纯透传）。

### 5. 终态验证基线

- 全量回归命令：`pnpm workspace-hack:check`、`pnpm rust:fmt`、`pnpm rust:clippy`、`pnpm rust:deny`、`pnpm guards:test`、`pnpm check:boundaries`、`pnpm test:boundaries`、`pnpm rust:guards:test`、`pnpm plugin-guards:check`、`pnpm check:surface-matrix`、`pnpm rust:test:full`（`ASSETIWEAVE_ALLOW_FULL_CHECK=1`）、`pnpm lint`、`pnpm typecheck`、`pnpm test`。

## 修订记录（2026-12-30，#496 彻底收口补救）

针对人工复核发现的 `#496` / `#511` 盲区完成终态补救：

1. **清理 `backend/agent_engine` 旧四层与退役执行栈**：物理删除零外部调用的 `application/`、`domain/`、`infrastructure/` 目录；将仍被 `asset_service` 消费的 `AgentsRuntime`、`session_streams`、`session_events`、`map_provider_event_to_session_event` 与 Agent 响应/查询 DTO 迁入 `backend/asset_service/src/agents/`；将顶层保留名模块 `core/` 改名为 `primitives/`，并将现役 `wrap_tokio_command`/`resolve_host_executable` 收敛至 `process_exec.rs`；补齐 `rust-version = "1.96.0"` 与零引用依赖清理。
2. **斩断幽灵与生产冗余耦合**：删除 `accounts` 零生产调用的 `acp_projection` / `project_account_as_agent`，移除 `accounts -> agent_engine` 依赖；移除 `asset_service` 对 `agent_engine`（移至 dev-dep）、`plugin_manager`、`arc-swap` 的生产依赖并将 `rusqlite`/`dirs`/`sha2`/`async-trait` 移回 dev-dep；清理 `ai_orchestration`/`cli`/`skills`/`agent_engine` 零引用依赖及 `asset_core/src/host/http_client.rs` 零调用下载函数；将 `desktop/.../agents/market.rs` 收口为经 `asset_service::agents::AgentCatalogEntry`。
3. **统一收口 `agent_engine` 与 `agent_providers` 导出面**：两 crate 全部子模块改为私有 `mod` 并精选根级 `pub use`，同步更新全部宿主与测试导入路径。
4. **补齐守卫盲区与基线收紧**：
   - `scripts/check-crate-export-policy.mjs`：`SLICE_CRATES` 扩至 10 个 crate（纳入 `agent_engine`、`agent_providers`），`HORIZONTAL_LAYER_DIR_NAMES` 补齐 `application`/`infrastructure`，新增 `no-reserved-top-level-module` 守卫（禁 `core`/`std`/`alloc`/`proc_macro`/`test`）；
   - `scripts/workspace-dep-policy.json` 与 `deny.toml`：补齐 `agent_contracts`/`plugin_manager`/`agent_providers`/`asset_service`/`ai_orchestration` 依赖边界与 `agent_engine` wrapper 限制；
   - `scripts/check-module-boundaries.sh`：清理已废弃 `infrastructure/` 路径与古董规则，收紧 `block_on`、`Result<_, String>`、`map_err(AppError::external)` 与 `AppError::External` 基线；
   - `backend/asset_core/src/db/database_tests.rs`：修复 `production_code_has_zero_turn_question_remnants` 动态扫描全部 `backend/*/src`；
   - `scripts/table-ownership.json` 与 ADR-0016（标 `Superseded by ADR-0029`）同步至终态事实。
5. **重依赖口径校准**：明确 `regex`（`memory` + `agent_engine`）、`base64`（`web_bridge` + `agent_providers`）、`tar`/`flate2`（`plugin_manager` + `cli` 自更新）、`futures`（`conversations` + `agent_engine`）的真实归属。
