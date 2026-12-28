# 仓库架构与开发指引 (Repository Guidelines)

## 1. 项目定位与核心红线 (Core Constraints)

- **产品定位**：AssetIWeave 是本地优先（Local-first）的 AI 文件资产挂载管理器，统一管理 Prompt、Rule、Memory、Skill、MCP、Agent 等本地文件资产与会话记录。
- **业务唯一收口**：`backend/asset_service` 的 `AppService` 是 Tauri 与 Engine 唯一的业务编排边界。前端禁止绕过 `frontend/src/services/` 直调 `invoke(...)`；CLI 禁止绕过 Engine 直接读写 SQLite 或操作文件挂载。目标架构与边界规范以 `agent-docs/adr/0029-pure-kernel-vertical-slices-and-asset-service.md` 为权威事实源。
- **持久化真相源**：SQLite 是应用状态、配置、业务记录与挂载意图（`asset_mounts`）的唯一真相源。数据库变更必须通过 `backend/asset_core/migrations/`。源资产目录默认只读，严禁向第三方仓库写入应用状态。
- **用户级插件启用唯一声明源（ADR-0025）**：插件启停（`com.assetiweave.*` 是否启用）以 SQLite 独立声明表 `plugin_enablements` 为**唯一声明式真相源**（与包健康状态 `app_extensions.runtime_status` 及适配表行 Projection 完全解耦；仅首次升级时从 `$ASSETIWEAVE_HOME/plugins.json` 只读导入一次，运行时已退役 `plugins.json` 读写与文件监听器）。写声明时必须在同一 SQLite 事务内通过 `bump_state_revision_sqlx` 推进 `adapters` 域修订。SQLite 的业务表、账号资产、同步游标（`conversation_sync_cursors`）与内部数据流身份（`conversation_streams`，无 `enabled` 列、无用户暴露面）不承载启停决策；**严禁**把启用开关写回 `conversation_adapters.enabled`、在常驻进程内存缓存启用集合，或让启动对账/包异常检测反向改写 `plugin_enablements`。网页账号的独立启停继续由 `accounts.status` 管理，执行条件为「插件已声明启用 && 账号 Active」。
- **单机本地 Cockpit 架构红线（ADR-0027）**：全仓已彻底剥离多租户模型与交互面。**严禁**在 SQLite 业务表、Tauri 命令、Engine 路由、CLI 参数或前端 Query Key 中引入 `tenant_id` / `tenantId` 或任何租户切换状态；所有变更必须通过 `pnpm guards:test`（含 `scripts/check-no-tenants.mjs`）静态守卫。
- **单层直接软链接**：默认采用从目标 App 目录直连真实源资产的单层直接软链接，禁止私自引入中间软链接池。
- **长任务与并发安全**：目录扫描、大批量挂载、远程拉取、会话同步等 I/O 密集操作必须后台化，禁止在耗时任务期间持有全局应用锁阻塞 UI 或核心读写。
- **前端视觉与壳层规范红线**：所有页面与组件必须严格遵循 ADR-0009 与 `agent-docs/governance/frontend-design-system.md` (AssetIWeave UI)。严禁自由发挥、严禁在交互控件上使用 `rounded-sm`/`rounded-md` 等生硬方角破坏流体质感、严禁 Ad-hoc 拼凑未经设计系统收口的按钮与输入框。新 UI 必须以“对话记录”与“Skill 目录总览”为黄金参考系。工作台页面（Catalog、Sources、Skill Groups、Skill Mounts、Conversations、Memory）统一使用 `WorkspacePageShell` + `RenderSafeScrollSurface(scrollRole="primary" | "local")`，禁止页面直接引入 `CollapsibleHeader` 或手写 `onScrollCapture` / `data-collapsible-scroll`。

## 2. 模块职责与运行时数据流 (Architecture & Data Flow)

