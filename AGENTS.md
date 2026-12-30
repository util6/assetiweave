# 仓库架构与开发指引 (Repository Guidelines)

## 1. 项目定位与核心红线 (Core Constraints)

- **产品定位**：AssetIWeave 是本地优先（Local-first）的 AI 文件资产挂载管理器，统一管理 Prompt、Rule、Memory、Skill、MCP、Agent 等本地文件资产与会话记录。
- **业务唯一收口**：`backend/asset_service` 的 `AppService` 是 Tauri 与 Engine 唯一的业务编排边界。前端禁止绕过 `frontend/src/services/` 直调 `invoke(...)`；CLI 禁止绕过 `AppService` 直接读写 SQLite 或操作挂载（见 ADR-0029）。
- **持久化真相源**：SQLite 是应用状态、配置、业务记录与挂载意图（`asset_mounts`）的唯一真相源；数据库变更必须通过 `backend/asset_core/migrations/`。源资产目录默认只读。
- **用户级插件启用唯一声明源（ADR-0025）**：插件启停以 SQLite 独立表 `plugin_enablements` 为唯一声明式真相源（写声明须在同一事务内 `bump_state_revision_sqlx` 推进 `adapters` 域）；严禁写回 `conversation_adapters.enabled`、内存缓存启用集合，或让启动对账反向改写声明。网页账号启停由 `accounts.status` 管理。
- **单机本地 Cockpit 零租户（ADR-0027）**：严禁引入 `tenant_id` / `tenantId` 或任何租户切换状态；须通过 `pnpm guards:test`（含 `scripts/check-domain-invariants.mjs`）。
- **单层直接软链接**：默认从目标 App 目录直连真实源资产，禁止引入中间软链接池。
- **长任务与并发安全**：I/O 密集操作必须后台化，禁止持全局锁阻塞 UI 或核心读写。
- **前端视觉与壳层红线（ADR-0009）**：遵循 `agent-docs/governance/frontend-design-system.md`。严禁在控件上使用 `rounded-sm`/`rounded-md`、硬编码色值/Tailwind 调色盘、Ad-hoc 按钮输入框。工作台页面统一 `WorkspacePageShell` + `RenderSafeScrollSurface(scrollRole="primary" | "local")`，禁止直接引入 `CollapsibleHeader` 或手写 `onScrollCapture` / `data-collapsible-scroll`。

## 2. 模块职责与运行时数据流 (Architecture & Data Flow)

- **桌面端**：`React (UI) -> frontend/src/services -> Tauri Commands -> asset_service::AppService -> 纵切 Crate / asset_core -> SQLite & FS`。
- **CLI**：`backend/cli (aiwc) -> In-Process asset_service::AppService -> 共享切片与纯内核`（`default-features = false` 隔离桌面切片，ADR-0032）。
- **目录与 Crate 边界**（由 Cargo DAG、`deny.toml`、`clippy.toml`、`scripts/check-module-boundaries.sh` 强制约束）：
  - `frontend/src/`：React 19 + TypeScript，`components/{foundation,ui} -> common -> {groups,assets,sources,conversations}`。
  - `desktop/`：Tauri 2 桌面宿主壳（`adapters/`、`windows/nsis/`）。
  - `backend/agent_contracts/`：零业务跨切面契约；`backend/plugin_manager/`：插件包发现/信任/下载；`backend/agent_engine/`：ACP + Direct HTTP 纯引擎（零 DB）；`backend/agent_providers/`：Provider 控制面。
  - `backend/asset_core/`：纯横切内核，仅含 8 目录（`contracts/`、`db/`、`runtime/`、`tasks/`、`events/`、`extensions/`、`host/`、`maintenance/`），仅依赖 `agent_contracts` 与 `workspace-hack`。
  - 纵切切片 Crate：`brand_icons/`、`skills/`、`accounts/`、`conversations/`、`conversation_search/`（独占 `tantivy`）、`memory/`、`web_bridge/`、`ai_orchestration/`（ADR-0031）。全部子模块按能力域纵切，禁建 `domain/`/`store/`/`infra/`/`service/` 横切目录。
  - `backend/asset_service/`：唯一组合根（默认 `desktop-slices` 特性隔离 `brand_icons` / `web_bridge`）；`backend/cli/`：Rust Native `aiwc` 单二进制；`backend/cli/schema/contract.json`：契约快照。

