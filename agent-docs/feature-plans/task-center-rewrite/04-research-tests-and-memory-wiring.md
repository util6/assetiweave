# 研究记录 04 · 测试义务、memory 前端接线与 Agent 现场能力

> 采集时间：2026-12-29 · 基线提交：`f9947247`（main）· 性质：事实、签名与行号，不做决策（决策见 `01-spec.md`）
> 路径除特别说明外均相对 `frontend/src/`；行号对应采集当时的文件状态。

## 1. 任务中心相关测试

### `components/tasks/TaskCenterModal.test.tsx`（2011 行 / 65KB，1 个 describe，29 个 it，无快照）

- mock：仅 `app/backgroundTasks/TaskCenterProvider`（26–44，`useTaskCenter` 返回 tasks / activeTasks / terminalTasks / selectedTaskId / setSelectedTaskId / cancelTask / retryTask / clearTerminal / activeCount / failureCount）。**未 mock agentSessionService**，走真实模块（jsdom 下 `isTauriRuntime=false`）。全局 stub localStorage / navigator / ResizeObserver（50–62）
- 依赖的 data-testid：`task-list`、`task-row-progress-rail-${id}`、`task-detail-summary-header`、`task-detail-timeline-scroll`、`task-detail-outcome-summary`、`task-detail-meta-row`、`task-detail-time-range`、`task-detail-metrics-strip`、`task-detail-progress-fill`、`task-detail-id-chip`、`stage-note-*`、`stage-progress-*`、`stage-activities-container-*`、`stage-activity-path-slot-*`、`stage-steps-wrapper-*`、`stage-latest-step-preview-*`、`stage-steps-list-*`
- 依赖的 role / 文本：button pressed=true/false、separator name /调整分栏宽度/、tooltip、placeholder /搜索/、按钮名 取消任务 / 清空已完成 / 关闭 / 查看详细流程 (N 个子节点步骤) / 收起流程明细 / 复制路径 / 复制路径/标识；硬编码中文文案（"任务中心""活跃 Workers (N)""耗时: 1.5s""该任务尚未上报阶段划分""暂无子节点明细步骤记录""阶段异常报错 (1)""已跳过项目分组 (1)""执行进度""等待阶段指标上报..." 等）
- **结构耦合（重写必然要改）约 12–15 个 it**：conversation-row + data-selected + `main .ui-view-transition`（397–428）；separator id `separator-1` / `#column-0` / `#column-1` / `#resizable-group-assetiweave\.taskCenterColumns\.v1`（566–583）；summaryHeader / timeline 的 shrink-0、flex-1、min-h-0、overflow-y-auto 且互不包含（788–886）；行 `min-h-[68px]` + overflow-hidden、进度轨 absolute / bottom-0、`data-indeterminate`（888–988、1568–1618）；steps 容器 `h-56` 且不含 max-h-64（1144–1287）；`h-5` note 槽位、`h-28` workers 容器、`h-7` 指标条带、`max-w-[40%]` + truncate、`rounded-full` / `duration-200` / `hover:-translate-y-px`、status-conflict / status-remove 语义色、`tabular-nums`、`ui-scrollbar-none`、禁止原生 title（1289–1488、1620–1764、1847–2010）
- **行为契约（应保留）约 10 个 it**：open=false 不渲染（200）；点击行 → setSelectedTaskId（224）；关键词 / 状态过滤（237、254）；cancelTask / clearTerminal / onClose 调用（271、287、303）；纯 camelCase 兼容（315）；stages / activities 为 null 不白屏（367）；终态常驻阶段 + steps 展开回放（457）；失败时屏蔽「执行结果」（645）；小写 kind + skipped 分组（707）；pending vs running + 资源域（756）；steps 默认折叠 / 手动展开（990）；滚动仅在贴近底部时跟随（1144）；total=0 → 0% 非 NaN（1568）；短 ID 复制（1847）

### `components/tasks/TaskCenterModal.observer.test.tsx`（405 行 / 11KB，5 个 it，无快照）