- **桌面端交互流**：`React (UI) -> frontend/src/services -> Tauri Commands -> asset_service::AppService -> 纵切 Crate / 纯内核 asset_core -> SQLite & 文件系统`。
- **CLI 执行流**：`Rust Native (backend/cli) -> In-Process asset_service::AppService -> 共享切片与纯内核`。
- **核心模块边界**：
  - `frontend/src/`：React 19 + TypeScript。基础控件位于 `components/foundation` 与 `components/ui`，跨域复用组件在 `components/common`，业务域按 `components/{groups,assets,sources,conversations}` 组织。
  - `desktop/`：Tauri 2 桌面宿主壳。`adapters/` 负责 Tauri 命令、Engine stdio 协议、系统胶水与后台任务投影。
  - `backend/`：纯 Rust 业务核心多 Crate（ADR-0029 T14 终态）：
    - `backend/agent_contracts/`：跨切面契约（错误/端口/执行协议类型），零业务实现。
    - `backend/plugin_manager/`：插件包发现、信任、生命周期与组合注册。
    - `backend/agent_engine/`：强 AI 纵切纯引擎（ACP 协议、L1 Profile 沙箱隔离、进程生命周期托管、执行运行时，零数据库依赖）。
    - `backend/agent_providers/`：Provider 控制面与真机探测。
    - `backend/asset_core/`：**纯横切内核**，仅含 8 个目录：`contracts/`（错误/校验/端口/状态修订/参数）、`db/`（SQLite 连接/migrations 执行/编解码/内核表仓储）、`runtime/`（KernelRuntime/配置/设置/应用注册表/停机）、`tasks/`（任务运行时与视图）、`events/`（Outbox 与事件分发）、`extensions/`（插件扩展内核）、`host/`（文件系统/路径/进程/HTTP/日志宿主能力）、`maintenance/`（备份与空间回收）。仅依赖 `agent_contracts` 与 `workspace-hack`。
    - 纵切业务切片 Crate：`backend/brand_icons/`（品牌图标与 SVG 净化）、`backend/skills/`（Skill 目录/挂载/默认播种）、`backend/accounts/`（账号与凭据）、`backend/conversations/`（对话会话、记录投影、适配器、定价、维护与翻译）、`backend/conversation_search/`（独立会话全文检索纵切，独占 `tantivy` / `tantivy-jieba`，经 `asset_core::contracts::ConversationSearchPort` 接入）、`backend/memory/`（记忆召回与归档）、`backend/web_bridge/`（本地 Web Companion HTTP 桥）。全部纵切 crate 内部按能力域纵切（如 `catalog`/`mounting`/`defaults`/`scanner`、`model`/`storage`/`sync`/`records`、`pricing`/`search`/`adapters`/`maintenance`/`translation` 等），严禁重建 `domain/`、`store/`、`infra/`、`service/` 四层横切目录（`service.rs` 等单文件合法）。
    - `backend/ai_orchestration/`：统一内部 AI 过程编排底座（ADR-0031）。承载 7 项注册能力（`context.handoff`、`conversation.topic_grouping`、`memory.cognition`、`memory.recall`、`prompt.optimization`、`session.title`、`translation.card`）、双通道 `aiwc` CLI 策略沙箱与零 Shell 进程内代理、中性 5 表编排账本与自动化预检（`StateDomain::Orchestration`），全部子模块保持私有并通过精选 `pub use` 对外暴露。
    - `backend/asset_service/`：**唯一组合根**，装配内核与全部切片、持有 `AppService` / `AppHost`、启动编排、delegates、工作台导航、Agents 编排胶水与集成测试聚合套件。
    - `backend/cli/`：Rust Native 纯客户端（`aiwc`），以 In-Process CLI 方式直连 `AppService`，零跨进程 IPC 与管道开销，实现微秒级响应。
    - 模块边界与依赖方向由 Cargo DAG、`deny.toml`、`clippy.toml` 与 `scripts/check-module-boundaries.sh` 强制约束（旧四层词法守卫已退役）。
  - `backend/cli/schema/`：Engine/CLI 契约快照（`backend/cli/schema/contract.json`，原归档 Go `cli/` 目录已移除）。

## 3. 开发、契约与验证命令 (Commands & Baseline)

- **分级验证矩阵 (Tiered Verification Matrix)**：
  - **本地开发与子工作树循环（默认）**：统一优先使用 `pnpm verify:changed`（可选 `--full` 强制完整前端套件/构建与全阶段检查、`--compact` 紧凑诊断、`--dry-run` 预览路由、`--no-cache` 强制重跑），底层与 CI 共用 `scripts/change-impact.mjs`（可通过 `pnpm verify:impact` 查看受影响域与 crate 集合；CI 通过 `--event "${{ github.event_name }}"` 传入 PR/主干事件）：
    - 纯文档改动：仅运行轻量规范守卫（`pnpm guards:test`），跳过前后端编译与测试。
    - 纯前端改动：本地开发快轨仅运行前端 lint / format / typecheck / 关联单测（`--full`、全量触发或 CI 才跑完整 Vitest / knip / artifacts / build）与守卫，**严禁**触发 Rust 或 Windows 检查。
    - 后端 crate 改动：按依赖图自动推导受影响 crate 及其上游传递依赖，对受影响集合运行 `cargo clippy`；测试阶段在**本地开发循环**（非 CI、非 `--full`、未命中 `shared` 底座）启用 `--profile local` 并按 `scripts/change-impact.mjs` 的 Rust 业务域与耦合表编译 `nextest -E` 过滤器（例如仅改 `conversations` 时只联动 `conversations` + `memory`），命中 `shared` 底座、未知路径、`--full` 或 CI 时自动 fail-open 为完整 crate / workspace；变更 `Cargo.toml` / `Cargo.lock` 等构建输入时追加 `pnpm workspace-hack:check`。
    - 对话适配器脚本改动：运行 `pnpm conversation-adapters:check && pnpm conversation-adapters:test` 与守卫（若修改 `builtin-assets/adapters/cleaning/` 内嵌脚本或清单，同步推导 `conversations` 上游）；对话适配器属于跨平台敏感路径，PR 阶段即触发 Windows 快轨。
    - 未知或共享根配置改动：按 fail-open 原则回退全量检查。
  - **跨平台敏感路径路由与 Windows 快轨**：`pull_request` 下仅命中敏感路径或对话适配器时置 `run_windows=true`，纯前端（非窗口标题栏）、文档与普通后端 crate 改动跳过 Windows（普通后端收敛至主干合入后验证）；`push` 保留后端改动触发 Windows 的既有行为，未知/共享根配置仍 fail-open 全量：
    - 桌面平台系统胶水：`desktop/src/adapters/platform*.rs`、`cli_tools*.rs`、`mod.rs`、`prompt_clipboard*.rs`、`desktop/src/state_invalidation/host*`。
    - 挂载与部署实现：`backend/skills/**`、`backend/asset_core/src/host/**`、`backend/asset_core/src/db/path_codec*`、`backend/asset_core/src/db/path_convergence.rs` 及桌面运行期挂载注册文件。
    - 桌面主入口与原生窗口配置：`desktop/src/main.rs`、`desktop/src/bin/**`、`desktop/tauri.conf.json`、`desktop/tauri.windows.conf.json`、`desktop/capabilities/**`。
    - 前端窗口标题栏/原生标题桥：`frontend/src/layouts/app/WindowTitleBar*`、`frontend/src/components/ui/NativeTitleBridge*`、`frontend/src/services/windowChrome.ts`、`frontend/src/services/appWindowIcon*`。
    - 工作区构建与工具链配置：`Cargo.toml`、`Cargo.lock`、`rust-toolchain.toml`、`deny.toml`、`.config/**`、`workspace-hack/**`、`package.json`、`pnpm-lock.yaml`、`pnpm-workspace.yaml`。
    - 对话适配器与四层插件源码：`builtin-assets/adapters/{cleaning,wrappers,drivers}/**` 以及 `scripts/conversation-adapter-*`、`scripts/*-conversation-adapter*`、`scripts/*-t3code-host*`、`scripts/conversation-payload-policy*` 等适配器校验/构建脚本。
    - `run_windows` 是主 CI Windows 任务的唯一开关；主 `windows` 任务同时执行 Node 侧对话适配器校验与测试套件 `pnpm conversation-adapters:check && pnpm conversation-adapters:test`（Node 套件不受 nextest 测试组调度），而 Rust 测试仍沿用 `.config/nextest.toml` 中 `windows-process-heavy` 测试组的并发限流，消除此前只在 Linux 覆盖适配器套件的盲区。
