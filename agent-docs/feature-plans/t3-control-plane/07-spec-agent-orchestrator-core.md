## Problem Statement

完成多账号 Provider 驱动与持久化底座后，若直接把前端聊天页面直接怼到子进程事件流上，必然会重演此前被迫推倒重来的架构失控问题：

1. **状态易漂移、重启即丢**：聊天消息、工具调用进度、待审批权限、排队轮次若散落在内存或前端状态中，一旦窗口刷新、进程重启或后续多设备同时连接，就会出现消息丢失、重复执行或界面永久卡在“执行中”的僵尸态。
2. **切号与跨 Provider 续跑缺少确定性上下文接力**：当用户在对话中途把线程从账号 A 切到不共享会话目录的账号 B，或从 Claude 切到 Codex/Antigravity 时，若靠让大模型重新写总结既慢又失真，急需像 T3 Code 一样确定性、预算可控的 Portable Handoff 机制。
3. **代码变更缺乏安全回滚与工作树隔离**：多条并行线程改同一个项目目录会互相覆盖文件；且直接用 Git 回滚代码却不同步回滚 Provider 对话上下文，会导致模型幻觉与代码状态撕裂。
4. **缺少面向未来原生归档与自动移交的事件底座**：若不先打好事件溯源（Event Sourcing）+ 事务发件箱（Outbox）内核，后续的远程断线追帧（S09）、自动移交池与多账号 Team 槽位（S11）以及零解套对接 AssetIWeave 会话沉淀都将无从谈起。

## Solution

新建独立 Crate **`agent_orchestrator`**，1:1 复刻 T3 Code `orchestration-v2` 的核心事件溯源编排引擎、Portable Handoff 与 Git Worktree / 隐藏 Ref Checkpoint 机制，落在独立 `control_plane.sqlite` 的 Migration M002 上：

- **事件溯源编排内核（Command → `Orchestrator` → `EventSink` → `EffectWorker`）**：
  - `Orchestrator` 串行化接收命令并做纯内存领域决策（**严禁在决策与数据库事务中执行任何外部 I/O**），输出领域事件；
  - `EventSink` 在**单个 SQLite 事务**内原子提交事件日志、幂等命令回执（`orchestration_command_receipts`）、待执行副作用发件箱（`orchestration_outbox`）以及通过极简 `EventProjector` 列表驱动的持久化读投影表（本 Spec 仅注册忠实复刻 T3 的 `T3UiProjector`，预留后续挂载 `AssetArchiveProjector` 的零侵入扩展口）；
  - `EffectWorker` 按线程（Thread）维度分配独立顺序执行通道（Effect Lane），消费 Outbox 执行真实 Provider 进程调用、Checkpoint 捕获与结果回写，并在异常恢复时自动退场已失效进程的孤儿副作用与执行 Terminal Settlement。
- **确定性跨实例上下文接力（`ContextHandoffService`）**：1:1 复刻 T3 Code Portable Handoffs——按 Token 预算确定性保留原始需求、最近问答、关键命令成果与中断轮次半成品（永不截断用户新输入），通过只读线程回查 MCP 工具补齐被省略历史，并使用单方法 `PromptPacker`（默认 `T3CompatPacker`）打包发送。
- **Git Worktree 隔离与隐藏 Ref Checkpoint（`CheckpointService`）**：支持每个线程在独立 Git Worktree 中工作；每轮 Provider 结束后由 Outbox 异步捕获隐藏 Git Ref 快照（不污染用户分支提交），期间排队后续 Steer/Rollback；执行回滚前强制校验 Provider 是否支持同步回滚对话，不支持则拒绝触碰文件系统。

## User Stories