- mock TaskCenterProvider（34）+ `services/agentSessionService` 的 getAgentSession / subscribeAgentSessionUpdated（54–58）
- 断言：阶段无 agentSessionRef → 无按钮，有则 `task-stage-view-session-${stage.id}` 且文案「查看执行现场」（204–220）；点击后出现 `task-agent-session-observer`、「只读观察模式」、getAgentSession 以 `{ sessionRef }` 调用、渲染 AgentSessionWorkspace 内容、返回按钮 `task-observer-back-btn`（222–262）；unavailable → `task-agent-observer-unavailable` + 「该阶段执行现场已过期」（264–288）；project memory 场景（290–376）；自定义 reason 原文（378–404）
- 属行为契约，仅 testid 命名与文案绑定

### `components/tasks/TaskNotificationBubble.test.tsx`（362 行 / 11.7KB，13 个 it）

- 与弹窗的耦合点仅 2 处：点击气泡 → `setSelectedTaskId("task-1")` + dismiss + `useAppUiStore.taskCenterOpen === true`（156–163）；`taskCenterOpen=true` 时 `container.firstChild` 为 null（229–233，实现见 TaskNotificationBubble.tsx:27）

### `app/backgroundTasks/TaskCenterProvider.test.tsx`（435 行 / 12.6KB，6 个 it）

- 全部为 provider 行为契约，**不依赖弹窗 DOM**，重写弹窗不受影响（除非改 provider 接口）

## 2. memory 与任务中心的前端接线现状

- **挂载**：`app/AppProviders.tsx:12` import，`:56` `<MemoryTaskProvider>` 包裹 SkillBackupProvider > CatalogTaskProvider > TaskCenterProvider（56–69），即位于 TaskCenterProvider **外层**
- **`useMemoryTasks` 消费方**：`components/memory/recent/useMemoryRecentController.ts:3,127`（tasks / cancelTask / refresh）；`components/settings/GlobalSettingsDialog.tsx:155,345`（tasks + refresh）
- **`MemoryTaskProvider.tsx`**（114 行）：queryKey `taskKeys.resource("memory")`（15 / 35），queryFn `listMemoryPublicTasks(true)`（16），staleTime 1000，refetchInterval 运行 1000 / 空闲 10000（40–50），TaskEventBridge 订阅 `subscribeMemoryTasks`（55–58）；`useMemoryTasks()` 返回 `{ cancelTask, refresh, retryTask, task: tasks[tasks.length - 1] ?? null, tasks, publicTasks }`（100–107）；upsertTask 按 started_at 排序（110–114）
- **`MemoryRecentWorkspace.tsx`**：百分比计算 206–211；`activeProgressStrip` 定义 304–333（`data-testid="memory-cognition-progress-bar"` 307、`role="status"` 308、Loader2 + note / 生成中文案 310–313、百分比条 314–321、**取消按钮 → handleCancelMemoryTask** 322–331）；渲染位置 418（空态 actions 内）与 526（右侧列表 header 内）；`runsDrawerOpen` state 165；工具栏 `onOpenRunsDrawer` 354；`MemoryRunsDrawer` 渲染 621–629
- 取消实现：`useMemoryRecentController.ts:319-334`（`cancelTask(activeMemoryTask.id)` + notify.info `memory.recent.cancelledNotice`，失败 notify.error）；activeMemoryTask 选取 128–137（pending / running / cancelling）
- **`MemoryRunsDrawer.tsx`**（491 行）依赖：`app/query/orchestrationQueries`（orchestrationKeys / orchestrationRunDetailQueryOptions / orchestrationRunsQueryOptions，71–89，capabilityId 固定 `"memory.cognition"`、limit 20）；`services/memory` 的 retryFailedMemoryCognitionRun / retryMemoryCognitionSession（17–20）；`services/orchestration` 的 cancelOrchestrationRun（21）；失效 memoryKeys.backlogPrefix / recentPrefix + orchestrationKeys.root（137–144）；`memoryRunsHelpers`（33–44）；`MemoryRunsSkippedSection`（45）；props 48–54；取消逻辑 180–218（先 onCancelActiveTask 再 cancelOrchestrationRun，容忍含 cancel / terminal / already 的错误）
- **`services/memory.ts` 任务 / 运行相关签名**：`subscribeMemoryTasks(listener): Promise<() => void>`（25，事件 `memory-task-updated`）；`listMemoryPublicTasks(activeOnly = false): Promise<MemoryTaskView[]>`（194）；`getMemoryPublicTask(taskId)`（203）；`cancelMemoryPublicTask(taskId)`（213）；`retryMemoryPublicTask(taskId)`（222）；`retryMemoryCognitionSession(sessionId, { noSync? })`（167）；`retryFailedMemoryCognitionRun(runId)`（180）；`rebuildMemoryScope(scope, options)`（128）；`getMemoryCognitionBacklog(projectSlug?)`（151）
- **`services/orchestration.ts`**：`listOrchestrationRuns(params: RunListParams = {}): Promise<CapabilityRunRecord[]>`（18）；`getOrchestrationRun(runId): Promise<CapabilityRunDetail | null>`（34）；`cancelOrchestrationRun(runId): Promise<CapabilityRunRecord>`（49）
- **任务中心当前是否展示 memory**：`components/tasks` 下只有 `taskPresentation.tsx:32`（kind memory → 「记忆生成」）与 `:154`（Brain 图标），**无任何 memory 专属 UI / 数据源**；TaskCenterModal 不引用 MemoryTaskView / orchestration / memory services。memory 只以通用 `TaskView(kind=memory)` 出现；`MemoryTaskView` 是独立通道，仅 Memory 页与 GlobalSettingsDialog 消费