- **按需云端 Windows 验证与发布预检**：`.github/workflows/windows-on-demand.yml` 仅支持 `workflow_dispatch` 手工触发，输入 `target_crate`（后端 crate 名，如 `asset_core`）、`test_filter`（nextest `-E` 过滤表达式）、`run_conversation_adapters` 与 `build_preview`；`build_preview=true` 时构建并上传未签名便携预览包 `assetiweave-windows-portable-preview.zip`（`actions/upload-artifact`，不依赖发布签名私钥、不写入 Release），用于 Windows 真机验收自绘标题栏、拖拽与窗口缩放。发布流水线 `.github/workflows/release.yml` 由 `v*` 标签触发，支持稳定版与合法预发布标签（如 `v0.7.0-rc.1`，预发布发布不抢占 `latest`），并在 Windows / macOS / Linux 真实打包产物上执行 PE GUI 子系统断言与 `--startup-self-check` 冷启动冒烟；并行 `cli-binaries` 任务构建 5 平台独立原子化 `aiwc`（Linux x64/arm64 零 GUI apt 依赖并通过 `ldd` + `env -u DISPLAY -u WAYLAND_DISPLAY` 无头冒烟），汇总发布 `cli-manifest.json`、`SHA256SUMS.txt` 与一键安装脚本 `scripts/install-aiwc.{sh,ps1}`（ADR-0032）。
- **工作区依赖统一与特性收敛（`[workspace.dependencies]` + workspace-hack）**：根 `Cargo.toml` 的 `[workspace.dependencies]` 是跨 crate 共享第三方依赖（34 项，含 `tar`，以及 `sqlx` / `reqwest` / `zip` 在根关闭默认特性）的唯一版本声明源，各成员统一以 `{ workspace = true }` 继承并仅按需显式声明 `features`；禁止在成员 `Cargo.toml` 中另写共享依赖版本。第三方依赖特性并集由 `cargo-hakari >= 0.9.22`（`dep-format-version = "4"`）维护 `workspace-hack/` 内部 crate 与 `.config/hakari.toml`，覆盖 Linux x86_64、macOS x86_64/aarch64 与 Windows x86_64，并通过 `[traversal-excludes] workspace-members = ["assetiweave"]` 显式排除桌面壳（同时 `asset_service` 通过默认 `desktop-slices` feature 隔离 `brand_icons` / `web_bridge`），防止桌面 GUI 依赖反向污染 `cli` 与纯后端。新增或调整依赖、工作区成员后运行 `cargo hakari generate` 与 `cargo hakari manage-deps --yes`，提交生成的 `workspace-hack/Cargo.toml` 及各成员 `Cargo.toml` 的依赖接线；**严禁手工编辑 `### BEGIN HAKARI SECTION` 与 `### END HAKARI SECTION` 之间的生成内容**。使用 `pnpm workspace-hack:check`（执行 `cargo hakari generate --diff`、`manage-deps --dry-run` 与 `verify`）防止漂移；修改 `Cargo.toml` / `Cargo.lock` 等工作区构建输入时 `verify:changed` 会纳入该检查，CI Rust 任务安装 `cargo-hakari` 并执行同一检查。
  - **最终集成与全量兜底**：子工作树与常规开发循环**禁止**无条件运行全工作区重型检查或未过滤的 `-p asset_core`（`.claude/settings.json` 中的 `scripts/verify-hook.mjs` 默认拦截纯前端改动下的 Cargo 命令、未带放行变量的全工作区检查，以及单域改动下不带 `-E` / 位置过滤器的 `cargo test|nextest run -p asset_core`）；仅在最终集成收口或跨仓全量验证时显式携带 `ASSETIWEAVE_ALLOW_FULL_CHECK=1` 放行。
  - **Rust 集成测试入口白名单（防反弹守卫）**：全仓顶层集成测试二进制已物理收口为 `backend/asset_core/tests/integration_tests.rs`、`backend/asset_service/tests/{integration_tests.rs,providers_live_verify.rs}`、`backend/cli/tests/cli_tests.rs`、`backend/conversations/tests/integration_tests.rs`、`backend/agent_providers/tests/real_host_probe.rs`（由 `scripts/check-rust-integration-entries.mjs` 纳入 `pnpm guards:test` 强校验）。新增集成测试必须下沉为对应聚合套件的子模块，严禁在 `tests/` 根目录新增散落入口。
