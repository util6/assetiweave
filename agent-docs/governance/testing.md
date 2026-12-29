# 测试与验证治理 (Testing & Verification Governance)

本仓库以 `scripts/change-impact.mjs` 与 `pnpm verify:changed` 作为**单一变更验证入口**，本地开发与子工作树默认只运行**受影响业务域及其显式耦合域**的测试，全仓回归交由 CI 或显式全量入口执行。

## 1. 对外部上游 Skill（`to-spec` / `implement` / `tdd`）的零侵入语义映射

为保证可随时 `git pull` 上游工作流 Skill（如 Mattpocock skills）而不产生分叉冲突，本仓库不修改任何上游 Skill 文件，而是通过本规范定义本仓语境下的唯一映射：

- **`to-spec` 的 `## Testing Decisions`**：除了说明外部行为接缝与既有参考测试外，还应写明受影响的 Rust/前端业务域、需要联动回归的耦合域，以及本地验证命令（默认 `pnpm verify:changed`）。
- **`implement` 的收尾测试（“run the full test suite once at the end”）**：在本仓库语境下明确映射为 **`pnpm verify:changed`**（本地只验证变更域 + 显式耦合域）；真正的全工作区回归由 CI 或显式 `pnpm verify:changed --full` / `ASSETIWEAVE_ALLOW_FULL_CHECK=1 pnpm rust:test:full` 承担。
- **`tdd` 循环**：单次红绿循环直接运行对应单测模块或 `-E '<filter>'`；需要确认影响面与过滤表达式时，先跑 `pnpm verify:impact`。

## 2. Rust 业务域与耦合回归表

唯一维护点位于 `scripts/change-impact.mjs`（`RUST_DOMAINS` / `RUST_DOMAIN_COUPLING` / `classifyRustDomain`）：

| 业务域 | 覆盖范围 | 显式耦合回归域 |
| --- | --- | --- |
| `skills` | `backend/skills/`（能力纵切 `catalog/`、`mounting/`、`defaults/`、`scanner/` 及根级 `service.rs`）、CLI `skill/source/profile/mount_state`、desktop `catalog/mounting`、`builtin-assets/{skills,targets}/` | `skills` |
| `conversations` | `backend/conversations/`（能力纵切 `model/`、`storage/`、`sync/`、`records/`、`pricing/`、`search/`、`adapters/`、`maintenance/`、`translation/` 及根级 `service.rs`）、`backend/conversation_search/`（独立 Tantivy 检索纵切）、`backend/asset_service/tests/integration_tests/conversation_*`、CLI `conversation/adapter_*`、desktop `conversations`、`builtin-assets/adapters/` | `conversations`, `memory` |
| `memory` | `backend/memory/`（能力纵切 `model/`、`storage/`、`recent/`、`recall/`、`workflows/` 及根级 `service.rs`）、`backend/asset_service/tests/integration_tests/adversarial_memory_*`、CLI `memory`、desktop `memory` | `memory` |
| `accounts` | `backend/accounts/`、CLI `account/provider`、desktop `accounts/providers` | `accounts`, `agents` |
| `agents` | `backend/asset_service/src/agents/`、`backend/agent_engine/`、`backend/agent_providers/`、`backend/ai_orchestration/`、CLI `ai/policy_gate/startup`、desktop `agents` | `agents`, `memory` |
| `shared` | `backend/asset_core/`（`contracts/`、`db/`、`runtime/`、`tasks/`、`events/`、`extensions/`、`host/`、`maintenance/`、`migrations/`）及未映射路径 | fail-open：升级为受影响 crate 全量 |

## 3. 本地命令语义收口与防逃逸

- **`pnpm verify:changed`**：本地默认启用 `--profile local` + 领域耦合 `nextest -E` 过滤表达式；命中 `shared`、`--full` 或 `CI=true` 时自动升级为完整 crate / workspace。
- **`pnpm rust:test`**：经由 `scripts/rust-test-entry.mjs` 路由：
  - 在 `CI=true`、`ASSETIWEAVE_ALLOW_FULL_CHECK=1` 或 `--full` 下执行 `cargo nextest run --workspace`（兼容 CI 既有行为）。
  - 传入显式 `-p` / `-E` 时原样透传。
  - 本地裸跑 `pnpm rust:test` 时自动按变更影响路由到 `--profile local` + 领域 `nextest -E`（无 Rust 改动时跳过）。
- **`pnpm rust:test:full`**：显式全工作区测试命令，仅在最终集成收口或用户明确要求时使用（配合 `ASSETIWEAVE_ALLOW_FULL_CHECK=1`）。
- **`scripts/verify-hook.mjs`**：在支持 `PreToolUse` 的宿主中，除拦截 `--workspace` 与纯前端改动下的 Cargo 命令外，还会在单域改动时拦截未带 `-E` / 位置过滤器的裸 `cargo test|nextest run -p asset_core`，并提示对应的 `nextest -E` 表达式。

