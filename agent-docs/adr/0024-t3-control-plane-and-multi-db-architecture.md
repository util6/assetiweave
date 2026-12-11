# ADR-0024: T3-Style Control Plane 与多库隔离架构 (Five-Crate Topology & Multi-DB Boundary)

- **状态**: Accepted (Wave 0 Foundation)
- **日期**: 2026-11-26
- **关联 Issue**: [#274](https://github.com/util6/assetiweave/issues/274)
- **关联 Spec**: 详见 [Issue #274](https://github.com/util6/assetiweave/issues/274)（原本地草稿 `01-spec-agent-contracts-and-seam.md` 已归档至该 Issue）
- **关系说明**:
  - 替代 [ADR-0011: Agent Market](./0011-agent-market-runtime.md)（待 Wave 1/2 迁移与退场计划完成后正式下线旧 `agent_market` 实现）。
  - 替代 [ADR-0019](./0019-extension-kernel-architecture.md) 中 `capability_kind = 'agent'` 的 Agent 运行时与扩展管理职责；**完整保留 ADR-0019 的三表体系用于 `conversation.adapter`**。

---

## 1. 背景与问题 (Context)

AssetIWeave 早期基于 ADR-0011 构建的 `agent_market` 与 `AgentExecutionRuntime` 采用静态单实例模型与一次性 CLI Probe：

1. 缺乏多账号/多实例配置模型（同一 Driver 如 Codex、Claude、Antigravity 需要同时支持多账号独立认证、独立环境与配额追踪）。
2. 缺乏以事件流与持久化账本为核心的交互式控制面（工具调用授权 `ApprovalRequested`、结构化用户输入 `UserInputRequested`、计划产物 `PlanUpdated`、子代理进度 `SubagentUpdated` 与早停/终态结算 `TurnTerminal`）。
3. `AiExecutionError` 缺少结构化的配额耗尽语义（如 `UsageLimit { resets_at }`），无法支撑自动冷却、倒计时与故障转移池（`FailoverPool`）。
4. 直接在主库 `assetiweave.db` 与 `backend/asset_core` 中堆叠高吞吐控制面表和多线程编排状态，会引入循环依赖风险并加剧单库写锁竞争。

---

## 2. 决策 1：五 Crate 单向无环拓扑 (5-Crate Unidirectional DAG)

系统围绕控制面与核心资产业务拆分为五个职责清晰、依赖单向无环（DAG）的 Rust Crate：

```text
           +------------------------+
           |    desktop / cli       |  (宿主组合根: 装配真实实现)
           +-----------+------------+
                       |
       +---------------+---------------+
       |                               |
       v                               v
+--------------------+        +--------------------+
| agent_orchestrator |        |     asset_core     |
| (Wave 3 引入)       |        | 资产/记忆/会话主域   |
+---------+----------+        +---------+----------+
          |                             |
          +------------+   +------------+ (仅通过 AgentExecutionPort 窄接口)
                       |   |
                       v   v
            +------------------------+
            |    agent_providers     | (Wave 1/2 引入)
            | 多账号/配额/故障转移/专库 |
            +-----------+------------+
                        |
                        v
            +------------------------+
            |      agent_engine      |
            | ACP 协议 / 沙箱 / 驱动  |
            +-----------+------------+
                        |
                        v
            +------------------------+
            |    agent_contracts     |  <-- 唯一共享契约零依赖底座
            | (零DB / 零IO / 零Tokio) |
            +------------------------+
```

### 各 Crate 职责边界

1. **`backend/agent_contracts` (Wave 0 落地)**：
   - **纯契约底座**：严禁引入 SQLx/SQLite、文件系统/网络 I/O、Tokio 运行时与 HTTP/WebSocket 框架。
   - **核心契约内容**：强类型实体与枚举标识符（`ProviderInstanceId`、`ThreadId`、`TurnId`、`CommandId`、`EnvironmentId`、`EventId`、`RunId`、`DriverKind`、`PortablePath` 等）、配置与状态快照（`ProviderCapabilities`、`PermissionMode`、`ProviderInstanceConfig`、`ModelDescriptor`、`UsageLimitWindow`、`ProviderStatusSnapshot`）、结构化错误（`ProviderError` 含 `UsageLimit { resets_at }`）、统一事件与指令信封（`ProviderEvent`、`CommandEnvelope`、`OrderedEventEnvelope`）、驱动异步契约（`ProviderAdapter` / `ProviderSession`）、主业务窄消费端口（`AgentExecutionPort` 及无 Tokio 协作取消令牌 `ExecutionCancellation`），以及三处受控扩展点。
2. **`backend/agent_engine`**：
   - 强 AI 运行与驱动底座（零主库依赖），负责 ACP 协议交互、L1 沙箱隔离、宿主进程治理与底层驱动模块（Wave 0 已预留 `drivers::{generic_acp, antigravity, codex, claude}` 并行命名空间）。
3. **`backend/agent_providers` (Wave 1/2 落地)**：
   - 管理多账号 `ProviderInstanceConfig` 生命周期、健康与鉴权状态探针、用量窗口监控、`FailoverPool` 调度以及控制面专库中对应账户与配额表迁移。
4. **`backend/agent_orchestrator` (Wave 3 落地)**：
   - 管理 `control_plane.sqlite` 的线程/轮次/事件账本、有序事件重放与断线续传、`TeamWorkspace` 并行多角色编排，并实现 `AgentExecutionPort` 作为 `asset_core` 的生产后端。
5. **`backend/asset_core`**：
   - 保持本地优先资产（Skill/Rule/Prompt/Mount）、历史对话归档与 Memory/Recall 主域。
   - 翻译、提示词优化、Memory 认知提炼与 Recall 执行统一收敛至 `agent_contracts::AgentExecutionPort`，通过 `infrastructure/agent_execution/port_adapter.rs` 的 `LegacyAgentExecutionPort` 保持 Wave 0 平滑过渡与完整向后兼容。

---

## 3. 决策 2：多库物理隔离 (`control_plane.sqlite` vs `assetiweave.db`)

### 3.1 物理分库边界

| 数据库 | 管理 Crate / 迁移目录 | 职责与核心表域 |
| :--- | :--- | :--- |
| **`assetiweave.db` (主库)** | `asset_core` (`backend/asset_core/migrations/`) | Assets, Sources, Asset Mounts, Tenants/Auth, Conversation Sessions/Turns/Parts, Memory/Recall Sessions, Web Sync Accounts (`accounts`, `web_sync_account_configs`), `conversation.adapter` 三表 (`app_extensions*`), `agent_assignments` |
| **`control_plane.sqlite` (控制面专库)** | `agent_providers` + `agent_orchestrator` (独立 migrations) | Provider 实例目录 (`provider_instances`), 故障转移池 (`failover_pools`), 用量窗口 (`provider_usage_windows`), 编排线程/事件流/团队槽位 (`cp_threads`, `cp_events`, `cp_team_workspaces`, `cp_team_slots`) |

### 3.2 严格零跨库外键约束

- **禁止任何跨 SQLite 文件的 `FOREIGN KEY` 或物理级联删除**。
- 两库之间的逻辑引用统一通过 `agent_contracts` 中的强类型 ID 表达（如 `ProviderInstanceId`、`ThreadId`），由应用/编排层按最终一致性语义解析；若某控制面实例被删除，主库 `agent_assignments` 保留清晰可感知的“目标不可用”提示而非引发库级损坏。
- **Wave 0 迁移红线**：本阶段禁止修改或删除 `backend/asset_core/migrations/` 中任何已有迁移，亦不删除旧 `agent_market` 模块。

---

## 4. 决策 3：对 ADR-0011 的替代与对 ADR-0019 的自洽分工

1. **对 ADR-0011 的替代**：
   - 旧 `agent_market`（单体 Agent 安装市场与静态二进制配置）将在 Wave 1/2 完成后由 `ProviderInstanceConfig` + `DriverKind`（内置 4 类 Driver 与可扩展 `Custom`）+ `ProviderRegistry` 全面替代。
   - 过渡期主库 `agent_assignments` 通过 `AgentExecutionTarget { provider_instance_id, legacy_agent_id, model }` 同时兼容遗留 `AgentId` 路由与新多账号 `ProviderInstanceId` 路由。
2. **与 ADR-0019 (`app_extensions*`) 的自洽分工**：
   - **不再复用 `app_extensions` 管理 AI Agent**：ADR-0019 中 `capability_kind = 'agent'` 的职责由 `control_plane.sqlite` 接管，避免将高频运行态账号凭证、探针快照和模型列表塞入通用扩展安装表。
   - **完整保留 `conversation.adapter` 三表**：外部 AI 对话记录同步适配器（Claude Code / Codex / OpenCode / Cursor 等历史记录采集扩展）继续严格沿用主库 `app_extensions`、`app_extension_releases`、`app_extension_configs` 三表生命周期与安装包升级机制，不迁入控制面库。
   - **独立 Web Sync 账号域**：主库既有 `accounts` / `web_sync_account_configs` 仅服务 AssetIWeave 云端/WebDAV 同步，与外部 AI Provider 多账号在数据结构、UI 入口和持久化库上彻底隔离。

---

## 5. 决策 4：契约关键原则与三处极简平衡扩展点

1. **诚实能力与权限上限**：
   - 驱动通过 `ProviderCapabilities` 声明真实支持边界；不支持的能力返回 `ProviderError::UnsupportedCapability`。
   - `PermissionMode` (`Default`, `AutoEdit`, `FullAccess`, `ReadOnly`) 显式受模型与实例策略上限 `ceiling` 约束，不得由上层伪造越权放行。
2. **被动探测与早停结算门控**：
   - 启动/状态探针通过 `ProbeMode::PassiveCached` 与 `ProbeMode::ActiveCheck` 明确区分“零子进程开销缓存检查”与“主动探活”，杜绝目录渲染触发子进程风暴。
   - `ProviderEvent::TurnStarted` 与 `ProviderEvent::TurnTerminal` 作为生命周期状态机硬门控。
3. **三处极简平衡扩展点（严禁过度抽象）**：
   - `StorageLayout`：直接描述工作区与存储落盘策略，不设计冗余策略 Trait 工厂。**（枚举取值已于 #416 演进，详见 §7；本节保留原始决策记录，不再是当前契约。）**
   - `PromptPacker`（单方法 Trait：`pack_prompt(&self, input: PromptPackInput) -> PackedPrompt`）+ 默认实现（**#416 更名为 `StandardPromptPacker`，详见 §7**）：按需在首轮附着环境提示前缀，禁止叠床架屋的多层 Prompt 中间件链。
   - `EventProjector`（单方法异步 Trait：`project_event(&self, envelope: &OrderedEventEnvelope, ctx: &mut dyn ProjectionContext) -> Result<(), ProjectionError>`）：以零耦合方式支持外部或 Memory 模块消费有序事件，不引入泛化事件总线。

---

## 6. 后果 (Consequences)

- **正向收益**：
  - `asset_core` 业务方（翻译、提示词优化、Memory 提取与召回）全面收口至单一 `AgentExecutionPort`，后续切换 `agent_orchestrator` 实现无需改写上层业务逻辑。
  - `agent_engine/src/drivers/{generic_acp, antigravity, codex, claude}` 与五 Crate 分层使 Wave 1–Wave 4 多路并行研发可在稳定契约下独立演进、独立测试与合入。
  - `control_plane.sqlite` 物理隔离保证高频事件流和配额心跳不会拖慢主库的资产索引与对话检索。
- **权衡与治理**：
  - Wave 0–Wave 2 期间同时存在 `AgentExecutionPort` 与 `LegacyAgentExecutionPort` 过渡层；需严格遵守“禁删旧 `agent_market` 直至 Wave 2 全量切换验证完毕”的收敛纪律。

---

## 7. 演进说明 (Evolution Note · #416)

本 ADR 的决策方向（控制面专库隔离、多账号实例目录、契约窄接口、被动探测）全部仍然有效，
但两处**具体取值**已经与代码事实漂移，本节按 ADR 只增不改的惯例记录订正结果。
原始章节保留原样以留存决策轨迹，**以本节为准**。

### 7.1 §5.3 的 `StorageLayout` 枚举已作废

原文写作 `T3Isolated | SharedHost | AppManagedWorktree`。这三个取值从未落地；实际契约
（`backend/agent_contracts/src/extensions.rs`）自 #421 起为三态，并已由 #416 完成去品牌化：

| 取值 | 语义 | 落盘策略 |
| --- | --- | --- |
| `native_primary` | 机器自身的厂商目录，零干预 | 每个引擎有且仅有一个；可停用，**不可删除** |
| `auth_overlay`（默认） | 只隔离账号凭据 | 受管目录 `@local-data/provider-accounts/<driver>/<instance_id>/`（`0700`），凭据 `0600` 原子写；会话/归档/Skill/共享写锁以**单层直接软链接**（ADR-0001）指回原生目录 |
| `isolated_data` | 配置共享、数据根按实例受管 | OpenCode：`XDG_CONFIG_HOME` 留在原生根，只把 `XDG_DATA_HOME` 移到受管目录 |

三态与引擎侧 `agent_engine::sandbox::SandboxLayout` 一一对应，由 `sandbox_layout_for()` 映射。
持久化层由控制面迁移 `M006` 重建 `provider_instances.storage_layout` CHECK
（`native_primary` / `auth_overlay` / `isolated_data`），历史 `t3_isolated` 行按引擎映射：
OpenCode → `isolated_data`，其余 → `auth_overlay`。

`T3CompatPacker` 同批更名为 `StandardPromptPacker`（默认实现语义不变）。

### 7.2 §2 拓扑图中的两个 Crate 从未落地

原文拓扑列出 `agent_orchestrator`（Wave 3）与 `remote-control`（S09 / #282）。**这两个 Crate
在仓库中不存在**，当前 workspace 成员为：

```text
desktop  ·  backend/{agent_contracts, agent_engine, agent_providers, asset_core, cli, plugin_manager}
```

依赖方向保持 DAG：`desktop` / `cli`（宿主组合根）→ `asset_core` / `agent_providers`；
`agent_providers` → `agent_contracts` + `plugin_manager`；`agent_providers` **不依赖**
`asset_core` 或 `agent_engine`。§2 提到的 `cp_threads` / `cp_events` / `cp_team_workspaces` /
`cp_team_slots` / `failover_pools` / `provider_usage_windows` 同样未落地。

跨库反向调用（`agent_providers` 需要主库写一行 `conversation_streams`）因此通过
`agent_contracts::ManagedConversationStreamPort` 窄接口声明、在宿主组合根注入实现解决，
与 `AgentExecutionPort` 同构但方向相反（#416）。