- **Worktree 本地 Runner 与多树隔离规范**：
  - 统一使用 `pnpm worktree:create <name>`、`pnpm worktree:acquire`（固定池化复用）、`pnpm worktree:release <name>`、`pnpm worktree:clean`（`--remove` 彻底移除，默认重置跟踪态并保留热缓存）与 `pnpm worktree:list`，工作树统一位于 `.worktrees/`。
  - 本地忽略文件复制由 `.worktree-copy.json` 声明；锁文件一致时通过写时复制秒级克隆 `node_modules`，不一致或不支持时自动降级为 `pnpm install --frozen-lockfile --offline`。**严禁**复制主树 `target/` 或 `.cargo-target/` 编译产物。
  - 每棵工作树自动分配独立的 `.worktree-state/` 与 `.worktree-env.{sh,json}`（导出 `ASSETIWEAVE_HOME`、`ASSETIWEAVE_DB_PATH`、`ASSETIWEAVE_LOG_DIR`、`ASSETIWEAVE_MEMORY_ROOT`、`CARGO_TARGET_DIR`），并发测试前应先 `source <worktree>/.worktree-env.sh` 以彻底隔离 SQLite 状态。
- **常用命令**：
  - 同源变更验证与工作树：`pnpm verify:changed`、`pnpm verify:impact`、`pnpm worktree:create` / `acquire` / `release` / `clean` / `list`。
  - 前端开发/校验：`pnpm dev`（纯前端预览，1420 端口）、`pnpm typecheck && pnpm test && pnpm build`。
  - 桌面端联调：`pnpm tauri:dev`（`pretauri:dev` 仅生成必要资源，不再递归扫描构建产物目录；预算与发布产物门禁仍通过 `pnpm artifacts:check` / `pnpm artifacts:guard` 显式执行）。
  - Rust 校验：`pnpm rust:fmt && pnpm rust:clippy && pnpm rust:test`（`pnpm rust:test` 经 `scripts/rust-test-entry.mjs` 路由：本地无参数时自动按变更域+耦合域运行 `--profile local` + `nextest -E`，无 Rust 改动时跳过；CI / `ASSETIWEAVE_ALLOW_FULL_CHECK=1` / `--full` 运行全工作区；显式全量命令为 `pnpm rust:test:full`。nextest 并行运行，禁止再用 `--test-threads=1` 串行压制）。
  - Rust 依赖门禁：`pnpm rust:deny`（cargo-deny advisories/bans）。
  - 工作区特性统一校验：`pnpm workspace-hack:check`（需 `cargo-hakari >= 0.9.22`；自测 `pnpm workspace-hack:test`）。
  - 前端无用代码门禁：`pnpm knip`。
  - 守卫自测：`pnpm guards:test`（包含应用图标、行限、插件架构、零租户、零 `conversation_sources`、便携 `stream_id`、SQL 表归属、工作区依赖全量 DAG 与 dev-dep 环检测、`BEGIN IMMEDIATE`、`*_tx` 契约、Crate 导出边界 / `prelude.rs` 棘轮 / 纵切 crate 禁四层目录、`asset_service` 禁纯透传 delegates、Rust 单元测试分离/镜像命名与 `tests.rs` 棘轮、集成测试入口白名单、跨平台静态守卫、PE 子系统校验与发布审计、workspace-hack 特性防漂移单测、守卫接线与死白名单自测及验证脚本自测）与 `pnpm check:boundaries`（模块边界/纯内核根布局/动态发现全后端 crate 运行时桥零容忍/禁 `AppRuntime` 别名）；`pnpm test:boundaries` 覆盖边界与根布局自测。旧四层词法守卫（`check-backend-layer-dependencies` / `report-backend-legacy-modules`）已退役。
  - CLI 校验与本地安装：`cargo test -p cli`（或 `pnpm cli:test`）；`pnpm cli:install` 默认按 `--release` 构建并安装单二进制 `aiwc`（不再打包已退役的 `assetiweave-engine` 或 `.cmd` shim；开发快轨使用 `CARGO_PROFILE=debug pnpm cli:install`）。
  - E2E 验证：`pnpm cli:test:e2e`。
  - Adapter 校验与真机验收：`pnpm conversation-adapters:check && pnpm conversation-adapters:test`（离线）；`pnpm conversation-adapters:verify-live`（真机开发态升级 `aiwc conversation adapter upgrade --developer`、增量同步并核验当前会话 T3 信息，支持 `-- --adapter <id>` / `-- --dry-run`）。
- **环境基线**：Node 22, pnpm 10, Rust 1.96.0+（Go 仅为历史归档代码保留，不计入日常编译与构建依赖）。

## 4. 架构规范与开发模式 (Engineering Patterns)

