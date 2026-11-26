## Problem Statement

随着 `agent_providers`（S05/S06）与 `agent_orchestrator`（S07）在后端全部落成，AssetIWeave 已经拥有了生产级多账号控制面引擎，但桌面用户仍缺少一个真正可用、流畅、高密度的交互式聊天与代码审查工作台：

1. **现有前端工作区仅停留在历史占位/Mock 状态**：仓库中既有的 `agent-workspace` 页面与 `agent-session` 组件缺少与新事件溯源编排器对接的实时投影同步、乐观命令回执与断线追帧机制。
2. **多账号切号、权限审批与 Worktree Diff 缺少同屏高密度工作流**：用户需要在同一个工作台里顺滑完成“选择项目/Worktree → 选驱动与具体账号实例 → 实时看流式输出/思考/工具调用 → 行内处理权限审批与问题面板 → 查看代码 Diff 与一键回滚 Checkpoint → 发现额度吃紧时原地切号或触发 Portable Handoff 续跑”。
3. **必须严守前端视觉与传输解耦红线**：前端交互逻辑要吸收 T3 Code 高帧率流畅体验，但视觉与组件必须 100% 遵循 ADR-0009 与 AssetIWeave UI 规范；同时状态层必须完全构建在薄 `Transport` 接口之上，保证 Phase 3/4 插入 `WebSocketTransport` 时零返工。

## Solution

在桌面壳新增薄 `orchestration` Tauri 命令与有序事件推送通道，并在 `frontend/src` 中按 AssetIWeave UI 规范落地完整交互式 **Agent 工作台（Agent Workspace）**，复刻 T3 Code `client-runtime` 状态同步模型：

- **桌面端薄 `orchestration` Tauri 适配层**：在 `desktop` 装配 `agent_orchestrator` 运行时，暴露建线程、发消息、打断/停止、审批权限、回答问题、切换账号实例/模型、Checkpoint 回滚、Git Worktree/Diff/提交操作等薄 Tauri 命令，并将 `EventSink` 的有序事件流按 `sequence` 推送至前端。
- **前端 `client-runtime` 投影状态引擎（构建在 `Transport` 抽象之上）**：在 `frontend/src/services/controlPlane/` 实现与底层传输解耦的线程投影 Store（支持初始化快照加载、按 `sequence` 有序合帧、缺失序号自动补拉、乐观命令回执去重与多实例额度订阅），通过 S06 建立的 `TauriTransport` 运行。
- **高密度 Agent 工作台 UI（100% 遵循 AssetIWeave UI）**：参照 T3 Code 交互 ergonomics 与 Finder/VS Code 高密度布局，彻底替换旧占位 `agent-workspace` 页面：
  - 左侧线程与项目侧边栏（按项目/Worktree 分组、运行中/待审批/限流徽章、归档与搜索过滤）；
  - 中央实时会话画布（虚拟化/高性能流式渲染 Markdown/代码/Diff、思考与工具调用折叠卡、只读子代理批次抽屉、Proposed Plan 卡片、行内权限审批与问题交互面板、轮次级 Checkpoint 一键回滚）；
  - 底部 Composer 输入区（项目/Worktree 切换、**驱动 + 账号实例 + 模型**三联动选择器、实时显示各账号剩余额度与兼容切号提示、附件添加、停止/排队控制）；
  - 右侧可折叠源码与工作区面板（Git Diff 审查、文件树、Commit/Push/PR 快捷操作与线程额度明细卡）。

## User Stories

1. 作为日常使用 AssetIWeave 驱动编码智能体的开发者，我希望在主导航进入「Agent 工作台」后，能在单屏高密度界面中管理多个项目与多条并行对话线程，左侧一目了然看到哪条线程正在运行、哪条在等我审批、哪条触发了限流。
2. 作为多账号用户，我希望在输入框的模型/实例选择器中直接看到每个驱动下所有已就绪的账号实例及其剩余额度百分比与重置倒计时，以便开新线程或在当前线程中途精准挑选额度最充裕的账号。
3. 作为在对话中途遭遇限流或想换模型继续的用户，我希望在当前线程内直接切换另一个账号实例或另一个 Provider，界面明确告知本次切换是“同源无缝原地切换”还是“Portable Handoff 确定性接力”，切换后发下一条消息即可自然续跑。
4. 作为看重可控性的开发者，我希望每当 Agent 请求执行命令、修改敏感文件或发起澄清问题时，对话流中立即出现清晰的行内审批/问题卡片，原样展示底层提供的选项并支持拒绝，且刷新窗口后未处理的审批依然保留。
5. 作为并行推进多个特性的开发者，我希望在新建线程时可勾选“独立 Git Worktree”，并在右侧源码面板实时审阅本线程改动的文件 Diff，满意后直接提交更改。
6. 作为担心 AI 改坏工作区的用户，我希望每个已完成轮次旁都提供清晰的 Checkpoint 回滚入口（仅在底层支持回滚时启用），点击前明确预览将回滚的文件范围，一键安全退回代码与上下文。
7. 作为体验敏感的重度用户，我希望长对话高频流式输出时页面依然流畅不掉帧、滚动不乱跳，且仅显示来自后端真实信号的启动阶段提示与服务端权威结算态。
8. 作为在 Antigravity 或其他支持子代理的驱动下工作的用户，我希望能在会话中展开只读的“子代理活动”面板查看各个并发子代理的角色与最新步骤，不被主对话流淹没。
9. 作为注重视觉一致性的 AssetIWeave 用户，我希望整个 Agent 工作台与「对话记录」「Skill 目录总览」保持 100% 一致的温润玻璃拟态质感、圆角标尺与胶囊分段控件，绝无生硬方角或割裂的第三方风格拼接。
10. 作为后续开发手机端/远端 Web（S10）的维护者，我希望整个工作台的所有状态管理、投影合并与交互组件只依赖 `Transport` 抽象接口，绝不直接调用任何 Tauri API，以便 S10 插入 `WebSocketTransport` 时直接复用全部核心 UI 与状态逻辑。

