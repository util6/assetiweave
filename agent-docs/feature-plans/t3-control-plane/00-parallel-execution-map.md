# T3 Code 控制面复刻 · 多账号 / 多模型并行执行总图与 Session 提示词手册

> **总目标**：以 [`~/fork-code/t3code`](file:///Users/util6/fork-code/t3code)（架构与编排蓝图）与 [`~/fork-code/cockpit-tools`](file:///Users/util6/fork-code/cockpit-tools)（Rust 侧账号/身份读写蓝图）为双参考书，用 **Tauri 2 + Rust (`agent_contracts` / `agent_engine` / `agent_providers` / `agent_orchestrator` / `remote-control`) + React (AssetIWeave UI)** 在 AssetIWeave 中完整复刻并最终反超 T3 Code 控制面，同时保持 `backend/asset_core`（资源管理 + 会话沉淀）彻底纯净。
>
> **全量工单**：GitHub Issues **`#274` ～ `#284`**（均已打标 `enhancement` + `ready-for-agent`，并已建立全部 18 条原生 `blocked_by` 依赖边）。

---

## 一、全局并行拓扑图（Wave 0 ～ Wave 4 DAG）

```mermaid
flowchart TD
    subgraph W0["Wave 0 · 唯一地基（串行 1 Session）"]
        S01["#274 S01 · agent_contracts + 消费方窄接口 + ADR-0024<br/>推荐模型: Pro"]
    end

    subgraph W1["Wave 1 · 引擎与持久化底座（4 账号并行 · 零核心冲突）"]
        S02["#275 S02 · agent_engine 核心 + 严格通用 ACP<br/>推荐模型: Pro / Flash"]
        S03["#276 S03 · Antigravity 一等 ACP 驱动<br/>推荐模型: Flash"]
        S04["#277 S04 · Codex & Claude 原生驱动<br/>推荐模型: Flash"]
        S05["#278 S05 · agent_providers + control_plane.sqlite(M001) + Cockpit导入<br/>推荐模型: Pro / Flash"]
    end

    subgraph W2["Wave 2 · Phase 1 闭环收口 + Phase 2 编排内核（2 账号并行 · 零文件交集）"]
        S06["#279 S06 · Providers 桌面/前端接线 + 主库安全瘦身 + 拔旧 agent_market<br/>推荐模型: Flash"]
        S07["#280 S07 · agent_orchestrator 事件溯源 + Handoff + Worktree/Checkpoint(M002)<br/>推荐模型: Pro"]
    end

    subgraph W3["Wave 3 · 桌面工作台 + 远程控制面（2 账号并行 · 零文件交集）"]
        S08["#281 S08 · 桌面交互式 Agent 工作台 (client-runtime + TauriTransport)<br/>推荐模型: Pro / Flash"]
        S09["#282 S09 · remote-control (独占 axum HTTP/WS + M003 + aiwc serve)<br/>推荐模型: Flash"]
    end

    subgraph W4["Wave 4 · 移动端闭环 + AssetIWeave 独有超车项（2 账号并行 · 零文件交集）"]
        S10["#283 S10 · WebSocketTransport + 远程配对 + 移动端 PWA 远程切号<br/>推荐模型: Flash"]
        S11["#284 S11 · 限流自动移交池 + 多账号 Team 槽位 + 原生沉淀投影器(M004)<br/>推荐模型: Pro"]
    end

    S01 --> S02
    S01 --> S03
    S01 --> S04
    S01 --> S05

    S02 --> S06
    S03 --> S06
    S04 --> S06
    S05 --> S06

    S02 --> S07
    S05 --> S07

    S06 --> S08
    S07 --> S08
    S05 --> S09
    S07 --> S09

    S08 --> S10
    S09 --> S10
    S07 --> S11
    S08 --> S11
```

---

## 二、全量工单总表、文件互斥边界与参考源码地图

| 编号 | Issue | Wave | 依赖 (`blocked_by`) | 推荐模型 | 独占可写目录（严禁越界） | 本地精准参考源码（给模型直读） | 本地 Spec 文档 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| **S01** | [#274](https://github.com/util6/assetiweave/issues/274) | Wave 0 | 无 | **Pro** | `backend/agent_contracts/`、`Cargo.toml`、`agent-docs/adr/0024-*.md`、`backend/asset_core/src/infrastructure/agent_execution/` | `~/fork-code/t3code/docs/internals/{01_architecture,03_providers,05_remote}.md`、`packages/contracts/src/`、`packages/provider-core/src/server/` | [01-spec-agent-contracts-and-seam.md](./01-spec-agent-contracts-and-seam.md) |
| **S02** | [#275](https://github.com/util6/assetiweave/issues/275) | Wave 1 | `#274` | **Pro / Flash** | `backend/agent_engine/src/{core,acp,sandbox,drivers/generic_acp}/` | `~/fork-code/t3code/packages/{provider-core,effect-acp,provider-acp,provider-acp-registry}/src/` | [02-spec-agent-engine-core-and-acp.md](./02-spec-agent-engine-core-and-acp.md) |
| **S03** | [#276](https://github.com/util6/assetiweave/issues/276) | Wave 1 | `#274` | **Flash** | `backend/agent_engine/src/drivers/antigravity/` | `~/fork-code/t3code/apps/server/src/provider/{Antigravity*,antigravity*,Drivers/Antigravity*}`、`~/fork-code/cockpit-tools/src-tauri/src/modules/t3code_antigravity_identity.rs` | [03-spec-antigravity-driver.md](./03-spec-antigravity-driver.md) |
| **S04** | [#277](https://github.com/util6/assetiweave/issues/277) | Wave 1 | `#274` | **Flash** | `backend/agent_engine/src/drivers/{codex,claude}/` | `~/fork-code/t3code/apps/server/src/provider/{Codex*,codex*,Claude*,claude*,Drivers/Codex*,Drivers/Claude*}`、`orchestration-v2/Adapters/{CodexAdapterV2,ClaudeAdapterV2}.ts` | [04-spec-codex-and-claude-drivers.md](./04-spec-codex-and-claude-drivers.md) |
| **S05** | [#278](https://github.com/util6/assetiweave/issues/278) | Wave 1 | `#274` | **Pro / Flash** | `backend/agent_providers/` | `~/fork-code/t3code/apps/server/src/provider/{ProviderAuthService,ProviderCredentialStore,providerStatusCache,providerMaintenanceRunner,ModelManifest,model-manifest.json}`、`usage/`、`~/fork-code/cockpit-tools/src-tauri/src/modules/t3code_provider_*.rs` | [05-spec-agent-providers-and-storage.md](./05-spec-agent-providers-and-storage.md) |
| **S06** | [#279](https://github.com/util6/assetiweave/issues/279) | Wave 2 | `#275,#276,#277,#278` | **Flash** | `backend/asset_core/`（仅清理旧 B 类与 1 条瘦身迁移）、`desktop/src/adapters/tauri/`、`backend/cli/src/`、`frontend/src/{services/controlPlane,components/settings/providers}/` | `~/fork-code/t3code/apps/web/` 设置 Providers 交互 + 本仓 `agent-docs/governance/frontend-design-system.md` & `ADR-0017` | [06-spec-providers-ui-and-legacy-purge.md](./06-spec-providers-ui-and-legacy-purge.md) |
| **S07** | [#280](https://github.com/util6/assetiweave/issues/280) | Wave 2 | `#275,#278` | **Pro** | `backend/agent_orchestrator/` | `~/fork-code/t3code/apps/server/src/orchestration-v2/{Orchestrator,EventSink,EventStore,EffectWorker,EffectOutbox,CommandReceiptStore,ContextHandoffService,ContextHandoffBudget,CheckpointService,CheckpointRollbackService}.ts`、`persistence/Migrations/`、`vcs/` | [07-spec-agent-orchestrator-core.md](./07-spec-agent-orchestrator-core.md) |
| **S08** | [#281](https://github.com/util6/assetiweave/issues/281) | Wave 3 | `#279,#280` | **Pro / Flash** | `desktop/src/adapters/tauri/commands/orchestration/`、`frontend/src/{services/controlPlane,components/agent-workspace,pages/agent-workspace}/` | `~/fork-code/t3code/packages/client-runtime/src/`、`apps/web/src/` 聊天工作台与 Composer 交互 + 本仓 `frontend-design-system.md` | [08-spec-desktop-agent-workspace-ui.md](./08-spec-desktop-agent-workspace-ui.md) |
| **S09** | [#282](https://github.com/util6/assetiweave/issues/282) | Wave 3 | `#278,#280` | **Flash** | `backend/remote-control/`、`backend/cli/src/commands/serve.rs`、`desktop/src/adapters/tauri/commands/remote.rs` | `~/fork-code/t3code/docs/internals/{04_environment-auth,05_remote}.md`、`apps/server/src/{http.ts,ws.ts,auth/,environment/,persistence/Auth*}` | [09-spec-remote-control-server.md](./09-spec-remote-control-server.md) |
| **S10** | [#283](https://github.com/util6/assetiweave/issues/283) | Wave 4 | `#281,#282` | **Flash** | `frontend/src/services/controlPlane/wsTransport*`、`frontend/src/components/settings/remote/`、`frontend/public/`（PWA）与工作台移动端响应式适配 | `~/fork-code/t3code/apps/web/src/hostedPairing.ts`、`docs/internals/{09_connection-runtime,11_mobile-layout,12_mobile-navigation}.md`、`docs/user/remote-access.md` | [10-spec-remote-pwa-and-ws-transport.md](./10-spec-remote-pwa-and-ws-transport.md) |
| **S11** | [#284](https://github.com/util6/assetiweave/issues/284) | Wave 4 | `#280,#281` | **Pro** | `backend/agent_orchestrator/src/{failover,team,archive_projector}/`、`frontend/src/components/{settings/providers/failover,agent-workspace/team}/` | 本仓 S07 `ContextHandoffService` & `EventProjector` 接缝 + 历史蓝图需求（自动限流移交池 + 多账号 Team 成员槽位） | [11-spec-failover-pool-and-team-slots.md](./11-spec-failover-pool-and-team-slots.md) |

---

## 三、多账号并发防冲突规范（Git Worktree 铁律）

同一 Wave 内并行跑多个订阅账号/模型时，**严禁在同一个工作目录直接开多个 Session 互覆盖文件**！统一为每张工单开独立 Git Worktree：

```bash
# 示例：Wave 1 同时开 4 个独立 worktree（基于合入 S01 后的 main）
git worktree add ../assetiweave-wt-s02 -b feat/275-agent-engine-acp main
git worktree add ../assetiweave-wt-s03 -b feat/276-antigravity-driver main
git worktree add ../assetiweave-wt-s04 -b feat/277-codex-claude-drivers main
git worktree add ../assetiweave-wt-s05 -b feat/278-agent-providers main
```

**合并顺序小贴士**：
- Wave 1 中 `S02`、`S03`、`S04` 都在 `backend/agent_engine` 下各自独占子目录；建议 **S01 完成时已在 `backend/agent_engine/src/drivers/mod.rs` 预留空模块入口**（或合并时仅需 5 秒处理 1 行 `pub mod`），确保 4 个分支近乎零冲突合入 `main`。
- 每个 Wave 全部合入 `main` 且 `pnpm rust:clippy && pnpm rust:test` 绿灯后，再切下一个 Wave 的 worktree。

---

## 四、各 Wave 并行 Session 开箱即用启动提示词（Copy-Paste Ready）

> 使用方式：在对应 Wave 启动时，为每个并行任务开一个独立账号的 Session（切换至对应 Git Worktree 目录），直接复制下方提示词发送即可。所有提示词均针对 **Flash 与 Pro 混合执行** 做了防跑偏、防越界和强门禁约束。

---

### 🌊 Wave 0（单 Session · 必须先完成并合入 `main`）

#### Session W0-1 · 推荐模型：Pro（工单 `#274` / S01）

```text
请在本工作区严格按 GitHub Issue #274 与本地 Spec `agent-docs/feature-plans/t3-control-plane/01-spec-agent-contracts-and-seam.md` 完成 Wave 0 地基任务。

【执行步骤与核心要求】
1. 先运行 `gh issue view 274 --comments` 并阅读 `AGENTS.md`、`CONTEXT.md` 及上述 Spec，再快速核对 `~/fork-code/t3code/docs/internals/{01_architecture,03_providers,05_remote}.md` 中的核心契约边界。
2. 新建零 DB / 零 I/O / 零 Tokio / 零 axum 的纯契约 Crate：`backend/agent_contracts`（并在根 `Cargo.toml` 注册；同步在 `backend/agent_engine/src/drivers/` 预留 `generic_acp`、`antigravity`、`codex`、`claude` 空模块入口，方便 Wave 1 四路并行零冲突）。
3. 在 `agent_contracts` 中完整落地：强类型 ID、DriverKind、ProviderCapabilities、PermissionMode、ProviderInstanceConfig、ProviderStatusSnapshot、ModelDescriptor、UsageLimitWindow、ProviderError（含结构化 UsageLimit{resets_at}）、ProviderEvent、ProviderAdapter Trait、CommandEnvelope、OrderedEventEnvelope、给 `asset_core` 的窄消费接口 `AgentExecutionPort`，以及三处极简平衡扩展点（`StorageLayout` 枚举、`PromptPacker` 单方法接口、`EventProjector` 单方法接口——严禁过度抽象）。
4. 在 `backend/asset_core/src/infrastructure/agent_execution/` 为现有执行器补齐 `AgentExecutionPort` 过渡适配，将翻译/Memory/提示词优化收敛到该窄接口；**本单严禁删除旧 agent_market 或改动主库任何 SQL 迁移**。
5. 落盘 `agent-docs/adr/0024-t3-control-plane-and-multi-db-architecture.md`，清晰记录五 Crate 拓扑、独立 `control_plane.sqlite` 多库边界、对 ADR-0011 的替代与对 ADR-0019 对话适配器三表的自洽分工。

【严格红线】
- 独占可写范围：`backend/agent_contracts/`、`Cargo.toml`、`agent-docs/adr/0024-*.md`、`backend/asset_core/src/infrastructure/agent_execution/`、消费方窄接口调用处、`backend/agent_engine/src/drivers/mod.rs`。
- 遵守单业务文件 500~1000 行上限与独立 `*_tests.rs` 测试组织；绝不引入 `unwrap()` 在生产代码或修改无关文件。
- 完成后必须运行并全部通过：`pnpm rust:fmt && pnpm rust:clippy && pnpm rust:test`。
```

---

### 🌊 Wave 1（4 路完全并行 · 同时开 4 个不同账号的 Session）

#### Session W1-A · 推荐模型：Pro 或 Flash（工单 `#275` / S02 · Worktree `feat/275-agent-engine-acp`）

```text
请在本独立 Worktree 中严格按 GitHub Issue #275 与本地 Spec `agent-docs/feature-plans/t3-control-plane/02-spec-agent-engine-core-and-acp.md` 实施，1:1 复刻 T3 Code 的 `provider-core` 与 `provider-acp` 核心设计。

【精准参考源码（直接对照翻译，严禁盲搜无关目录）】
- `~/fork-code/t3code/docs/internals/03_providers.md`
- `~/fork-code/t3code/packages/provider-core/src/server/`
- `~/fork-code/t3code/packages/provider-acp/src/server/`（重点：`AcpSessionRuntime.ts`、`adapter.ts`、`clientTerminals.ts`、`elicitationForm.ts`、`mcpOverAcpBridge.ts`、`nativeLogging.ts`、`runtimeModel.ts`）
- `~/fork-code/t3code/packages/provider-acp-registry/src/server/`

【核心交付与测试】
1. 严守 `backend/agent_engine` 100% 零 DB 依赖红线；基于 `agent_contracts` 实现 `core/`（流式文本合并、终态结算、`"Default"` 哨兵重置、延迟配置选项合并、symlink cwd 规范化）、`sandbox/`（按 `StorageLayout::T3Isolated` 实现零泄漏凭据剥离沙箱 + `T3CompatPacker`）、`acp/`（长驻严格通用 ACP 运行时：权限审批、早停门控、终端托管、问卷表单、MCP-over-ACP、后台越界子代理路由、原始 NDJSON 日志）以及 `drivers/generic_acp/`（零供应商特判的 `GenericAcpDriver`）。
2. 保留 `agent_engine` 既有仍被 `asset_core` 过渡期引用的旧导出，保证全仓编译不中断。
3. 编写最高层协议 Replay Fixture 测试（在最外层子进程 stdin/stdout 边界注入录制 ACP JSON-RPC 帧流 + 临时目录环境变量沙箱），覆盖多轮流式、审批拒绝/通过、早停、后台子代理、进程崩溃终态结算与限流分类。

【防冲突与门禁红线】
- **独占可写目录**：仅限 `backend/agent_engine/src/{core,acp,sandbox,drivers/generic_acp}/` 及对应 `*_tests.rs` 与测试 fixtures。
- **严格禁改**：绝不触碰 `drivers/antigravity/`、`drivers/codex/`、`drivers/claude/`、`backend/asset_core/`、`backend/agent_providers/`、`desktop/`、`frontend/`。
- 单业务文件严格控制在 500~1000 行，测试拆入独立 `*_tests.rs`。
- 完成后运行并全绿：`cargo clippy -p agent_engine --all-targets -- -D warnings && cargo nextest run -p agent_engine`。
```

#### Session W1-B · 推荐模型：Flash（工单 `#276` / S03 · Worktree `feat/276-antigravity-driver`）

```text
请在本独立 Worktree 中严格按 GitHub Issue #276 与本地 Spec `agent-docs/feature-plans/t3-control-plane/03-spec-antigravity-driver.md` 实施，1:1 复刻 T3 Code 的 Antigravity 一等 ACP Flavor 驱动并参考 Cockpit Tools 的 Rust 身份逻辑。

【精准参考源码（直接对照翻译，严禁盲搜无关目录）】
- `~/fork-code/t3code/docs/user/providers-antigravity.md`
- `~/fork-code/t3code/apps/server/src/provider/AntigravityAuth.ts`
- `~/fork-code/t3code/apps/server/src/provider/antigravityAuthSupport.ts`
- `~/fork-code/t3code/apps/server/src/provider/AntigravityProvider.ts`
- `~/fork-code/t3code/apps/server/src/provider/Drivers/AntigravityDriver.ts`
- `~/fork-code/t3code/apps/server/src/provider/Drivers/antigravityUsageReader.ts`
- `~/fork-code/t3code/apps/server/src/provider/antigravityUsageLimits.ts`
- `~/fork-code/cockpit-tools/src-tauri/src/modules/t3code_antigravity_identity.rs`

【核心交付与测试】
1. 在 `backend/agent_engine/src/drivers/antigravity/` 实现零 DB 依赖的 `AntigravityDriver`：
   - SHA-256 独立实例隔离目录（`StorageLayout::T3Isolated`）、`GEMINI_HOME` 与 `AGY_ACP_FORCE_FILE_STORAGE=1` 注入、`acp --gemini-dir <dir> --app-data-dir antigravity-acp` 启动参数构造、剥离宿主机残留凭据；
   - 会话恢复固定使用 `resume` 模式避免工具调用回放；
   - OAuth 授权流（本机回调 + 远端粘贴授权码）、Disable vs SignOut 生命周期、拦截非人工发起的 `/logout` 指令；
   - 只读子代理批次（Subagent Batches）事件解析、被动健康检查、`UsageReader` 额度读取与 `ProviderError::UsageLimit` 限流分类。
2. 编写独立 `*_tests.rs`：通过协议 Replay Fixture 接缝与临时目录沙箱测试多账号目录隔离、非人工 `/logout` 拦截、`resume` 语义、子代理批次映射与限流/用量解析，绝不触碰宿主机真实 Google 凭据。

【防冲突与门禁红线】
- **独占可写目录**：仅限 `backend/agent_engine/src/drivers/antigravity/` 及对应 fixtures。
- **严格禁改**：绝不触碰 `core/`、`acp/`、`sandbox/`、`drivers/{generic_acp,codex,claude}/`、`backend/asset_core/`、`backend/agent_providers/`、`desktop/`、`frontend/`。
- 单业务文件严格 500~1000 行，测试拆入 `*_tests.rs`。
- 完成后运行并全绿：`cargo clippy -p agent_engine --all-targets -- -D warnings && cargo nextest run -p agent_engine antigravity`。
```

#### Session W1-C · 推荐模型：Flash（工单 `#277` / S04 · Worktree `feat/277-codex-claude-drivers`）

```text
请在本独立 Worktree 中严格按 GitHub Issue #277 与本地 Spec `agent-docs/feature-plans/t3-control-plane/04-spec-codex-and-claude-drivers.md` 实施，1:1 复刻 T3 Code 的 Codex 与 Claude Code 一等原生驱动。

【精准参考源码（直接对照翻译，严禁盲搜无关目录）】
- Codex：`~/fork-code/t3code/docs/user/providers-codex.md`、`apps/server/src/provider/Drivers/{CodexDriver.ts,CodexHomeLayout.ts,codexUsage.ts}`、`apps/server/src/provider/{CodexProvider.ts,codexUsageLimits.ts,CodexToolPresentation.ts,CodexTurnTokenUsage.ts,CodexThreadRevert.ts}`、`apps/server/src/orchestration-v2/Adapters/CodexAdapterV2.ts`
- Claude：`~/fork-code/t3code/docs/user/providers-claude.md`、`apps/server/src/provider/Drivers/{ClaudeDriver.ts,ClaudeHome.ts,claudeUsage.ts}`、`apps/server/src/provider/{ClaudeProvider.ts,ClaudeModelCatalog.ts,claudeUsageLimits.ts,ClaudeTurnTokenUsage.ts}`、`apps/server/src/orchestration-v2/Adapters/{ClaudeAdapterV2.ts,ClaudeTaskOutputTail.ts}`

【核心交付与测试】
1. 在 `backend/agent_engine/src/drivers/codex/` 实现零 DB 依赖的 `CodexDriver`：Codex App Server JSON-RPC 协议适配、实时问答面板路由、`CodexHomeLayout`（共享 `CODEX_HOME` + 独立 Shadow Home 仅隔 `auth.json` + 冲突检测 + 兼容原地切号判定）、精确轮次用量与周/会话限额读取、`UsageLimit` 分类。
2. 在 `backend/agent_engine/src/drivers/claude/` 实现零 DB 依赖的 `ClaudeDriver`：Claude Code 原生流式协议适配（工具审批、Proposed Plan 卡片、后台任务输出追踪、轮次用量）、独立 `CLAUDE_CONFIG_DIR` 与环境变量隔离（支持直连订阅与 OpenRouter/本地路由）、被动能力探测、限额读取与 `UsageLimit` 分类。
3. 编写独立 `*_tests.rs`：通过最外层协议 Replay Fixture 接缝与临时目录沙箱测试 Shadow Home 布局/冲突拦截、兼容切号判定、Claude 多配置目录隔离以及录制帧流下的完整事件与限流解析。

【防冲突与门禁红线】
- **独占可写目录**：仅限 `backend/agent_engine/src/drivers/{codex,claude}/` 及对应 fixtures。
- **严格禁改**：绝不触碰 `core/`、`acp/`、`sandbox/`、`drivers/{generic_acp,antigravity}/`、`backend/asset_core/`、`backend/agent_providers/`、`desktop/`、`frontend/`。
- 单业务文件严格 500~1000 行，测试拆入 `*_tests.rs`。
- 完成后运行并全绿：`cargo clippy -p agent_engine --all-targets -- -D warnings && cargo nextest run -p agent_engine`。
```

#### Session W1-D · 推荐模型：Pro 或 Flash（工单 `#278` / S05 · Worktree `feat/278-agent-providers`）

```text
请在本独立 Worktree 中严格按 GitHub Issue #278 与本地 Spec `agent-docs/feature-plans/t3-control-plane/05-spec-agent-providers-and-storage.md` 新建独立 Crate `backend/agent_providers`。

【精准参考源码（直接对照翻译，严禁盲搜无关目录）】
- T3 Code：`~/fork-code/t3code/apps/server/src/provider/{ProviderAuthService.ts,ProviderCredentialStore.ts,providerStatusCache.ts,providerMaintenanceRunner.ts,providerMaintenanceCommandCoordinator.ts,ModelManifest.ts,model-manifest.json,providerInstallation.ts}`、`docs/user/usage.md`
- Cockpit Rust 参考：`~/fork-code/cockpit-tools/src-tauri/src/modules/{t3code_provider_account_management.rs,t3code_provider_bindings.rs,t3code_antigravity_identity.rs}`
- 本仓先例：`backend/asset_core/src/store/path_codec.rs`（ADR-0020 便携路径锚点）、`backend/asset_core/src/application/accounts/account_service.rs`（`0600` 凭据原子写入与失败清理先例）

【核心交付与测试】
1. 新建 `backend/agent_providers/` Crate（在根 `Cargo.toml` 添加成员，仅依赖 `agent_contracts` 与 `sqlx`/基础库，不依赖 `asset_core`，面向驱动一律通过 `agent_contracts::ProviderAdapter` Trait 解耦）。
2. 建立独立控制面数据库 `~/.assetiweave/control_plane.sqlite` 底座与 14 位 Migration M001（`provider_runtimes`、`provider_instances` 含 `storage_layout` 默认 `T3Isolated`、`provider_status_cache`；开启 WAL 与外键；所有路径采用便携路径锚点；凭据落盘 `0600` 文件零 Keychain 弹窗）。
3. 实现 `ProviderService` 门面、`ProviderMaintenanceCoordinator`（串行维护锁 + Singleflight 防重）、`ModelManifestStore`（离线秒开 + 合并动态模型）、`CockpitImporter`（只读预览 + 去重落盘）、`HttpQuotaClient` & `UsageAggregator`、以及 `AssetCoreExecutionBridge`（实现 `agent_contracts::AgentExecutionPort`，兼容旧 `agent_id` 自动回退匹配首个就绪实例）。
4. 编写独立 `*_tests.rs`：使用临时文件 `control_plane.sqlite` + 临时凭据目录 + 内存 `ProviderAdapter` 替身 + 本地沙箱 Cockpit 目录 + 随机端口 HTTP Quota 桩，完整验证全部外部行为。

【防冲突与门禁红线】
- **独占可写目录**：`backend/agent_providers/` 与根 `Cargo.toml`（仅追加 1 行成员）。
- **严格禁改**：绝不触碰 `backend/agent_engine/`、`backend/asset_core/`、`desktop/`、`frontend/`。
- 单业务文件严格 500~1000 行，测试拆入 `*_tests.rs`。
- 完成后运行并全绿：`cargo clippy -p agent_providers --all-targets -- -D warnings && cargo nextest run -p agent_providers`。
```

---

### 🌊 Wave 2（2 路完全并行 · S02～S05 合入 `main` 后启动）

#### Session W2-A · 推荐模型：Flash（工单 `#279` / S06 · Worktree `feat/279-providers-ui-and-purge`）

```text
请在本独立 Worktree 中严格按 GitHub Issue #279 与本地 Spec `agent-docs/feature-plans/t3-control-plane/06-spec-providers-ui-and-legacy-purge.md` 完成 Phase 1 桌面/CLI/前端接线与旧 B 类整包清理。

【必读规范】
- `AGENTS.md`（ADR-0009 前端视觉红线、ADR-0017 统一后台任务流水线、命令基线守卫）
- `agent-docs/governance/frontend-design-system.md`
- `~/fork-code/t3code/docs/user/{install.md,providers-antigravity.md,providers-codex.md,providers-claude.md,usage.md}`

【核心交付与绝对安全红线】
1. 在 `desktop` 全局 `AppState` 与 `backend/cli` 装配 `agent_providers`（注册 S02～S04 四大真实驱动），将 `AssetCoreExecutionBridge` 注入 `asset_core::AppRuntime`；新增 `desktop` 薄 `providers` Tauri 命令域与 `aiwc provider list/status` 子命令；所有 >1s 管理操作接入 ADR-0017 统一任务中心（>=2 阶段常量 + RAII 守卫 + `task-updated` 信封）。
2. 整包拔除 `asset_core` 旧 B 类（`infrastructure/agent_market/`、`application/agents/`、`store/system/{agent_installations,execution_binding}.rs`、`application/accounts/acp_projection.rs`）与桌面旧 `desktop/src/adapters/tauri/agent_market.rs` 及禁用私有事件。
3. **主库 `assetiweave.db` 14 位安全瘦身迁移（高危核验红线）**：
   - `DROP TABLE IF EXISTS agent_execution_bindings;`
   - 仅执行 `DELETE FROM app_extensions WHERE capability_kind = 'agent'` 与 `DELETE FROM app_extension_catalog_releases WHERE capability_kind = 'agent'`。
   - **绝对禁止 DROP `app_extensions*` 三表（对话适配器市场在用），绝对禁止修改或删除 `accounts` / `web_sync_account_configs`（网页同步账号在用）！**
4. 在 `frontend/src/services/controlPlane/` 建立统一薄 `Transport` 接口与 `TauriTransport`；严格遵循 AssetIWeave UI 规范（Foundation→Common→Domain、`PillTabs`、`DialogFrame`、禁用 `rounded-sm`/`rounded-md`）上线「Settings → Providers」页面（运行时状态、多账号实例管理、Antigravity 授权弹窗、Codex Shadow Home / Claude 配置向导、Cockpit 预览导入、多账号额度聚合条、翻译/Memory 目标实例选择），清理全部旧 Agent 市场前端死代码。

【防冲突与门禁红线】
- **严格禁改**：绝不触碰 `backend/agent_orchestrator/`（与 S07 并行隔离）。
- 完成后必须全绿：`pnpm rust:fmt && pnpm rust:clippy && pnpm rust:test && pnpm cli:test && pnpm typecheck && pnpm test && pnpm build && pnpm knip`。
```

#### Session W2-B · 推荐模型：Pro（工单 `#280` / S07 · Worktree `feat/280-agent-orchestrator`）

```text
请在本独立 Worktree 中严格按 GitHub Issue #280 与本地 Spec `agent-docs/feature-plans/t3-control-plane/07-spec-agent-orchestrator-core.md` 新建独立 Crate `backend/agent_orchestrator`，1:1 复刻 T3 Code `orchestration-v2` 核心状态机。

【精准参考源码（直接对照翻译）】
- `~/fork-code/t3code/docs/internals/01_architecture.md`
- `~/fork-code/t3code/docs/user/portable-handoffs.md`
- `~/fork-code/t3code/apps/server/src/orchestration-v2/{Orchestrator.ts,EventSink.ts,EventStore.ts,EffectWorker.ts,EffectOutbox.ts,CommandPolicy.ts,CommandReceiptStore.ts,ContextHandoffService.ts,ContextHandoffBudget.ts,ContextHandoffDelivery.ts,CheckpointService.ts,CheckpointCaptureService.ts,CheckpointRollbackService.ts,CheckpointRestoreSafety.ts}`
- `~/fork-code/t3code/apps/server/src/persistence/Migrations/`

【核心交付与测试】
1. 新建 `backend/agent_orchestrator/` Crate（依赖 `agent_contracts`、`agent_engine`、`agent_providers`；绝不依赖 `asset_core` 或 `axum`）。
2. 在独立 `control_plane.sqlite` 上新增 14 位 Migration M002：`orchestration_events`、`orchestration_command_receipts`、`orchestration_outbox`、`provider_session_runtime`、`projection_{threads,turns,messages,activities,proposed_plans}`（`projection_turns` 保留干净 `raw_user_input`、`started_at`、`usage_json`、`archived_at`、`deleted_at`）、`checkpoint_diffs`。
3. 忠实实现：`Orchestrator`（纯内存命令决策，绝不做 I/O）、`EventSink`（单 SQLite 事务原子提交事件+回执+Outbox+驱动 `Vec<Arc<dyn EventProjector>>`，本单仅注册 `T3UiProjector` + 广播带 `sequence` 的 `OrderedEventEnvelope`）、`EffectWorker`（按 `thread_id` 顺序 Effect Lane + 崩溃恢复 Terminal Settlement + Turn 完成与 Checkpoint 捕获里程碑分离）、`ContextHandoffService`（确定性 Token 预算筛选 + 永不截断新输入 + 只读线程回查 MCP 工具 + 走 `PromptPacker` 默认 `T3CompatPacker`）、`CheckpointService`（Git Worktree + 隐藏 Git Ref + 回滚前 Provider 能力拒止）。
4. 编写独立 `*_tests.rs`：组合临时文件 `control_plane.sqlite` + 真实 `git init` 临时仓 + 内存 `ProviderAdapter` 替身，端到端验证幂等回执、单事务原子性、多线程并发与单线程串行、Handoff 预算边界、不可回滚拒止、以及崩溃重启 Terminal Settlement。

【防冲突与门禁红线】
- **独占可写目录**：`backend/agent_orchestrator/` 与根 `Cargo.toml`（仅追加 1 行成员）。
- **严格禁改**：绝不触碰 `backend/asset_core/`、`desktop/`、`frontend/`（与 S06 零交集并行）。
- 单业务文件严格 500~1000 行，测试拆入 `*_tests.rs`。
- 完成后运行并全绿：`cargo clippy -p agent_orchestrator --all-targets -- -D warnings && cargo nextest run -p agent_orchestrator`。
```

---

### 🌊 Wave 3（2 路完全并行 · S06 与 S07 合入 `main` 后启动）

#### Session W3-A · 推荐模型：Pro 或 Flash（工单 `#281` / S08 · Worktree `feat/281-desktop-agent-workspace`）

```text
请在本独立 Worktree 中严格按 GitHub Issue #281 与本地 Spec `agent-docs/feature-plans/t3-control-plane/08-spec-desktop-agent-workspace-ui.md` 落地桌面交互式 Agent 工作台。

【精准参考与必读规范】
- `~/fork-code/t3code/packages/client-runtime/src/`、`~/fork-code/t3code/docs/internals/{09_connection-runtime,10_web-ui}.md`、`docs/user/{composer,thread-sidebar,source-control,permission-modes}.md`
- `AGENTS.md` & `agent-docs/governance/frontend-design-system.md`（AssetIWeave UI 视觉红线）

【核心交付与测试】
1. 在 `desktop` 装配 `agent_orchestrator`，新增薄 `orchestration` Tauri 命令与有序事件推送桥（零业务逻辑，更新命令基线）。
2. 在 `frontend/src/services/controlPlane/` 实现完全构建在薄 `Transport` 接口之上的 `client-runtime` 投影状态引擎（按 `lastSequence` 有序合帧、序号断层自动补拉、乐观命令回执、微批流式渲染节流）；组件绝不直调 `invoke`/`listen`。
3. 彻底替换旧占位 `pages/agent-workspace` 与 `components/agent-workspace`：三栏高密度布局（左侧项目/线程/Worktree 与状态徽章、中央流式画布/思考/工具/子代理抽屉/Proposed Plan/行内审批与问题面板/Checkpoint 回滚、底部驱动+账号实例+模型+剩余额度三联动 Composer 与原地切号/Handoff 指示、右侧可折叠 Git Diff/Commit 面板）。100% 严守 AssetIWeave UI（三层组件、`PillTabs`、`DialogFrame`、禁用 `rounded-sm`/`rounded-md`）。
4. 编写前端 Vitest 黑盒测试（经由可控 `TestTransport` 接缝覆盖断层补帧、审批、切号提示、限流引导与回滚禁用态），清理全部旧占位死代码。

【防冲突与门禁红线】
- **严格禁改**：绝不触碰 `backend/remote-control/` 与 `backend/cli/src/commands/serve.rs`（与 S09 并行隔离）。
- 完成后必须全绿：`pnpm rust:clippy && pnpm rust:test && pnpm typecheck && pnpm test && pnpm build && pnpm knip`。
```

#### Session W3-B · 推荐模型：Flash（工单 `#282` / S09 · Worktree `feat/282-remote-control-server`）

```text
请在本独立 Worktree 中严格按 GitHub Issue #282 与本地 Spec `agent-docs/feature-plans/t3-control-plane/09-spec-remote-control-server.md` 新建独立 Crate `backend/remote-control`（全仓唯一引入 `axum` HTTP/WS 的 Crate）。

【精准参考源码】
- `~/fork-code/t3code/docs/internals/{04_environment-auth,05_remote}.md`
- `~/fork-code/t3code/apps/server/src/{http.ts,ws.ts,auth/,environment/ServerEnvironment.ts,persistence/Auth*.ts}`

【核心交付与测试】
1. 新建 `backend/remote-control/` Crate（独占 `axum` / `tower-http` 依赖，仅作为薄网络壳委托调用 `ProviderService` 与 `OrchestratorService`，绝不重复状态机逻辑）。
2. 在独立 `control_plane.sqlite` 上新增 14 位 Migration M003：`environment_identity`、`auth_pairing_links`、`auth_sessions`、`auth_connect_devices`。
3. 实现完整安全与通信协议：跨重启稳定 `environment_id`、一次性限时配对（URL fragment 传密钥）、设备令牌哈希校验与逐方法权限作用域控制、HTTPS 防降级校验、WS RPC Command 转发、带 `since_sequence` 的有序事件订阅与断线补帧、设备一键吊销即断连、默认关闭监听零暴露。
4. 在 `desktop` 增加远程服务启停/配对/吊销薄命令，并在 `backend/cli` 新增 `aiwc serve` 无头守护模式（支持 `SIGINT`/`SIGTERM` 优雅退出）。
5. 编写最高层真实 `axum` 随机端口（`127.0.0.1:0`）HTTP + WS 集成测试，覆盖未授权拒绝、配对重放拦截、越权拒绝、断线补帧、吊销踢线与 `aiwc serve` 启停。

【防冲突与门禁红线】
- **独占可写目录**：`backend/remote-control/`、`backend/cli/src/commands/serve.rs`、`desktop/src/adapters/tauri/commands/remote.rs`、根 `Cargo.toml`。
- **严格禁改**：绝不触碰 `frontend/` 与 `desktop/.../commands/orchestration/`（与 S08 并行隔离）。
- 完成后运行并全绿：`cargo clippy --workspace --all-targets -- -D warnings && cargo nextest run -p remote-control -p cli`。
```

---

### 🌊 Wave 4（2 路完全并行 · S08 与 S09 合入 `main` 后启动）

#### Session W4-A · 推荐模型：Flash（工单 `#283` / S10 · Worktree `feat/283-remote-pwa-ws`）

```text
请在本独立 Worktree 中严格按 GitHub Issue #283 与本地 Spec `agent-docs/feature-plans/t3-control-plane/10-spec-remote-pwa-and-ws-transport.md` 落地前端 `WebSocketTransport`、桌面远程访问设置页与移动端响应式 PWA 闭环。

【精准参考源码与规范】
- `~/fork-code/t3code/apps/web/src/hostedPairing.ts`、`docs/internals/{09_connection-runtime,11_mobile-layout,12_mobile-navigation}.md`、`docs/user/remote-access.md`
- `agent-docs/governance/frontend-design-system.md`

【核心交付与测试】
1. 在 `frontend/src/services/controlPlane/` 实现 `WebSocketTransport`（完全复用 S06/S08 的 `ControlPlaneTransport` 接口，不重写任何状态引擎与核心组件），含环境 ID 核验、HTTPS 防降级检查、心跳、指数退避重连与 `lastSequence` 增量补帧；运行时自动识别 Tauri 宿主 vs 纯浏览器/PWA 环境切换对应 `Transport`。
2. 桌面设置页新增「远程访问」分区（启停控制、局域网/Tailscale 地址、配对二维码与链接、权限档位、已配对设备列表与一键吊销）；远端入口自动消费 URL fragment 密钥换票后立即 `history.replaceState` 抹除密钥。
3. 补齐标准 PWA 清单与移动端窄屏响应式适配（突出手机查看进度 → 单手审批 → 限流一键远程切号续跑核心闭环），在纯浏览器环境下优雅降级纯本地 Tauri 能力调用。
4. 编写 Vitest `WebSocketTransport` 协议测试（含断线补帧、安全降级阻断、吊销登出）与窄屏交互回归，验证纯浏览器构建产物零 `window.__TAURI__` 崩溃。

【防冲突与门禁红线】
- **严格禁改**：绝不触碰 `backend/agent_orchestrator/` 与 Team/Failover 模块（与 S11 并行隔离）。
- 完成后必须全绿：`pnpm typecheck && pnpm test && pnpm build && pnpm knip`。
```

#### Session W4-B · 推荐模型：Pro（工单 `#284` / S11 · Worktree `feat/284-failover-and-team`）

```text
请在本独立 Worktree 中严格按 GitHub Issue #284 与本地 Spec `agent-docs/feature-plans/t3-control-plane/11-spec-failover-pool-and-team-slots.md` 落地 AssetIWeave 独有三大超车项：限流自动移交池、多账号 Team 成员槽位与原生会话沉淀投影器。

【核心交付与测试】
1. 在独立 `control_plane.sqlite` 新增 14 位 Migration M004：`failover_pools`、`failover_pool_members`、`team_workspaces`、`team_member_slots`。
2. 在 `backend/agent_orchestrator/src/failover/` 实现自动移交池纯状态机扩展：收到 `ProviderError::UsageLimit{resets_at}` 时自动置冷当前实例、校验单轮最大移交次数防死循环、按优先级挑选下一个健康实例并复用 `ContextHandoffService`（或同源无缝切换）无感续跑，全池耗尽时安全停机并广播最早恢复倒计时。
3. 在 `backend/agent_orchestrator/src/team/` 实现多账号 Team 成员槽位：每个槽位直接映射一条标准编排 Thread（独立绑定 `ProviderInstanceId` 或 `FailoverPoolId` + 独立 Worktree），支持创建/解散、全体广播与 `@slot` 定向路由。
4. 在 `backend/agent_orchestrator/src/archive_projector/` 兑现 S01/S07 预留的 `EventProjector` 扩展口，注册第二个投影器 `AssetArchiveProjector`（零侵入 `Orchestrator` 核心与 `T3UiProjector`），在 Turn 结算时输出干净原话、5 项 `Turn Usage`、`Subagent Dispatch Anchor` 与已认领 `native_session_id` 清单。
5. 前端遵循 AssetIWeave UI 规范（`PillTabs`、`DialogFrame`）补齐移交池配置弹窗、对话流自动移交卡片与 Team 多成员工作台视图（经由既有 `Transport` 天然兼容桌面与移动端）。
6. 编写最高层端到端测试：3 实例内存替身模拟主号限流自动移交、全池耗尽拦截、冷却恢复、3 成员多账号并发 Team 交错审批与双投影器输出。

【防冲突与门禁红线】
- **严格禁改**：绝不触碰 `wsTransport*` 与远程设置页（与 S10 并行隔离），绝不修改主库 `assetiweave.db` 表结构。
- 完成后必须全绿：`pnpm rust:fmt && pnpm rust:clippy && pnpm rust:test && pnpm typecheck && pnpm test && pnpm build && pnpm knip`。
```