- **代码与设计规范**：
  - TypeScript 采用 2 空格、分号、双引号；组件/类型使用 `PascalCase`，函数/变量/hooks 使用 `camelCase`（hook 加 `use` 前缀）。
  - Rust 遵守 `rustfmt`。
  - **组件分层架构与引入**：严格遵守 Foundation (`components/foundation/` 与 `components/ui/`) -> Common (`components/common/`) -> Domain (`components/{domain}/`) 三层架构。业务层严禁手写裸 HTML 按钮、输入框与自定义遮罩弹窗。
  - **设计系统与视觉规范 (AssetIWeave UI)**：
    - 统一采用温润象牙/暗色玻璃拟态、微光辉与内阴影高光（Theme Tokens & Recipes）。严禁硬编码原始 Hex/RGB/HSL 色值或使用 Tailwind 默认调色盘类名。
    - **圆角标尺**：坚决杜绝方角硬边。卡片与面板使用 `rounded-xl`/`rounded-2xl`，按钮与工具栏使用 `rounded-xl`/`rounded-2xl`，徽章与分段切换器强制使用胶囊 `rounded-full`。严禁在控件上使用 `rounded-sm`/`rounded-md`。
    - **分段切换与标签栏**：一律使用 `PillTabs` (`components/common/PillTabs`) 或 `ui-pill-tab` 规范，享受流体滑动的 `ui-pill-indicator` 与温润微光；严禁对 Tab 激活项误用按钮级突兀渐变 (`theme-primary-gradient`)。
    - **弹窗与底栏**：弹窗必须使用 `DialogFrame`；底栏按钮默认保持标准 `h-10` 饱满高度（主按钮 `variant="default"`，次按钮 `variant="outline"`），严禁缩减为干瘪的小方块。
  - 参考 Cockpit-tools、VS Code、Finder 的高密度工作区设计（侧边栏、工具栏、可调列宽、操作预览同屏呈现），避免多级弹窗阻断操作。
- **Rust 测试代码组织与业务文件瘦身规范（测试拆分是主线）**：
  - **测试拆分是主线**：新增 unit test 严禁内联写入业务实现文件，必须默认与业务实现分离到同级独立文件（如 `session.rs` 对应 `session_tests.rs`）。
  - **标准挂载模式**：业务文件末尾仅保留模块声明：
    ```rust
    #[cfg(test)]
    #[path = "<filename>_tests.rs"]
    mod tests;
    ```
    `tests` 保持作为原模块直接子模块，使用 `use super::*;` 访问私有项；严禁为了测试拆分而人为扩大业务 API 可见性（不要把原本 private 改成 `pub`）。
  - **命名与结构镜像**：普通文件 `xxx.rs` 对应 `xxx_tests.rs`；目录模块 `dir/mod.rs` 对应 `dir/<dir>_tests.rs`。测试辅助代码（fixtures/mocks/builders）如仅本模块使用放对应 `*_tests.rs`，多处复用抽到 `test_support`。
  - **文件规模红线**：单个业务实现文件（不计测试代码）宜控制在 **500~1000 行** 的区间内。**500 行是关注线**，越过它不算违规，但应在评审中说明理由并优先评估拆分；**1000 行是硬上限**，越过必须拆出新的子业务模块，严禁以剥离测试为借口继续在原文件膨胀业务代码。
  - **演进策略（童子军规则）**：存量轻量小文件（< 500 行）无需全库机械刷库；但在功能迭代被实质修改、测试继续增长或接近规模红线时，必须顺带将其测试迁移至同级独立 `*_tests.rs`。
- **长耗时功能与后台流水线规范 (ADR-0017 红线)**：
  - **>1s 强制流水线化**：凡涉及目录扫描、文件哈希、Git/网络拉取、大批量数据迁移、批量软链接建立或 AI 推理等长耗时操作（预期 >1s），严禁直接在同步请求或裸 async 中阻塞执行，必须通过 `AppService::spawn_pipeline_task` 纳管为后台流水线任务。
  - **严禁单阶段黑盒与字符串漂移**：任务必须前置声明至少 2 个阶段的 `PipelineDescriptor`；阶段标识必须使用 `stages::*` 编译期常量，禁止手写裸字符串；阶段生命周期必须使用 `let mut stage = cx.enter_stage(...)` RAII 守卫，严禁手动维护孤立状态。
  - **严禁无理由逃逸**：`TaskContext::untracked()` 仅限 `#[cfg(test)]`；生产环境中内部无状态任务必须显式使用 `TaskContext::detached(reason)`。
  - **严禁私造事件轨道**：严禁定义 `*-task-updated` 私有事件，统一发射 `task-updated`（附带 `TaskChangeClass { Structural, Cosmetic }` 信封），高频数值帧 150ms 节流，结构帧即刻保序冲刷。
  - **跨进程状态同步只走 `state_revisions` + `state-invalidated`（ADR-0025 / ADR-0027 / ADR-0031）**：六个存储域（`conversations` / `adapters` / `accounts` / `skills` / `settings` / `orchestration`）的写事务必须在**同一事务内**自增 `state_revisions`，内部表（`tasks`、`domain_event_outbox`、`domain_event_consumer_offsets`）写入永不递增。桌面宿主用「唯一独立只读连接 + `PRAGMA data_version` 门铃 + 窗口获焦即时比对」发现变化，只发一条聚合事件 `state-invalidated { domains }`。**严禁**把 UI 刷新信号写入 `domain_event_outbox`，**严禁**为状态刷新新开任何 `*-task-updated` 轨道。前端由唯一的 `StateInvalidationBridge` 消费，域 → QueryKey 映射只允许维护在 `frontend/src/app/query/stateDomains.ts`，并只失效事件列出的域（禁止无参全量刷新）。
  - **大产物轻量引用**：`snapshot.result` 仅允许存放状态摘要或文件路径/行 ID 引用，严禁回传数百 KB 以上的大列表。
  - **黄金参考样板**：以 `ADR-0017` 与 `scan_sources` 实现为全仓标准实现样板。
  - 前端必须通过统一 `TaskCenterProvider` 管理任务状态，结合事件订阅与轮询兜底，领域模块通过 `taskInvalidationRegistry` 自主注册缓存失效。
  - 批量操作必须在前端完成去重，共享数据一次性装载，完成时触发单次聚合刷新。任务进行中仅禁用冲突操作，保留无关浏览与查看能力。