## Implementation Decisions

### 1. 桌面端薄传输胶水（`desktop`）
- 桌面 `AppState` 装配 `OrchestratorService`；在 `desktop` 新增独立 `orchestration` Tauri 命令域与命令基线登记，严格遵守薄胶水层原则（零业务逻辑）。
- 建立单通道有序事件转发桥，将 `EventSink` 的 `OrderedEventEnvelope` 推送至前端，并配合快照拉取命令支持窗口重载或丢帧后的确定性补帧。

### 2. 前端 `client-runtime` 投影状态层（`frontend/src/services/controlPlane/`）
- 严守 `AGENTS.md` 边界：业务组件严禁直调 `invoke(...)` 或 `listen(...)`，全部经由 `services/controlPlane/` 与 `Transport` 接口交互。
- 复刻 T3 Code `packages/client-runtime` 的状态收敛原则：
  - 维护按 `threadId` 索引的标准化投影缓存与当前已应用 `lastSequence`；
  - 每次发命令生成唯一 `CommandId` 并在收到服务端确认事件前维持乐观回执态，收到对应事件后幂等收敛；
  - 检测 `sequence` 断层时自动请求增量/全量快照对齐，彻底杜绝前端状态漂移；
  - 流式增量帧在渲染前做微批合并（按动画帧节流），守住高帧率体验。

### 3. 前端组件分层与 AssetIWeave UI 视觉红线
- 严格遵守 Foundation → Common → Domain 三层架构；严禁手写裸 HTML 按钮/输入框/遮罩弹窗；圆角强制使用 `rounded-xl`/`rounded-2xl` 与胶囊 `rounded-full`（严禁 `rounded-sm`/`rounded-md`）；分段切换器一律使用 `PillTabs`，弹窗一律使用 `DialogFrame`（底栏 `h-10` 标准按钮）。
- 彻底清理历史遗留的占位/Mock `agent-workspace` 与旧无用 `agent-session` 死代码（通过 `pnpm knip` 验证清零）。
- 所有界面文案补齐中英文国际化（i18n）与无障碍基础语义。

## Testing Decisions

- **什么构成好测试**：只验证前端工作台通过 `Transport` 接缝呈现的外部用户行为——包括初始化快照渲染、流式增量合并与断层补帧、乐观发送与幂等收敛、权限审批与问题面板交互、实例/模型切换与 Handoff/原地切换标识提示、Checkpoint 回滚确认与不可回滚禁用态、以及限流 `UsageLimit` 横幅与快捷切号引导。
- **测试接缝（Testing Seams）**：
  - **前端 `Transport` 黑盒测试接缝（Vitest）**：向工作台状态引擎与页面注入内存可控 `TestTransport`，模拟实时有序事件流、序号跳跃断层、审批请求、限流错误与多实例额度快照，断言渲染出的真实 DOM 交互与发出的标准命令；
  - **桌面命令与基线守卫接缝**：验证 `orchestration` Tauri 命令参数映射、命令基线同步及 `pnpm rust:clippy && pnpm rust:test`、`pnpm typecheck && pnpm test && pnpm build`、`pnpm knip`。
- **待测模块**：`desktop` `orchestration` 命令层、`frontend` `client-runtime` 投影引擎、`agent-workspace` 核心工作台组件与交互流程。
- **仓库先例（Prior Art）**：延续本仓库 `conversations` 与 `catalog` 页面的前端 Vitest 交互测试套、Controller 边界守卫与 ADR-0009 视觉参考系。

## Out of Scope

- 不在本 Spec 中实现 `remote-control` 后端 `axum` 服务（归属 S09）。
- 不在本 Spec 中实现 `WebSocketTransport` 与移动端 PWA 专属响应式布局（归属 S10）。
- 不在本 Spec 中实现自动限流移交池或 Team 多账号并行槽位 UI（归属 S11）。

## Further Notes

- 本 Spec 属于 **Wave 3（与 S09 完全并行，零文件交集！）**，依赖 S06 与 S07 完成。
- 完成后，桌面端已具备完整可日常主力使用的 T3 风格多账号 AI 编程工作台体验。