## 4. 测试宿主机隔离红线

任何 Rust 单元测试与集成测试**严禁**对真实宿主机 `$HOME`（`temp_dir` 与 Unix `/tmp` 之外，含 `~/.workbuddy/skills`、`~/.codebuddy/skills`、`~/.gemini/config/skills.json` 等）执行写入、覆盖或删除：

- `backend/asset_core/src/runtime/config.rs` 的 `ensure_test_filesystem_mutation_isolated` 已在测试进程下对所有软链接、挂载目标准备/清理、manifest/projection 写删边界实施写前熔断。
- 在 Windows 上，`std::env::temp_dir()` 位于 `%USERPROFILE%\AppData\Local\Temp` 之下，守卫会优先放行 `temp_dir` 内部路径。
- 测试若调用 `rehydrate_skills`、`reconcile_all_targets` 等会扫描启用目标的方法，必须在测试库中先禁用默认宿主机 `skill_mount_targets` 并清理默认 `skill_sources`，或把目标路径全部指向 `temp_dir`。

## 5. 适配器与老库升级隔离影子验收

- **老库升级与适配器全量影子重扫**：涉及 `builtin-assets/adapters/`、`cleaning/`、`wrappers/` 或 `backend/asset_core/migrations/` 的重大变更在合入 `main` 前，使用只读 SQLite 在线备份（`.backup()` + `PRAGMA integrity_check == ok`）将 `~/.assetiweave/app.db` 克隆至独立临时目录（隔离 `ASSETIWEAVE_HOME`、`ASSETIWEAVE_DB_PATH`、`ASSETIWEAVE_LOG_DIR`、`ASSETIWEAVE_MEMORY_ROOT`），再执行 `aiwc conversation adapter upgrade --developer`、全量重扫及桌面端人工验收，严禁直接污染生产目录。
- **本机代理环境与 `127.0.0.1` Mock 测试**：宿主机配置 HTTP 代理时，`plugin_manager::RegistryClient`、`ArtifactInstaller` 与 `aiwc update` 对回环地址自动绕过代理（`.no_proxy()`）；外部脚本/手动 HTTP 联调依赖本地 mock server 时建议携带 `NO_PROXY=127.0.0.1,localhost`。

## 6. 跨平台敏感路径与 Windows 快轨路由

`pull_request` 下仅命中以下跨平台敏感路径、对话适配器或独立 CLI 分发脚本时置 `run_windows=true`（`scripts/change-impact.mjs` 为唯一事实源）；纯前端（非窗口标题栏）、文档与普通后端 crate 改动跳过 Windows（普通后端收敛至主干合入后验证）；`push` 保留后端改动触发 Windows 的既有行为，未知/共享根配置 fail-open 全量：

- 桌面平台系统胶水：`desktop/src/adapters/platform*.rs`、`cli_tools*.rs`、`mod.rs`、`prompt_clipboard*.rs`、`desktop/src/state_invalidation/host*`。
- 挂载与部署实现：`backend/skills/**`、`backend/asset_core/src/host/**`、`backend/asset_core/src/db/path_codec*`、`backend/asset_core/src/db/path_convergence.rs` 及桌面运行期挂载注册文件。
- 桌面主入口与原生窗口配置：`desktop/src/main.rs`、`desktop/src/bin/**`、`desktop/tauri.conf.json`、`desktop/tauri.windows.conf.json`、`desktop/capabilities/**`、`desktop/windows/**`。
- 前端窗口标题栏/原生标题桥：`frontend/src/layouts/app/WindowTitleBar*`、`frontend/src/components/ui/NativeTitleBridge*`、`frontend/src/services/windowChrome.ts`、`frontend/src/services/appWindowIcon*`。
- 工作区构建与工具链配置：`Cargo.toml`、`Cargo.lock`、`rust-toolchain.toml`、`deny.toml`、`.config/**`、`workspace-hack/**`、`package.json`、`pnpm-lock.yaml`、`pnpm-workspace.yaml`。
- 对话适配器与四层插件源码：`builtin-assets/adapters/{cleaning,wrappers,drivers}/**` 以及 `scripts/conversation-adapter-*`、`scripts/*-conversation-adapter*`、`scripts/*-t3code-host*`、`scripts/conversation-payload-policy*` 等校验/构建脚本。
- 独立 CLI 分发与跨平台自更新：`backend/cli/src/service/self_update*`、`scripts/install-aiwc.{ps1,sh}`、`scripts/cli-manifest.mjs`。