## 3. 开发、契约与验证命令 (Commands & Baseline)

> 完整分级验证矩阵、跨平台敏感路径清单、Windows 按需验证与发布流水线（ADR-0032）、`workspace-hack` 操作指南、Worktree 隔离规范与集成测试入口白名单已下沉至 [agent-docs/governance/testing.md](agent-docs/governance/testing.md)（`§1`–`§10`）。

- **本地变更验证（默认）**：`pnpm verify:changed`（支持 `--full`、`--compact`、`--dry-run`、`--no-cache`）；`pnpm verify:impact` 预览影响面。常规开发循环禁无条件跑全工作区检查或未过滤的 `-p asset_core`（仅最终集成收口显式设 `ASSETIWEAVE_ALLOW_FULL_CHECK=1`）。
- **前端**：`pnpm dev`、`pnpm typecheck && pnpm lint && pnpm test && pnpm build`、`pnpm knip`。
- **桌面联调**：`pnpm tauri:dev`；产物预算显式检查：`pnpm artifacts:check` / `pnpm artifacts:guard` / `pnpm artifacts:clean`。
- **Rust**：`pnpm rust:fmt && pnpm rust:clippy && pnpm rust:test`（`rust:test` 经 `scripts/rust-test-entry.mjs` 路由，改动 `backend/cli/` 自动切 `--profile default`；显式全量：`ASSETIWEAVE_ALLOW_FULL_CHECK=1 pnpm rust:test:full`；依赖门禁：`pnpm rust:deny` / `cargo deny check bans`；特性统一：`pnpm workspace-hack:check`）。
- **守卫与边界**：`pnpm guards:test`、`pnpm check:boundaries`、`pnpm test:boundaries`。
- **CLI 与可选 Git Hook**：`cargo test -p cli`、`CARGO_PROFILE=debug pnpm cli:install`（默认 `--release` 单二进制 `aiwc`）、`pnpm cli:install:test`、`pnpm cli:release-audit`、`pnpm hooks:install`（启用暂存 `.rs` 轻量 `rustfmt --check`）。
- **Adapter**：`pnpm conversation-adapters:check && pnpm conversation-adapters:test`、`pnpm conversation-adapters:verify-live`（改 `builtin-assets/adapters/` 后必须真机核验）。
- **Worktree**：`pnpm worktree:{create,acquire,release,clean,list}`（详见 `agent-docs/governance/testing.md §9`）。
- **环境基线**：Node 22、pnpm 10、Rust 1.96.0+。

## 4. 架构规范与开发模式 (Engineering Patterns)

- **代码风格**：TypeScript 2 空格/分号/双引号（`PascalCase` 组件类型、`camelCase` 函数/`use*` hooks）；Rust 遵守 `rustfmt`。
- **Rust 测试组织与文件规模**：新增 unit test 必须分离到同级 `*_tests.rs`（目录模块 `dir/mod.rs` 对应 `dir/<dir>_tests.rs`），业务文件末尾仅保留 `#[cfg(test)] #[path = "<filename>_tests.rs"] mod tests;`，禁为拆分测试扩大私有可见性。目录入口 `mod.rs` 必须保持纯门面（仅允许 `mod` 声明、`pub* use` 再导出与 `#[cfg(test)] #[path = "..."] mod tests;`），禁止写入项定义或私有 `use`。单业务文件 500 行关注线、**1000 行硬上限**。
- **长耗时任务与跨进程同步（ADR-0017 / ADR-0025 / ADR-0031）**：预期 >1s 操作必须经 `AppService::spawn_pipeline_task` 纳管（≥2 阶段、`stages::*` 常量、`cx.enter_stage(...)` RAII 守卫）；`TaskContext::untracked()` 仅限 `#[cfg(test)]`；统一发射 `task-updated`，禁私造 `*-task-updated`。六个存储域写事务内通过 `bump_state_revision_sqlx` 推进 `state_revisions`，经 `state-invalidated { domains }` 触发前端 `StateInvalidationBridge` 域级失效（映射位于 `frontend/src/app/query/stateDomains.ts`）。
- **Adapter 与 `aiwc` 契约同步（ADR-0030）**：对话适配器由 Rust 内嵌 `rquickjs` 执行（零外部 Node/`sqlite3` 依赖），闭环为 `adapter scaffold -> adapter test -> adapter upgrade`；修改 `backend/cli/` 命令或输出契约须同步 `package.json` 验证脚本与 `builtin-assets/skills/`。
- **提交规范**：Conventional Commits 原子提交，禁提交日志、凭证与编译产物。