- **Adapter 迭代与 `aiwc` 契约同步约束**：
  - **对话适配器内嵌 JS 架构与 AI 零构建闭环（ADR-0030）**：运行时由 Rust 进程内嵌 `rquickjs`（QuickJS-NG）直接执行，零外部 Node / `sqlite3` CLI 依赖，按 `host`（Rust 注入）+ `builtin-assets/adapters/{cleaning,wrappers,drivers}/` 四层单向依赖组织。AI 与本地开发闭环统一走 `aiwc conversation adapter scaffold`（生成最小驱动/外壳脚手架）-> `aiwc conversation adapter test`（同一内嵌 JS 引擎自检与契约校验）-> `aiwc conversation adapter upgrade`（两阶段预检与信任晋升）；修改 `builtin-assets/adapters/` 下任意适配器或 `cleaning/` 脚本，离线检查通过不等于验收完成，必须执行 `pnpm conversation-adapters:verify-live`（开发态 `adapter upgrade --developer`、增量同步及当前会话 T3 信息核验），并在交付中给出核验摘要。
  - **`aiwc` 变更必须同步 `package.json` 流程与内置 Skill**：凡修改 `backend/cli/` 变更 `aiwc` 子命令、参数或 JSON 输出契约（尤其是 `conversation` / `memory` 相关命令），必须同步检查并更新 `package.json` 绑定的验证脚本（含 `scripts/verify-adapter-live.mjs`）及 `builtin-assets/skills/` 对应内置 Skill，并重新跑通相关验证。
- **提交规范**：
  - 采用 Conventional Commits（如 `feat: add source filter` 或 `fix: refresh mount state`），保持原子提交。禁止提交临时日志、秘密凭证与编译产物。

## 4.1 规则与强制门禁对照表 (Rule Enforcement Table)