## 3. 现有 Agent 现场能力

- **`components/agent-session/index.ts`（15 行）导出**：AgentSessionWorkspace、AgentSessionHeader、AgentSessionTimeline、AgentSessionItem、AgentSessionComposer、useAgentSessionAutoScroll、isNearTimelineBottom；类型 AgentSessionWorkspaceProps / HeaderProps / TimelineProps / ItemProps / ComposerProps；`mapSessionItemSnapshotToView`
- **AgentSessionWorkspace props**：`types/agentSession.ts:264-296`（capabilities、items、recipientTitle、model、status、restoreState、draft、disabled、canSend、isExecuting、placeholder、emptyTitle / Description / Icon、submitLabel、stopLabel、onSend / onStop / onInterrupt / onQueue / onDraftChange、headerActions、composerExtra、timelineExtra、activityDependencyKey、sessionResetKey、testIdPrefix、className、unavailable、unavailableDescription、isReadOnly）；实现 `AgentSessionWorkspace.tsx:11-43`；testid `${testIdPrefix}-workspace`（82）、`${testIdPrefix}-unavailable`（98）；`capabilities.send=false` 时不渲染 composer（124）
- **`services/agentSessionService.ts`**：`getAgentSession(params: AgentSessionGetParams): Promise<AgentSessionGetResult>`（13，invoke `agent_session_get`；非 Tauri 返回 `{ state: "unavailable", reason: "notFoundOrExpired" }`）；`subscribeAgentSessionUpdated(sessionRef, callback): Promise<() => void>`（27，监听 `agent-session-updated`，按 sessionRef.value 过滤）
- **`types/agentSession.ts`**：`AgentSessionRef { schemaVersion: number; value: string }`（7–10）；`AgentSessionGetResult = AgentSessionUnavailableView | AgentSessionView`（85–86）；`AgentSessionUnavailableView { schemaVersion, sessionRef, state: "unavailable", reason: string }`（57–62）；`AgentSessionView`（64–83：executionId、purpose、mode、tenantId、agent{id, displayName, model, protocol}、context{memoryScope, memoryJobId, taskId}、state、terminal、capabilities、revision、eventCount、items、retention、startedAt、updatedAt、finishedAt）；`isAgentSessionAvailable`（88）；`DEFAULT_OBSERVER_CAPABILITIES`（122）
- **TaskCenterModal 中的触发与挂载**：`viewingSessionRef` state 129–130，selectedTaskId 变化即复位 132–134；挂载在右栏 `<main>` 内，`selectedTask` 存在且 `viewingSessionRef` 非空时**整体替换**详情区（457–463）；按钮触发条件 = `stage.agentSessionRef ?? stage.agent_session_ref` 存在（635），渲染 714–725（testid `task-stage-view-session-${stage.id}`、文案「查看执行现场」）；组件本体 1231–1414

## 4. 「记忆认知」UI 的前端数据源缺口（按视图）