## 4.1 规则与强制门禁对照表 (Rule Enforcement Table)

| 规则 | 强制执行器 | 层级 |
| --- | --- | --- |
| 工作区单向 DAG、全 crate 登记、保留名、重依赖独占、零 dev-dep 环与禁止 `allowedWorkspaceDeps ∩ forbiddenDirectDeps` 自矛盾 | `Cargo` + `deny.toml` + `scripts/check-workspace-dep-policy.mjs` (`guards:test` / CI) | Architecture + Lint/CI |
| `asset_core` 8 目录纯内核布局与禁 `backend` 别名 | `tools/arch_guard` (`backend_root_layout`, `pnpm rust:arch-guard` / CI) | Architecture + Lint/CI |
| 10 个纵切 crate（含 `agent_engine` / `agent_providers`）默认私有 + 精选 `pub use`、`asset_service` 11 命名空间、禁根部 `pub use *`、禁顶层保留名模块（`core`/`std`/`alloc`/`proc_macro`/`test`）、禁回流 `AppRuntime`、`LEGACY_PRELUDE_ALLOWLIST = []` | `tools/arch_guard` (`crate_export_policy`, `pnpm rust:arch-guard` / CI) + `scripts/check-module-boundaries.sh` (`guards:test`) | Architecture + Lint/CI |
| 纵切 crate 禁重建 `application/`/`domain/`/`infrastructure/`/`infra/`/`store/`/`service/` 横切目录（`service.rs` 等单文件合法，`no-horizontal-layer-dirs`） | `tools/arch_guard` (`crate_export_policy`, `pnpm rust:arch-guard` / CI) | Architecture + Lint/CI |
| `asset_service` 禁纯透传 delegates（仅保留跨切片编排与授权 AI 委派，delegates 生产行数预算 ≤400） | `tools/arch_guard` (`asset_service_delegates`, `pnpm rust:arch-guard` / CI) | Architecture + Lint |
| Rust 未镜像 `tests.rs` 棘轮锁零（`LEGACY_UNMIRRORED_TESTS_RS_ALLOWLIST = []`）与单元测试分离 | `tools/arch_guard` (`rust_test_org`, `pnpm rust:arch-guard` / CI) | Lint/CI |
| 目录模块 `mod.rs` 纯门面化（禁项定义/内联 `mod {}`/私有 `use`，双棘轮只减不增）与统一 `dir/mod.rs` 布局 | `tools/arch_guard` (`pnpm rust:arch-guard` / CI) + `[workspace.lints.clippy] self_named_module_files` | Architecture + Lint/CI |
| 根 `[workspace.dependencies]` 统一钉版（含跨 ≥2 crate 共享第三方依赖自动校验）、`cli -> asset_service` `default-features = false` / 禁 `desktop-slices` 约束与 `.config/hakari.toml` 强排除 `assetiweave`（ADR-0032） | `Cargo.toml` + `scripts/check-workspace-hack.mjs` (`workspace-hack:check`) + `scripts/check-workspace-dep-policy.mjs` (`guards:test` / CI) | Architecture + Lint/CI |
| SQLite 写事务强制 `BEGIN IMMEDIATE`（禁裸 `.begin()`） | `clippy.toml` (`disallowed-methods`: `sqlx::{Pool,Connection,Acquire,Transaction}::begin*`) (`rust:clippy`) | Lint/CI |
| ADR-0025 / ADR-0029 §4：`bump_state_revision_sqlx` 仅接收 `&mut sqlx::Transaction<'_, sqlx::Sqlite>`；裸 `*_tx` 统一 `&mut sqlx::SqliteConnection` 且禁内置 bump | **Rust 类型系统** + `tools/arch_guard` (`tx_contract`, `cargo check` / `pnpm rust:arch-guard` / CI) | Type + Lint |
| SQL 跨切片写隔离与废弃只读表禁写 | `scripts/check-sql-table-ownership.mjs` + `scripts/table-ownership.json` (`guards:test`) | Lint/CI |
| 零多租户残留（ADR-0027，含 `backend` 切片零 `*_for_tenant`/`with_tenant_id`） | `scripts/check-domain-invariants.mjs` (`no-tenants`, `guards:test`) | Lint/CI |
| 零 `conversation_sources` 残留（#351）与便携 `stream_id`（#492） | `scripts/check-domain-invariants.mjs` (`no-conversation-sources` / `portable-stream-ids`, `guards:test`) | Lint/CI |
| ADR-0017 禁生产 `TaskContext::untracked()` 与私有 `*-task-updated` 通道棘轮 | `#[cfg(test)]` 编译期隐藏 + `scripts/check-domain-invariants.mjs` (`private-task-events`, `check:boundaries`) | Type/Compile + Lint |
| 防重构旧逻辑残留（`#[allow(dead_code)]` 逐文件单向棘轮 + 生产目标死代码审计） | `tools/arch_guard` (`dead_code_allow_ratchet`, `pnpm rust:arch-guard` / CI) + `pnpm rust:dead-code:audit` | Lint/CI |
| 禁后端同步运行时桥（`block_on`/`run_sync`/`Runtime`）与 Tauri 绕过 `AppService` | `clippy.toml` + `scripts/check-module-boundaries.sh`（动态发现全 `backend/*/src`） | Lint/CI |
| 插件禁阻塞 HTTP、禁编译期嵌入插件资产（`cleaning/` 兜底除外）、四层单向依赖与零 `node:*`/`child_process`/`sqlite3`/`createRequire`/`process.env`、唯一真相源（零 `generatedCopies`/重复大文件）、1000 行硬上限与禁纯透传薄壳、跨驱动重复顶层 helper 只减不增棘轮、驱动禁横切分层目录、`cleaning/passes/` 禁数字前缀与互导、禁无界缓冲、ADE 归属与受控渲染器红线、禁旧 CDP 抓取、守卫 scope 防死路径 | `scripts/check-plugin-architecture-guards.mjs` + `scripts/conversation-adapter-packages.mjs` (`guards:test` / `conversation-adapters:check` / CI) | Architecture + Lint/CI |
| 适配器 `.mjs` 全量 V8 ESM 语法、相对导入文件存在性与 `cleaning/pipeline.mjs` `validatePipelineOrder` 校验 | `scripts/conversation-adapter-packages.mjs` (`conversation-adapters:check` / CI) | Lint/CI |
| 内嵌 JS `Cargo.toml` dev-profile 安全（`rquickjs-sys`/`rquickjs-core`/`zstd-sys` `opt-level >= 2`，禁 `[profile.dev.package."*"] debug = false`）与 `rquickjs` Drop 顺序 | `scripts/check-plugin-architecture-guards.mjs` (`guards:test` / CI) | Lint/CI |
| SQLite 迁移 `json_object(..., json(*_json))` 字段与 Rust `*_meta_json` 兼容反序列化 | `scripts/check-migration-json-deserializers.mjs` (`guards:test` / CI) | Lint/CI |
| 跨平台防退化（Windows GUI 子系统、禁裸脚本执行、`.sh`/`.ps1`/`.nsh` 与 `scripts/git-hooks/*` LF 行尾、bash 3.2 可移植性与 `bash -n` 语法、双端窗口配置与 NSIS 钩子、CLI 分发脚本 PR Windows 快轨路由） | `scripts/check-cross-platform-guards.mjs` + `scripts/pe-subsystem.mjs` + `scripts/change-impact.mjs` + `scripts/release-audit.js` (`guards:test` / CI) | Lint/CI |
| 文件规模上限（≤1000 行）、Rust 单元测试分离/镜像命名与集成入口白名单 | `scripts/check-backend-line-limits.mjs` + `scripts/check-frontend-line-limits.mjs` + `tools/arch_guard` (`rust_test_org` / `integration_entries`, `pnpm rust:arch-guard` / CI) | Lint/CI |
| 测试宿主机 `$HOME` 写前熔断 | `asset_core::runtime::config::ensure_test_filesystem_mutation_isolated` + `tools/arch_guard` (`host_fs_guard`, `pnpm rust:arch-guard` / CI) | Runtime Guard + Lint/CI |
| 前端禁绕过 `services/` 调 Tauri、禁裸截断类、禁新增原生 `title=`、禁新增 `rounded-sm`/`rounded-md`、禁硬编码色值/Tailwind 调色盘、强制 `WorkspacePageShell` | `eslint.config.mjs` + `frontend/src/architectureBoundaries.test.ts` + `frontend/src/theme/themeGuard.test.ts` | Lint + Test |
| 守卫自完备（新增 `scripts/check-*.mjs` 必接线、静态白名单路径必存在） | `scripts/ci-workflow-consistency.test.mjs` (`guards:test`) | Test/CI |
| `backend/skills/src/ports.rs` 与 `backend/conversations/src/{records,storage}/` 异步路径规范化禁 inline 阻塞 `fs::canonicalize` / `resolve_real_path_lossy` / `resolve_skill_invocation` | `#[cfg(test)]` + `tools/arch_guard` (`no_async_blocking_fs`, `pnpm rust:arch-guard` / CI) | Type/Compile + Lint/CI |
| 应用图标统一走图标中心（`<AppBrandBadge>`） | `frontend/src/architectureBoundaries.test.ts` | Test/CI |
| `WorkspacePageShell` 页面复用 `DataToolbar` 与 `<ResizableColumns>`、查询态必配 `*Skeleton`、`theme-*` 必声明、后台任务静默提交、核心路由必配 `loader` 预取 | `frontend/src/architectureBoundaries.test.ts` | Test/CI |
| `aiwc` 能力工具白名单、只读边界与 `builtin-assets/skills/*/SKILL.md` 命令契约同源 | `backend/cli/src/commands/ai_tests.rs` (`cargo test -p cli` / CI) | Test/CI |
| CLI 启动访问路由 100% 叶子覆盖、禁父级通配符与 `STATIC` 命令零 DB 校验 | `backend/cli/src/commands/startup_tests.rs` + `readonly_startup_cli_tests.rs` (`cargo test -p cli` / CI) | Type + Test/CI |
| 改动 `backend/cli/` 时本地 `verify:changed` / `rust:test` 自动切换 `--profile default`（防 `local` profile 静默跳过 `cli_tests`）；非 TTY 下自动追加失败即时输出参数 | `scripts/verify-changed.mjs` + `scripts/rust-test-entry.mjs` (`rust-test-entry.test.mjs` / `guards:test`) | Test/CI |
| Tauri-only 免除清单单一真相源与 Surface Matrix 同步 | `scripts/surface-matrix-exemptions.txt` + `transport_tests.rs` + `pnpm check:surface-matrix` (`guards:test` / CI) | Architecture + Test/CI |
| `BackendSettings` ↔ `frontend/src/store/settings/settingsSchema.ts` 跨栈字段保真 | `frontend/src/store/settings/settingsSchema.test.ts` (`pnpm test` / CI) | Test/CI |
| >1s 长任务流水线化粒度、其余 UI 交互体验细节、Adapter 真机 `verify-live` 验收、PR 拆分粒度 | 无全自动拦截 | Judgment / Code Review |

## 5. 事实源与文档规范 (Source of Truth)

- **权威性优先级**：代码与测试事实（代码、测试、CLI `--help`） > 规划事实（GitHub Issues） > 术语字典（`CONTEXT.md`） > 架构决策（`agent-docs/adr/`） > 用户文档（`docs/`）。
- **目录隔离**：`docs/` 存放用户手册与长期知识；`agent-docs/` 存放治理规范（`governance/`）、架构决策（`adr/`）与专项实施计划（`feature-plans/`）。

## 6. Agent 治理与专项路由 (Governance & Agent Skills)

- 问题追踪器：`agent-docs/governance/issue-tracker.md`（活跃工单以 `gh issue list --state open` 为准）
- 分诊标签：`agent-docs/governance/triage-labels.md`
- 领域文档：`agent-docs/governance/domain.md`
- 前端设计系统：`agent-docs/governance/frontend-design-system.md`
- 测试与验证治理（含跨平台敏感路径/发布流水线/`workspace-hack`/Worktree 细则）：`agent-docs/governance/testing.md`
