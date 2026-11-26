## Problem Statement

完成 S01～S10 后，AssetIWeave 已经全面追平 T3 Code 的核心控制面与远程体验，但用户最早在历史蓝图（`6f1a5ea0`、`da3e532f`）中提出的两个**真正能反超 T3 Code + Cockpit 组合的终极痛点**仍未闭环：

1. **长任务限流仍需人工介入切号**：在夜间跑长时间重构或无人值守任务时，一旦当前账号触发 `UsageLimit`，即便用户手里还有三四个同级订阅的备用账号，任务仍会停在原地等待人工打开电脑或手机手工切换，无法自动无缝接力。
2. **多账号 Team 并行协作缺失**：在单一账号下使用 Subagent 会急速消耗该账号额度并触发全局限流；用户迫切需要真正意义上的 **Team 成员槽位（Team Member Slot）**——每个成员绑定独立的 `ProviderInstance`（或自动移交池）与独立工作树，实现多账号分摊额度、并行协作与统一对话观察。
3. **控制面与 AssetIWeave 会话/记忆体系尚未实现原生零延迟贯通**：虽然前面已通过极简 `EventProjector` 扩展口留好接缝，但尚未挂载第二个投影器将本软件控制面跑出来的干净会话直接沉淀入 AssetIWeave 的会话沉淀体系。

## Solution

在 `agent_orchestrator` 既有事件溯源与 `ContextHandoffService` 底座之上，以零侵入核心状态机的方式落地 **AssetIWeave 独有三大超车能力**（`control_plane.sqlite` Migration M004 + 配套工作台 UI）：

- **限流自动移交池（Auto Failover Pool）**：
  - 允许用户将同级订阅的多个 `ProviderInstance` 编组成移交池并配置优先级与冷却策略；
  - 当绑定了移交池的线程收到驱动上报的结构化 `UsageLimit { resets_at }` 错误时，编排器自动将当前实例标入冷却（直到 `resets_at` 恢复），按优先级挑选池内下一个健康有额度的实例，自动调用既有 `ContextHandoffService`（或 Codex 同源无缝切换）将中断轮次的半成品与用户原话无缝接力续跑，并向桌面与手机端广播清晰的“已自动移交至账号 B”事件卡片；若池内全部账号耗尽，则安全暂停并展示最早恢复倒计时。
- **多账号 Team 成员槽位（Team Member Slots）**：
  - 支持创建 Team 工作区，为每个成员槽位独立绑定 `(Role, ProviderInstanceId | FailoverPoolId, 独立 Git Worktree)`；
  - 复用 `agent_orchestrator` 既有并发 Thread Effect Lane 与审批机制，实现多成员真正跨账号并行执行、互不抢占单一账号额度、统一同屏分栏/标签观察进度，并支持成员间受控任务派发与结果汇总（广播与 `@mention` 定向路由）。
- **原生会话沉淀投影器（`AssetArchiveProjector` · 兑现轻量扩展口）**：
  - 通过 S01/S07 预留的 `EventProjector` 单方法接口挂载第二个投影器，在每轮 Turn 结算时输出干净的用户原话、5 项 `Turn Usage`、`Subagent Dispatch Anchor` 与已认领 `native_session_id` 清单，让本软件控制面跑出来的会话天然零解套、零重复地进入 AssetIWeave 的全库检索与 Memory 记忆树。

## User Stories