主 CI 的 `windows` 任务以 `run_windows` 为唯一开关，同时执行 Node 侧 `pnpm conversation-adapters:check && pnpm conversation-adapters:test` 与 Rust nextest（`.config/nextest.toml` 中 `windows-process-heavy` 限流）。

## 7. 按需云端 Windows 验证与发布流水线细则

- **按需云端 Windows 验证**（`.github/workflows/windows-on-demand.yml`）：仅支持 `workflow_dispatch` 手工触发，输入 `target_crate`、`test_filter`、`run_conversation_adapters` 与 `build_preview`；`build_preview=true` 时构建并上传未签名便携预览包 `assetiweave-windows-portable-preview.zip`（不依赖发布签名私钥、不写入 Release），用于 Windows 真机验收自绘标题栏、拖拽与窗口缩放。
- **发布流水线**（`.github/workflows/release.yml`）：由 `v*` 标签触发，支持稳定版与合法预发布标签（预发布不抢占 `latest`），在 Windows / macOS / Linux 真实打包产物上执行 PE GUI 子系统断言与 `--startup-self-check` 冷启动冒烟；并行 `cli-binaries` 任务构建 5 平台独立原子化 `aiwc`（Linux x64/arm64 零 GUI apt 依赖并通过 `ldd` + `env -u DISPLAY -u WAYLAND_DISPLAY` 无头冒烟），汇总发布 `cli-manifest.json`、`SHA256SUMS.txt` 与一键安装脚本 `scripts/install-aiwc.{sh,ps1}`（ADR-0032）。

## 8. 工作区依赖统一与 `workspace-hack` 操作指引

- 根 `Cargo.toml` 的 `[workspace.dependencies]` 是跨 ≥2 个 crate 共享第三方依赖的唯一版本声明源（`sqlx` / `reqwest` / `zip` 在根关闭默认特性），成员统一 `{ workspace = true }` 并按需声明 `features`。
- `cargo-hakari >= 0.9.22`（`dep-format-version = "4"`）维护 `workspace-hack/` 与 `.config/hakari.toml`（覆盖 Linux x86_64、macOS x86_64/aarch64、Windows x86_64），并通过 `[traversal-excludes] workspace-members = ["assetiweave"]` 排除桌面壳；同时 `asset_service` 通过默认 `desktop-slices` feature 隔离 `brand_icons` / `web_bridge`，防止桌面 GUI 依赖污染 `cli` 与纯后端。
- 新增或调整依赖、工作区成员后运行 `cargo hakari generate && cargo hakari manage-deps --yes` 并提交变更；**严禁手工编辑 `### BEGIN HAKARI SECTION` 与 `### END HAKARI SECTION` 之间的生成内容**。
- 防漂移校验：`pnpm workspace-hack:check`（`generate --diff`、`manage-deps --dry-run`、`verify` 与 `hakari-excludes-desktop` 预检）；CI Rust 任务安装 `cargo-hakari` 并执行同一检查。

## 9. Worktree 本地 Runner 与多树隔离规范

- 统一使用 `pnpm worktree:create <name>`、`pnpm worktree:acquire`（池化复用）、`pnpm worktree:release <name>`、`pnpm worktree:clean`（`--remove` 彻底移除，默认重置跟踪态并保留热缓存）与 `pnpm worktree:list`，工作树统一位于 `.worktrees/`。
- 本地忽略文件复制由 `.worktree-copy.json` 声明；锁文件一致时写时复制克隆 `node_modules`，不一致或不支持时自动降级为 `pnpm install --frozen-lockfile --offline`。**严禁**复制主树 `target/` 或 `.cargo-target/` 编译产物。
- 每棵工作树自动分配独立的 `.worktree-state/` 与 `.worktree-env.{sh,json}`（导出 `ASSETIWEAVE_HOME`、`ASSETIWEAVE_DB_PATH`、`ASSETIWEAVE_LOG_DIR`、`ASSETIWEAVE_MEMORY_ROOT`、`CARGO_TARGET_DIR`），并发测试前执行 `source <worktree>/.worktree-env.sh`。

## 10. Rust 集成测试入口白名单

全仓顶层集成测试二进制已物理收口（由 `scripts/check-rust-integration-entries.mjs` 纳入 `pnpm guards:test` 强校验）：

- `backend/asset_core/tests/integration_tests.rs`
- `backend/asset_service/tests/{integration_tests.rs,providers_live_verify.rs}`
- `backend/cli/tests/cli_tests.rs`
- `backend/conversations/tests/integration_tests.rs`
- `backend/agent_providers/tests/real_host_probe.rs`

新增集成测试必须下沉为对应聚合套件的子模块，严禁在 `tests/` 根目录新增散落入口。