1. 作为同时推进多个开发任务的开发者，我希望在 AssetIWeave 中创建多个彼此独立的对话线程，每个线程绑定指定的项目目录与账号实例，且关闭应用重启后所有线程历史、待处理审批与执行状态 100% 完整恢复。
2. 作为在手机或弱网环境下发指令的用户，我希望每条发送的命令都具备幂等回执保护，即使因为重试或断线重发同一条命令，也绝不会重复触发两次模型推理或扣费。
3. 作为在中途想换模型或换账号续跑的用户，我希望在同一线程中随时切换到另一个账号实例或另一个 Provider（例如从 Antigravity 切到 Codex），系统自动根据兼容性选择“原地切换（如 Codex 同 `CODEX_HOME` Shadow Home）”或“Portable Handoff 确定性接力”，无需手工复制粘贴历史聊天记录。
4. 作为在长会话中触发 Portable Handoff 的用户，我希望我的最新提问与附件永远不被截断，系统自动在安全 Token 预算内优先保留原始需求、近期关键问答与命令执行结果，并允许新接手模型通过内置只读 MCP 工具按需回查被省略的旧消息。
5. 作为并行修改同一代码库多个需求的开发者，我希望新建线程时可以选择为其自动创建独立 Git Worktree 分支，以便多个线程并发改代码互不污染工作区，完成后一键查看 Diff 与提交。
6. 作为担心 AI 改坏代码的用户，我希望每一轮对话完成后系统自动通过隐藏 Git Ref 记录工作区快照（不在我的 `git log` 里留垃圾提交），支持一键安全回滚到任意历史轮次。
7. 作为执行回滚操作的用户，我希望如果当前 Provider 不支持把底层对话上下文同步回滚到目标轮次，系统在触碰任何工作区文件前就明确拒绝回滚，以便避免代码退回去了但模型记忆没退回的割裂风险。
8. 作为在模型刚结束输出就紧接着追问的用户，我希望系统明确区分“Provider 轮次完成”与“后台 Checkpoint 快照落盘”两个里程碑——界面立即停止转圈并准确记录耗时，同时后续追问、排队轮次与回滚在内部安全排队等待快照落盘，绝不发生竞态损坏。
9. 作为遭遇应用意外崩溃或底层子进程强杀的用户，我希望重启后编排器自动对所有遗留的未完成工具调用、待审批请求与失联副作用执行终态结算（Terminal Settlement），让线程干净回到可继续对话的就绪状态。
10. 作为未来要接入远程控制（S09）与自动移交池（S11）的架构师，我希望编排器向外暴露带单调递增全局 `sequence` 序号的事件订阅流与标准只读投影查询接口，并把 `raw_user_input` 与每轮 `TurnUsage` 完整保存在投影表中，以便上层与后续扩展零返工。

## Implementation Decisions

### 1. `control_plane.sqlite` Migration M002 表结构（对标 T3 `statev2.sqlite` 净版）
- 由 `agent_orchestrator` 在独立控制面库上拥有 Migration M002（严格 14 位迁移版本，路径统一使用 ADR-0020 便携路径锚点）：
  - `orchestration_events`：有界事件日志（全局递增 `sequence`、`event_id`、`thread_id`、`event_type`、`payload_json`、`occurred_at`），保留有界回放窗口支持增量追帧，并确保历史事件跨版本可读。
  - `orchestration_command_receipts`：命令幂等回执表（`command_id` 主键、`thread_id`、`status`、`result_json`、`created_at`）。
  - `orchestration_outbox`：待执行副作用发件箱（`outbox_id`、`thread_id`、`effect_kind`、`payload_json`、`status`、`attempts`、`created_at`）。
  - `provider_session_runtime`：线程与底层 `ProviderInstance` 及原生会话 ID 的运行态绑定（含 `native_session_id`、`native_storage_root`、`runtime_mode`、`interaction_mode`、`startup_phase`、`status`、`updated_at`）。
  - 读投影表群：`projection_threads`、`projection_turns`（含 `raw_user_input`、`started_at`、`usage_json`、`archived_at`、`deleted_at`）、`projection_messages`、`projection_activities`、`projection_proposed_plans`。
  - `checkpoint_diffs`：隐藏 Git Ref 快照元数据、工作树便携路径、Diff Blob 与 `provider_rollbackable` 标记。

### 2. 核心编排与副作用执行模型（1:1 对齐 T3 Code）
- **`Orchestrator`（纯命令决策器）**：接收带 `CommandId` 的强类型命令（建线程、发消息、排队/打断 Steer、审批权限、回答问题、切换实例/模型、回滚、归档/删除线程、内部副作用回报命令），校验幂等回执与线程状态机，产出领域事件列表；**绝对禁止在决策逻辑中执行网络、子进程或文件系统 I/O**。
- **`EventSink`（单事务原子提交器）**：开启单个 SQLite 事务，原子写入 `orchestration_events`、`orchestration_command_receipts`、`orchestration_outbox`，并调用已注册的 `Vec<Arc<dyn EventProjector>>`（本 Spec 仅注册 `T3UiProjector`）同步更新读投影表；事务提交成功后，通过内存广播通道向订阅者推送带 `sequence` 的增量事件帧。
- **`EffectWorker`（按线程隔离的 Tokio Effect Lane）**：为每个活跃 `thread_id` 维护顺序消费通道，依次执行 Provider 轮次调用、权限应答投递、后台 Checkpoint 捕获与 Handoff 准备，并把执行结果/终态包装为内部 Command 回写 `Orchestrator`；启动恢复时自动退场归属已死亡进程的失联副作用，绝不盲目重放已过期推理请求。
- **里程碑分离**：Provider Turn 结束即标记运行态完成并定格耗时；Turn 结束后的 Checkpoint 捕获作为后续 Outbox 副作用异步落盘，期间线程在命令决策层视为等待快照收敛，自动令 Steer、Queued Turn 与 Rollback 排队对齐。