1. 作为拥有多个同级 Antigravity / Codex / Claude 订阅账号的开发者，我希望把这些账号编组成一个“自动移交池（Failover Pool）”并排定优先顺序，以便长任务绑定该池后无需我时刻盯着额度。
2. 作为在夜间或外出期间跑长任务的用户，我希望当主账号在执行中途触发 `UsageLimit` 限流时，系统自动将其置入冷却状态（记录重置时间），自动切换到池内下一个有额度的账号并通过 Portable Handoff 无感接力继续未完成的轮次，醒来时任务已经顺利跑完。
3. 作为希望透明掌控自动移交过程的用户，我希望每次自动切号移交都会在对话流中留下一张清晰紧凑的“账号自动移交”活动卡片（显示原账号、新账号、限流原因与冷却倒计时），且同步推送到我的手机端。
4. 作为防止死循环扣费的谨慎用户，我希望自动移交池严格内置防抖与最大连续移交次数上限——当池内全部账号均处于冷却或限流状态时，任务安全停止并清晰告知最早一个账号何时恢复，绝不无限重试烧坏请求。
5. 作为需要并发推进前后端或调研/编码多路任务的开发者，我希望创建一个多账号 Team，给成员 A 绑定 Codex 账号 1、给成员 B 绑定 Antigravity 账号 1、给成员 C 绑定自动移交池，以便所有成员真正并行干活且各自消耗独立账号额度。
6. 作为管理多成员 Team 的用户，我希望每个成员都在各自的隔离 Worktree 或明确声明的工作目录内运作，并在工作台中通过清晰的多列或胶囊切换视图观察各成员的实时输出、处理权限审批、一键广播指令或 `@mention` 单点指挥。
7. 作为在 Team 执行中途遇到单个成员限流的用户，我希望若该成员绑定了移交池，则仅该成员自动切号续跑，完全不影响 Team 内其他成员的正常并发推进。
8. 作为使用 AssetIWeave 全文搜索与 Memory 记忆系统的用户，我希望在控制面中跑完的每一轮对话（含跨号移交后的连贯轮次）无需任何外置爬虫解套脚本，即可自动带着干净用户原话与完整 5 项 `Turn Usage` 沉淀进 AssetIWeave 档案库，且绝不与原生 CLI 目录扫描产生双份重复。
9. 作为未来可能进一步演进原生路径亲和策略的用户，我希望本阶段在不破坏 T3 兼容基线的前提下，完整验证 `EventProjector` 扩展口零侵入接入，为后续按需启用 `NativePrimary` 存储与分轨 `PromptPacker` 树立清晰先例。
10. 作为手机端远程用户，我希望在手机 PWA 端同样能够查看移交池冷却状态、收到自动移交通知以及查看和审批 Team 成员的权限请求。

## Implementation Decisions

### 1. `control_plane.sqlite` Migration M004 表结构
- 由 `agent_orchestrator` 新增 Migration M004（独立控制面库，不改主库结构）：
  - `failover_pools`：移交池定义（`pool_id` 主键、`display_name`、`driver_kind` 或跨驱动兼容策略、最大单轮连续移交次数、启用态、创建时间）。
  - `failover_pool_members`：池成员与冷却态（`pool_id`、`provider_instance_id`、`priority`、`cooldown_until`、`last_limit_reason`、`enabled`）。
  - `team_workspaces`：Team 工作区定义（`team_id` 主键、`title`、`project_root_stored_path`、`created_at`、`archived_at`）。
  - `team_member_slots`：成员槽位绑定（`slot_id` 主键、`team_id`、`role_name`、`binding_kind`（单实例或移交池）、`target_id`、`thread_id`、`worktree_stored_path`、`status`）。

### 2. 自动移交池状态机（复用既有 `UsageLimit` + `ContextHandoffService`）
- 移交决策严格作为 `Orchestrator` 的纯状态机扩展：当 `EffectWorker` 上报 `ProviderError::UsageLimit { resets_at }` 且当前线程绑定了 `FailoverPool` 时：
  1. 原子更新当前成员的 `cooldown_until`（优先使用 `resets_at`，缺失时采用可配置默认冷却窗口）；
  2. 检查本轮连续自动移交计数未超上限，按 `priority` 选出首个启用、健康且未在冷却期的候选 `ProviderInstance`；
  3. 发出 `ThreadFailoverTriggered` 领域事件与对应的接力执行 Outbox（同源兼容直接切号，跨目录/跨驱动自动走既有 `ContextHandoffService` 携带中断半成品上下文续跑）；
  4. 若无可用候选实例，发出 `ThreadFailoverExhausted` 事件（附带池内最早 `cooldown_until`）并执行安全终态结算，严禁无限重试。

