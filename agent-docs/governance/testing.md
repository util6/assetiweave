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
- **本机代理环境与 `127.0.0.1` Mock 测试**：宿主机配置 HTTP 代理时，运行依赖本地 mock server 的后端测试（如 `conversations` 目录拉取测试）显式携带 `NO_PROXY=127.0.0.1,localhost` 与隔离 `ASSETIWEAVE_HOME`。