### 3. `ContextHandoffService` 与轻量 `PromptPacker`
- 1:1 复刻 T3 Code 的确定性预算筛选器：保守按 UTF-8 字节估算 Token（支持 `T3CODE_CONTEXT_HANDOFF_TOKEN_CAP` 同语义配置项，默认 16,000 钳位 1,024～64,000；图片按 8,192、其他附件按 4,096 预留；默认 128k 窗口至少预留 16k 或 1/4 窗口给指令/工具/后续输出）。
- 永不截断用户当前新输入与附件；省略的历史附带引用指针，同时暴露只读线程回查本地 MCP 工具供目标 Provider 按需读取被省略条目全文；目标上下文装不下时自动开启干净新原生会话并携带预算历史。
- 发送报文通过 `agent_contracts::PromptPacker` 单方法接口完成（本 Spec 仅提供并默认启用 `T3CompatPacker`）。

### 4. `CheckpointService` 与 Git Worktree 管理
- 封装本地 Git 命令行/仓库操作：支持在受控工作树目录创建、列举、清理线程级 Git Worktree，提供实时 Diff 与一键 Commit/Push/PR 前置信息查询；
- Checkpoint 使用隐藏 Git Ref（如 `refs/assetiweave/checkpoints/<thread_id>/<turn_id>`），彻底不污染用户可见分支；
- 回滚前严格核验目标 Provider 实例与会话的 `rollback` 能力，无法回滚对话则直接拒绝。

## Testing Decisions

- **什么构成好测试**：只验证 `OrchestratorService` 最高层入口的外部可观察状态变化——包括命令幂等去重、SQLite 单事务原子性、多线程并发与单线程内顺序执行保证、Turn 完成与 Checkpoint 捕获里程碑分离、回滚前 Provider 能力拒止、Portable Handoff 预算裁剪边界与永不截断用户输入，以及模拟崩溃重启后的 Terminal Settlement。
- **测试接缝（Testing Seams）**：
  - **最高层编排 + 真实 SQLite + 真实 Git 临时仓接缝**：组合临时文件 `control_plane.sqlite`（运行 M001 + M002）、真实 `git init` 临时仓库与最高层内存 `ProviderAdapter` 契约替身（支持模拟流式输出、延迟审批、崩溃退出、限流 `UsageLimit`、支持/不支持回滚），端到端验证完整命令 → 投影 → 事件流 → Worktree/Checkpoint 闭环；
  - **Handoff 预算纯确定性测试接缝**：构造短会话、超长会话、含大附件与中断半成品轮次的投影状态，验证预算上限、保留优先级、省略引用指针与只读线程回查输出。
- **待测模块**：`agent_orchestrator` 全部模块（M002 迁移、`Orchestrator`、`EventSink`、`T3UiProjector`、`EffectWorker`、`ContextHandoffService`、`CheckpointService` 与恢复逻辑）。
- **仓库先例（Prior Art）**：直接对标 T3 Code `orchestration-v2` 的 `Orchestrator` / `EventSink` / `EffectWorker` / `ContextHandoffBudget` / `CheckpointRollbackSafety` 集成测试范式与本仓库 `*_tests.rs` 规范。

## Out of Scope

- 不在本 Spec 中实现桌面 Tauri 命令和 React 聊天工作台界面（归属 S08）。
- 不在本 Spec 中实现 `remote-control` 的 `axum` HTTP/WS 远程服务（归属 S09）。
- 不在本 Spec 中实现限流自动移交池、多账号 Team 成员槽位或第二个 `AssetArchiveProjector`（归属 S11 及后续扩展）。
- 不在本 Spec 中修改 `asset_core` 或主库 `assetiweave.db` 的任何代码与表。

## Further Notes

- 本 Spec 属于 **Wave 2（与 S06 完全并行，零文件交集！）**，依赖 S02 与 S05。
- 由于本 Spec 是整个控制面最核心的状态机，**强烈建议使用高智主力模型（如 Pro）对照本地 T3 Code `apps/server/src/orchestration-v2/` 精读并实现**，严守单文件 500～1000 行上限与独立 `*_tests.rs` 测试组织。