### 3. 多账号 Team 成员槽位编排
- 每个 `TeamMemberSlot` 在底层直接映射为一条标准编排 `Thread`（100% 复用 `Orchestrator` 的命令幂等、Effect Lane、权限审批、Checkpoint 与远程同步能力，绝不发明第二套会话状态机）。
- 提供 Team 级编排协调命令：创建/解散 Team、向全体成员广播指令、按 `@slot` 单点路由消息、以及汇总各成员产出与状态快照。
- 前端遵循 ADR-0009 与 AssetIWeave UI 规范：在「Providers」设置中新增移交池管理区；在「Agent 工作台」新增 Team 视图（胶囊分段切换与高密度多栏/聚焦切换，使用 `PillTabs` 与 `DialogFrame`），并通过既有 `Transport` 接口天然同时支持桌面与手机 PWA。

### 4. 原生会话沉淀投影器（`AssetArchiveProjector`）
- 实现 `agent_contracts::EventProjector`，在不修改 `Orchestrator` 核心与 `T3UiProjector` 的前提下作为第二个投影器注册到 `EventSink`。
- 在 Turn 结算时提取干净 `raw_user_input`、完整 5 项 `Turn Usage`、`Subagent Dispatch Anchor` 与已托管 `native_session_id` 清单，通过清晰的单向归档契约供给 AssetIWeave 会话沉淀与防重认领（保持 `asset_core` 与控制面零跨库外键）。

## Testing Decisions

- **什么构成好测试**：只验证外部可观察的自动移交、Team 并发与归档投影行为——包括单账号触发 `UsageLimit` 后自动置冷并无缝接力至次优先级账号、全池耗尽后安全停机并报告最早恢复时间、单轮移交上限防死循环拦截、冷却到期后账号自动重新进入候选池、Team 多槽位跨独立账号实例真正并发运行且单成员移交不阻塞其他成员、以及 `AssetArchiveProjector` 在零改动 `T3UiProjector` 情况下产出完整沉淀记录。
- **测试接缝（Testing Seams）**：
  - **最高层编排 + 内存多实例 `ProviderAdapter` 替身接缝**：在临时 `control_plane.sqlite`（运行 M001～M004）上配置含 3 个内存实例的 `FailoverPool` 与 3 成员 `TeamWorkspace`，精确编程触发实例 1 返回 `UsageLimit(resets_at)`、实例 2 正常续跑完成、全池限流停机与并发多成员交错审批，端到端断言完整事件序列、Handoff 上下文保真度与双投影器输出；
  - **前端 `Transport` 交互接缝（Vitest）**：验证移交池配置弹窗、对话流中自动移交活动卡、Team 广播/`@mention` 交互与手机端窄屏可见性。
- **待测模块**：`agent_orchestrator` 的 M004 迁移、`failover` 模块、`team` 模块、`AssetArchiveProjector`，以及前端移交池与 Team 工作台 UI。
- **仓库先例（Prior Art）**：延续 S07 的编排器集成测试范式与 S08 的前端 `Transport` 测试范式。

## Out of Scope

- 不在本 Spec 中实现复杂的多阶段自动化脚本工作流引擎（类似 T3 Code Labs `workflows`）或定时任务调度器（可在核心闭环稳定后按需独立立项）。
- 不在本 Spec 中实现跨多台物理主机的分布式 Team 调度（本阶段 Team 成员槽位均运行在同一本机控制面环境内）。

## Further Notes

- 本 Spec 属于 **Wave 4（与 S10 完全并行，零文件交集！）**，依赖 S07 与 S08 完成。
- 完成后，AssetIWeave 不仅在体验上对齐了 T3 Code，而且在**无人值守限流自动移交、多账号分摊额度 Team 槽位、以及零解套一体化会话/Memory 沉淀**三个核心痛点上实现彻底超越。