| 规则 | 强制执行器 | 层级 |
| --- | --- | --- |
| 工作区单向 DAG、全 crate 登记、保留名、重依赖独占、零 dev-dep 环与禁止 `allowedWorkspaceDeps ∩ forbiddenDirectDeps` 自矛盾 | `Cargo` + `deny.toml` + `scripts/check-workspace-dep-policy.mjs` (`guards:test` / CI) | Architecture + Lint/CI |
| `asset_core` 8 目录纯内核布局与禁 `backend` 别名 | `scripts/check-backend-root-layout.mjs` (`check:boundaries`) | Architecture + Lint |
| 8 个纵切 crate 默认私有 + 精选 `pub use`、`asset_service` 11 命名空间、禁根部 `pub use *`、禁回流 `AppRuntime`、`LEGACY_PRELUDE_ALLOWLIST = []` | `scripts/check-crate-export-policy.mjs` + `scripts/check-module-boundaries.sh` (`guards:test`) | Architecture + Lint |
| 纵切 crate 禁重建 `domain/`/`store/`/`infra/`/`service/` 四层横切目录（`service.rs` 等单文件合法，`no-horizontal-layer-dirs`） | `scripts/check-crate-export-policy.mjs` (`guards:test`) | Architecture + Lint |
| `asset_service` 禁纯透传 delegates（仅保留跨切片编排与授权 AI 委派，delegates 生产行数预算 ≤400） | `scripts/check-asset-service-delegates.mjs` (`guards:test`) | Architecture + Lint |
| Rust 未镜像 `tests.rs` 棘轮锁零（`LEGACY_UNMIRRORED_TESTS_RS_ALLOWLIST = []`）与单元测试分离 | `scripts/check-rust-test-organization.mjs` (`guards:test`) | Lint/CI |
| 根 `[workspace.dependencies]` 统一钉版（含跨 ≥2 crate 共享第三方依赖自动校验）、`cli -> asset_service` `default-features = false` / 禁 `desktop-slices` 约束与 `.config/hakari.toml` 强排除 `assetiweave`（ADR-0032） | `Cargo.toml` + `scripts/check-workspace-hack.mjs` (`workspace-hack:check`) + `scripts/check-workspace-dep-policy.mjs` (`guards:test` / CI) | Architecture + Lint/CI |
| SQLite 写事务强制 `BEGIN IMMEDIATE`（禁裸 `.begin()`） | `clippy.toml` (`disallowed-methods`) + `scripts/check-no-raw-pool-begin.mjs` (`rust:clippy` / `guards:test`) | Lint/CI |
| ADR-0025 / ADR-0029 §4：`bump_state_revision_sqlx` 仅接收 `&mut sqlx::Transaction<'_, sqlx::Sqlite>`；裸 `*_tx` 统一 `&mut sqlx::SqliteConnection` 且禁内置 bump | **Rust 类型系统** + `scripts/check-tx-contract.mjs` (`cargo check` / `guards:test`) | Type + Lint |
| SQL 跨切片写隔离与废弃只读表禁写 | `scripts/check-sql-table-ownership.mjs` + `scripts/table-ownership.json` (`guards:test`) | Lint/CI |
| 零多租户残留（ADR-0027，含 `backend` 切片零 `*_for_tenant`/`with_tenant_id`） | `scripts/check-no-tenants.mjs` (`guards:test`) | Lint/CI |
| 零 `conversation_sources` 残留（#351）与便携 `stream_id`（#492） | `scripts/check-no-conversation-sources.mjs` + `scripts/check-portable-stream-ids.mjs` (`guards:test`) | Lint/CI |
| ADR-0017 禁生产 `TaskContext::untracked()` 与私有 `*-task-updated` 通道棘轮 | `#[cfg(test)]` 编译期隐藏 + `scripts/check-private-task-events.mjs` (`check:boundaries`) | Type/Compile + Lint |
| 禁后端同步运行时桥（`block_on`/`run_sync`/`Runtime`）与 Tauri 绕过 `AppService` | `clippy.toml` + `scripts/check-module-boundaries.sh`（动态发现全 `backend/*/src`） | Lint/CI |
| 插件禁阻塞 HTTP、禁编译期嵌入插件资产（`cleaning/` 兜底除外）、四层单向依赖与零 `node:*`/`child_process`/`sqlite3`/`createRequire`/`process.env`、唯一真相源（零 `generatedCopies`/重复大文件）、1000 行硬上限与禁纯透传薄壳、跨驱动重复顶层 helper 只减不增棘轮、驱动禁横切分层目录（`no-driver-horizontal-layer-dirs`）、`cleaning/passes/` 禁数字前缀与互导（`cleaning-pass-hygiene`）、禁无界缓冲（`no-unbounded-adapter-buffering`：禁 `decompressZstd`/`readText().split`/大正文表 `queryAll`）、ADE 归属（`kind:"wrapper"` 必含非空 `wraps`、禁非 wrapper 注册 `t3code`）与受控渲染器红线、禁旧 CDP 抓取、守卫 scope 防死路径 | `scripts/check-plugin-architecture-guards.mjs` + `scripts/conversation-adapter-packages.mjs` (`guards:test` / `conversation-adapters:check` / CI) | Architecture + Lint/CI |
| 适配器 `.mjs` 全量 V8 ESM 语法（单进程 `vm.SourceTextModule`）、相对导入文件存在性与 `cleaning/pipeline.mjs` `validatePipelineOrder` 校验 | `scripts/conversation-adapter-packages.mjs` (`conversation-adapters:check` / CI) | Lint/CI |
| 内嵌 JS `Cargo.toml` dev-profile 安全（`rquickjs-sys`/`rquickjs-core`/`zstd-sys` `opt-level >= 2`，禁 `[profile.dev.package."*"] debug = false`）与 `rquickjs` `Persistent`→`Context`→`Runtime` Drop 顺序 | `scripts/check-plugin-architecture-guards.mjs` (`guards:test` / CI) | Lint/CI |
| SQLite 迁移 `json_object(..., json(*_json))` 字段与 Rust `*_meta_json` 兼容反序列化（禁裸 `Option<String>`） | `scripts/check-migration-json-deserializers.mjs` (`guards:test` / CI) | Lint/CI |
| 跨平台防退化（Windows GUI 子系统、禁裸脚本执行、`.sh`/`.ps1`/`.nsh` 等受保护文本 LF 行尾、`scripts/*.sh` bash 3.2 可移植性与 `bash -n` 语法、双端窗口配置与 NSIS 钩子校验、CLI 分发脚本 PR Windows 快轨路由） | `scripts/check-cross-platform-guards.mjs` + `scripts/pe-subsystem.mjs` + `scripts/change-impact.mjs` + `scripts/release-audit.js` (`guards:test` / CI) | Lint/CI |
| 文件规模上限（≤1000 行）、Rust 单元测试分离/镜像命名与集成入口白名单 | `scripts/check-backend-line-limits.mjs` + `scripts/check-frontend-line-limits.mjs` + `scripts/check-rust-test-organization.mjs` + `scripts/check-rust-integration-entries.mjs` (`guards:test`) | Lint/CI |
| 测试宿主机 `$HOME` 写前熔断 | `asset_core::runtime::config::ensure_test_filesystem_mutation_isolated` + `scripts/check-host-fs-mutation-guard.mjs` (`guards:test`) | Runtime Guard + Lint/CI |
| 前端禁绕过 `services/` 调 Tauri、禁裸截断类、禁新增原生 `title=`、禁新增 `rounded-sm`/`rounded-md`、禁硬编码色值/Tailwind 调色盘、强制 `WorkspacePageShell` | `eslint.config.mjs`（含 `assetiweave/no-hard-corners`）+ `frontend/src/architectureBoundaries.test.ts` + `frontend/src/theme/themeGuard.test.ts` | Lint + Test |
| 守卫自完备（新增 `scripts/check-*.mjs` 必接线、静态白名单路径必存在） | `scripts/ci-workflow-consistency.test.mjs` (`guards:test`) | Test/CI |
| `backend/skills/src/ports.rs` 与 `backend/conversations/src/{records,storage}/` 异步路径规范化禁 inline `fs::canonicalize` / `resolve_real_path_lossy` / `resolve_skill_invocation`（须先去重并放入 `spawn_blocking`；不含 `tokio::fs::canonicalize`） | `#[cfg(test)]`（`resolve_skill_invocation`）+ `scripts/check-no-async-blocking-fs.mjs` (`guards:test`) | Type/Compile + Lint/CI |
| 应用图标统一走图标中心（`<AppBrandBadge>` 禁 `resolveAppIdentity` + `<Badge>` 拼字，且 `AppShortcutIcon` 必接入 `useBrandIconRegistry`） | `frontend/src/architectureBoundaries.test.ts` | Test/CI |
| `WorkspacePageShell` 页面复用 `DataToolbar`（禁列内嵌搜索、禁 `<WorkspaceToolbarSlot>` 内放置 `<PageMetrics>`）与 `<ResizableColumns>`（禁手写 `grid-cols-[minmax(\d+px,`） | `frontend/src/architectureBoundaries.test.ts` | Test/CI |
| 查询驱动页面与 `*View` / `*Workspace` 子工作区必含 `*Skeleton` / `ConversationLoadingState`（ADR-0010，白名单锁零） | `frontend/src/architectureBoundaries.test.ts` | Test/CI |
| 全仓 `theme-*` 颜色类名必在 `frontend/tailwind.config.ts` 声明（远期 `chat`/`team` Mock 壳暂豁免） | `frontend/src/architectureBoundaries.test.ts` | Test/CI |
| 后台任务静默提交（禁 `*StartedToast`、`await start*` 后 `notify.success` 与后台提交成功文案，白名单锁零） | `frontend/src/architectureBoundaries.test.ts` | Test/CI |
| `/conversations/*`、`/memory/*`、`/ai-providers/*`、`/ai-capabilities/bindings`、`/skills/*` 路由必配 `loader` 非阻塞预取与具名稳定组件 | `frontend/src/architectureBoundaries.test.ts` | Test/CI |
| `aiwc` 能力工具白名单、只读边界与 `builtin-assets/skills/*/SKILL.md` 命令契约同源 | `backend/cli/src/commands/ai_tests.rs` (`cargo test -p cli` / CI) | Test/CI |
| CLI 启动访问路由 100% 叶子覆盖、禁父级通配符与 `STATIC` 命令零 DB 校验 | `backend/cli/src/commands/startup_tests.rs` + `readonly_startup_cli_tests.rs` (`cargo test -p cli` / CI) | Type + Test/CI |
| 改动 `backend/cli/` 时本地 `verify:changed` / `rust:test` 自动切换 `--profile default`（防止 `local` profile 静默跳过 `cli_tests` 集成测试，显式误传 `--profile local -p cli` 输出告警） | `scripts/verify-changed.mjs` + `scripts/rust-test-entry.mjs` (`rust-test-entry.test.mjs` / `guards:test`) | Test/CI |
| Tauri-only 免除清单单一真相源与 Surface Matrix 同步 | `scripts/surface-matrix-exemptions.txt` + `transport_tests.rs` + `pnpm check:surface-matrix` (`guards:test` / CI) | Architecture + Test/CI |
| `BackendSettings` ↔ `frontend/src/store/settings/settingsSchema.ts` 跨栈字段保真 | `frontend/src/store/settings/settingsSchema.test.ts` (`pnpm test` / CI) | Test/CI |
| >1s 长任务流水线化粒度、其余 UI 交互体验细节、Adapter 真机 `verify-live` 验收、PR 拆分粒度 | 无全自动拦截 | Judgment / Code Review |