- **批次流水**：可得 `CapabilityRunDetail.tasks[]`（`types/orchestration.ts:44-56`：id / runId / taskKey / ordinal / status / cursorJson / payloadJson / errorCode / errorMessage / createdAt / updatedAt），经 `orchestrationRunDetailQueryOptions(runId)`。**缺 runId 关联**：`TaskView`（`types/taskCenter.ts:153-187`）无 runId / capabilityId 字段，只有 `metadata?: Record<string, unknown>`（184）与 `result?: unknown`（177）；`MemoryTaskView` 只有 `detail: Record<string, unknown>`（`types/memory.ts:195`），无契约保证含 runId
- **现场（Agent session）**：字段齐备且已有链路——`TaskView.agentSessionRef / agent_session_ref`（182–183）、`TaskStageView.agentSessionRef`（105–106），`normalizeTaskView` 会用首个带 ref 的 stage 回填任务级（318–323）。**缺**与 run / 批次的一对一映射（context 只有 taskId / memoryJobId / memoryScope，无 runId / attemptId）
- **运行记录**：`CapabilityRunRecord`（29–42：id / capabilityId / status / triggerKind / providerInstanceId / modelId / summaryJson / errorCode / errorMessage / createdAt / updatedAt / finishedAt）、`CapabilityRunAttemptRecord`（58–73：attemptNo / modelId / structuredOutputMode / stopReason / repairCount / elapsedMs / usageJson / errorCode / errorMessage）、`CapabilityRunGateRecord`（75–86）全部可得。**缺** TaskView / MemoryTaskView 侧的 runId；token / 耗时需自行解析 usageJson（`memoryRunsHelpers.aggregateAttempts:113`）
- **动作**：`cancelOrchestrationRun(runId)`、`retryFailedMemoryCognitionRun(runId)`、`retryMemoryCognitionSession(sessionId)`、`cancelMemoryPublicTask / retryMemoryPublicTask` 均已存在；但 `TaskCenterProvider` 的 cancelTask / retryTask 走 `taskCenterService`（TaskCenterProvider.tsx:412-429），与 `MemoryTaskProvider` 的 memory 通道（MemoryTaskProvider.tsx:74-94）**不是同一套**
- **进度**：`TaskView.progress`（168）+ stages[].progress / steps 可得；`MemoryTaskView.progress`（current / total / note，176–180）可得但**无 stages / steps**

## 5. 通知双轨契约与任务中心的耦合

- **`suppressTaskNotification`**：接口 TaskCenterProvider.tsx:146；实现 175–177；消费 330–355（终态时若被 suppress 则跳过 enqueueNotification 并清除标记）。调用方：ConversationSearchProvider.tsx:342、360；`hooks/conversations/useWebAccounts.ts:107、126`
- **`taskInvalidationRegistry`**：TaskCenterProvider.tsx:26 import、357–362（终态且 change_class / changeClass !== "cosmetic" 时 trigger）；注册表 `taskInvalidationRegistry.ts:180-271`；`MEMORY_TASK_KEYS = ["memory", "memory/recent", "memory/rebuild", "memory/pipeline"]`（50–55）；`invalidateMemoryQueries`（128–140，失效 memory 域但保留 `recallSession`）；注册 286–288。动态注册方：CatalogTaskProvider.tsx:98、AcpProvidersView.tsx:188-189、useProviderTaskProgress.ts:69、useAccountActions.ts:69、UsageDashboardPage.tsx:136、ModelManagementSettingsPanel.tsx:213
- **气泡 ↔ 弹窗**：`TaskNotificationBubble.tsx:23-38`（`useOptionalTaskCenter`；`taskCenterOpen` 为 true 或无通知时 return null）；onSelect 78–108（conversationcontentsearch 走路由 + 搜索弹窗，否则 `setSelectedTaskId` + `setTaskCenterOpen(true)`）；气泡挂载 `router/routeTree.tsx:513`，弹窗挂载 `layouts/app/AppLayout.tsx:277-281`；入队规则 TaskCenterProvider.tsx:248-307（队列上限 3、id = `${task.id}-${task.revision}`、durationMs 4000 / 8000 / 空跑 ≥ 12000、`settings.showTaskNotifications === false` 不入队）