> **新建工作台页面复用清单**：页面结构只允许二选一——① 网页流式总览（参考 `UsageDashboardPage`）或 ② `WorkspacePageShell` + `PageHeader(icon, titleAction, actions=<PageMetrics />)` + 单条 `DataToolbar` + `ResizableColumns`/`ColumnPanel`（参考 `ConversationsPage` / `MemoryPage` / `SkillInvocationsPage`）；查询态必配 Skeleton，长列表必用 `RenderActivityProvider` + `VirtualizedCollection` + 分页，应用图标统一 `<AppBrandBadge>`，后台任务提交静默无成功 Toast，并在 `routeTree.tsx` 配齐 `loader` 预取。

## 5. 事实源与文档规范 (Source of Truth)

- **权威性优先级**：代码与测试事实（代码、测试、CLI `--help`） > 规划事实（GitHub Issues、Agent Briefs） > 术语字典（`CONTEXT.md`） > 架构决策（`agent-docs/adr/`） > 用户文档（`docs/`）。
- **目录隔离**：
  - `docs/`：存放用户手册与可长期沉淀的系统知识。
  - `agent-docs/`：存放 Agent 治理规范（`governance/`）、架构决策（`adr/`）、专项实施计划与工作过程材料（`feature-plans/`）。
- 保持单一事实源，避免多处维护副本；产出设计若与已有 ADR 冲突，必须显式说明理由。

## 6. Agent 治理与专项路由 (Governance & Agent Skills)

### 问题追踪器 (Issue Tracker)

问题与规格均通过本仓库的 GitHub Issues 跟踪管理。详见 `agent-docs/governance/issue-tracker.md`。

### 分诊标签 (Triage Labels)

使用标准五个分诊状态角色（`needs-triage`, `needs-info`, `ready-for-agent`, `ready-for-human`, `wontfix`）。详见 `agent-docs/governance/triage-labels.md`。

### 领域文档 (Domain Docs)

本仓库采用单上下文文档布局。详见 `agent-docs/governance/domain.md`。

### 前端设计系统 (Frontend Design System)

前端界面统一采用 AssetIWeave UI 设计体系与组件三层架构，以“对话记录”与“Skill 目录总览”为黄金参考系。详见 `agent-docs/governance/frontend-design-system.md`。

### 测试与验证治理 (Testing & Verification Governance)

本地开发验证范围、Rust 业务域与耦合表、宿主机 `$HOME` 测试写前熔断，以及对外部上游 Skill（`to-spec` / `implement` / `tdd`）的零侵入语义映射（不修改上游 Skill 仓库），详见 `agent-docs/governance/testing.md`。

### 活跃专项执行路由 (Active Feature Routers)

- **新规格与进行中工单**：统一以 GitHub Issues 为准（`gh issue list --state open`），不再在 `agent-docs/feature-plans/` 长期堆积已留档 Spec。
