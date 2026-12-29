# 研究记录 02 · 现有任务中心组件功能清单与耦合点

> 采集时间：2026-12-29 · 基线提交：`f9947247`（main）· 性质：事实清单，不做决策（决策见 `01-spec.md`）
> 行号对应采集当时的文件状态，代码演进后可能漂移；引用时以文件与符号名为准。

## 1. 组件结构分解

主文件 `frontend/src/components/tasks/TaskCenterModal.tsx` 共 1414 行。

| 区块 | 行号 | 职责 |
|---|---|---|
| imports | 1–56 | 图标、clsx、DialogFrame / ResizableColumns / EmptyState / ErrorBoundary / TruncatedText / Button / PillTabs / ToolbarSearch、useI18n、abbreviateHomePath、useTaskCenter、agent-session、agentSessionService、类型 |
| `TaskCenterModalProps`（导出） | 58–61 | `{ open: boolean; onClose: () => void }` |
| `FilterStatus` | 63 | `"all" \| "running" \| "completed" \| "failed"` |
| `TaskCenterModal`（导出，外壳） | 65–107 | `if (!open) return null`；内层 ErrorBoundary + 全中文 fallback（重试 / 关闭） |
| `TaskCenterModalContent` | 109–567 | context 解构 115–124；state 126–130；effect 132–134；`filteredTasks` 137–184；`selectedTask` 186–192；派生 194–197；`handleCancel` 199–207 / `handleRetry` 209–217 / `handleClearTerminal` 219–227；DialogFrame 229–292；ResizableColumns 293–301；左栏 303–449；右栏 452–563 |
| ├ 左栏工具区 | 305–328 | ToolbarSearch + PillTabs |
| ├ 左栏列表 | 331–448 | 空态 332–343；`data-testid="task-list"` 容器 345–349（`key={filterStatus}`）；任务行 350–445；底部进度轨 433–442 |
| ├ 右栏 | 452–563 | `ui-route-progress` 453–455；观察者分支 458–463；详情容器 465–552（`key={selectedTask.id}`）；阶段区 484–511；失败区 514–550；右栏空态 555–561 |
| `StageCard` | 569–1142 | state / refs 582–601；`handleStepsScroll` 603–609；自动滚底 effect 611–631；派生 632–635；导轨 + 节点 638–686；卡片 689–697；标题栏 700–727；note 730–738；进度条 741–769；失败面板 772–857；跳过项 860–896；活跃 Workers 899–990；步骤展开 993–1107；无步骤提示 1110–1121；指标 1124–1138 |
| `StageStatusBadge` | 1144–1196 | 7 分支（running / succeeded / partial_success / failed / canceled / skipped / default） |
| `calculateProgressPercent` | 1198–1209 | total 为 null → null；total ≤ 0 → 0；否则四舍五入百分比 |
| `ProgressTrackFill` | 1211–1229 | 确定态 width%；不确定态 `ui-indeterminate-bar` + `data-indeterminate="true"` |
| `TaskAgentSessionObserverProps` | 1231–1235 | sessionRef / taskTitle? / onBack |
| `TaskAgentSessionObserver` | 1237–1414 | 拉取 1250–1268；订阅 1270–1278；轮询 1280–1288；items 映射 1297–1300；recipientTitle 1302–1309；容器 1316；返回按钮 1323；loading 1354；error 1362；AgentSessionWorkspace 1368–1409；testIdPrefix 1400 |

配套文件：

- `TaskDetailSummaryHeader.tsx`（476 行）：props 16–23；`SummaryEntry` 25–29；`RESOURCE_POOL_LABELS` 31–36；`formatResourcePoolLabel` 38–43；`formatShortTaskId` 45–48；`formatTimeRangeDuration` 50–61；`TaskShortIdChip` 63–136；主组件 141–476（派生 149–171；summaryEntries 172–211；inlineOutcomeSummary 213–219；tooltip 221–244；category / time 246–274；阶段百分比 276–292；渲染 294–475）。
- `taskPresentation.tsx`（186 行）：`normalizeTaskKindKey` 19–21；`TASK_KIND_LABELS` 23–40；`formatTaskCategoryLabel` 42–60；`TaskStateBadge` 62–141；`TaskKindIcon` 143–170；`formatDuration` 172–176；`formatTimeShort` 178–186。

## 2. 功能清单（★ = 依赖后端字段）

**左栏**

- 搜索（ToolbarSearch，匹配 title / id / category / kind 及友好分类名，大小写不敏感）★（137–184、306–312）
- 4 个筛选 Tab（all / running / completed / failed）★（141–163、315–327）
- 任务行：图标容器、标题、分类 · 开始时间 · 内联百分比（仅 running / cancelling）、状态徽章、ChevronRight、底边 2.5px 进度轨 ★（350–445）
- 空态两套文案（无匹配 / 无任务）（332–343）
- 无分页、无虚拟化，全量 `map`（350）
- 「清理已结束」按钮在**底栏**（258–276），不在左栏

**右栏**

- 摘要头（`TaskDetailSummaryHeader`）：kind 图标、标题、状态徽章（带 summary tooltip）、分类 chip、资源域 chip、时间区间 chip（tooltip 含开始 / 结束 / 总耗时）、短 ID chip（点击复制完整 ID，1.5s 反馈）、取消 / 重试按钮、指标条（无指标时显示「等待阶段指标上报...」）、执行进度 + 内联 outcome 摘要 + 进度条 ★
- 阶段流水线时间线：标题 + 阶段数、导轨竖线 + 节点圆徽（5 态）、空态「该任务尚未上报阶段划分」（484–511）
- StageCard 元素：阶段名 + 耗时 chip + `StageStatusBadge` + 「查看执行现场」按钮（仅当 `agentSessionRef` 存在）★；note 单行槽位 ★；数值进度条（current / total、百分比；total 未知时「N 项处理中」/「处理中...」+ `--`）★；阶段内联失败面板（错误码、可重试 / 致命异常、时间戳、message、path / identity + 复制）★；无 failures 但 status=failed 的兜底面板 + task 级 errorSummary ★；跳过项分组（reasonCode + count + samples）★；活跃 Workers 定高 `h-28` 滚动盒（workerId、current / total、operation、path 槽位 + 复制、空态文案、DAG 标签）★；步骤日志展开 / 收起（默认折叠；running 折叠态显示最新步骤预览；展开后 `h-56` 滚动列表；失败步骤高亮；detail 原生 title）★；无步骤提示；阶段指标 chips ★
- 失败与审计留痕区（task 级 failures：code、stage、message、path）★（514–550）
- Agent 现场观察者（`TaskAgentSessionObserver`）：返回按钮、标题、「只读观察模式」、终态「任务阶段已归档」、loading、error、AgentSessionWorkspace（capabilities 仅 copy / openArtifact 为 true、disabled + isReadOnly、testIdPrefix、unavailable 文案分支）
- 右栏空态 EmptyState（555–561）

**顶栏 / 底栏**：DialogFrame title / description / icon / closeLabel（i18n）；底栏左侧 running / failed / all 计数 ★，右侧「清空已完成」+「关闭」（235–287）

**动作**：取消（`capabilities.cancellable` 且 running / pending）、重试（`capabilities.retryable` 且 failed / outcome=failure）、清空已结束（`clearTerminal()` 无参）；统一 `actionBusy` 互斥（199–227、371–397、258–276）

**可拖拽分栏**：`ResizableColumns` columns = `[{ defaultWeight .29, max 50%, min 22% }, { defaultWeight .71, min 50% }]`，`scrollBarMode="auto"`，`storageKey="assetiweave.taskCenterColumns.v1"`（293–301）。持久化在 ResizableColumns 内部：优先 `settings.columnLayouts[storageKey]`（SQLite），旧 localStorage 权重自动迁移。

**错误边界 / 空态 / 骨架屏**：双层 ErrorBoundary（组件内 69–105 + AppLayout 275）；三处空态；无骨架屏，仅 observer loading 与 `ui-route-progress` 顶条。

## 3. 状态与数据流

- useState：`filterStatus`、`searchQuery`、`actionBusy`、`viewingSessionRef`（126–130）；StageCard：`expanded`、`copied`（582–583）；Observer：`result`、`loading`、`error`（1242–1244）；`TaskShortIdChip`：`copied`（68）
- useMemo：`filteredTasks`（137）、`selectedTask`（186）、`timelineItems`（1297）、`recipientTitle`（1302）
- useEffect：selectedTaskId 变化清空观察者（132–134）；StageCard 步骤自动滚底（611–631）；Observer 拉取 + 订阅 + `setInterval(1500)`（1246–1295）；`TaskShortIdChip` 定时器清理（71–77）
- ref：`stepsContainerRef`、`isNearBottomRef`（阈值 24px）、`prevExpandedRef`、`prevStepsLengthRef`（598–601）；`timerRef`（69）
- 事件订阅：弹窗**不直接订阅** `task-updated`；由 `TaskCenterProvider` 订阅并写入 query cache。轮询：Provider 有活跃任务 1500ms / 否则 8000ms。Observer 订阅 `subscribeAgentSessionUpdated` + 1500ms 轮询（终态 / unavailable 跳过）
- Context 耦合字段（115–124）：`tasks`、`selectedTaskId`、`setSelectedTaskId`、`cancelTask`、`retryTask`、`clearTerminal`、`activeCount`、`failureCount`。**未使用**：`activeTasks`、`terminalTasks`、`selectedTask`、`refresh`、`currentNotification`、`dismissNotification`、`suppressTaskNotification`
- 无乐观更新；选中态存 context（跨关闭保留），筛选 / 搜索 / 展开 / 复制态 / 观察者态 / 滚动位置均为组件本地（关闭即丢）
- 双份选中逻辑：Provider `selectedTask`（全量 tasks）vs 弹窗 `selectedTask`（filteredTasks）

## 4. data-testid / aria-label / role

`TaskCenterModal.tsx`：`task-list`(347)、`task-row-progress-rail-${task.id}`(438)、`task-detail-timeline-scroll`(481)、`task-stage-view-session-${stage.id}`(717)、`stage-note-${stage.id}`(734)、`stage-progress-${stage.id}`(744)、`stage-activities-${stage.id}`(902)、`stage-activities-container-${stage.id}`(915)、`stage-activity-path-slot-${workerId}`(954)、`stage-steps-wrapper-${stage.id}`(996，**与 1115 重复使用同一 id**)、`stage-latest-step-preview-${stage.id}`(1022)、`stage-steps-list-${stage.id}`(1048)、`task-agent-session-observer`(1316)、`task-observer-back-btn`(1323)、`task-observer-loading`(1354)、`task-observer-error`(1362)、`testIdPrefix="task-agent-observer"`(1400)

aria：`aria-label={title · progress.note}`(356–360)、`aria-pressed={isSelected}`(361)、`data-selected`(366)、`aria-hidden` 进度轨(436)、`aria-label="复制路径/标识"` + `title`(823 / 829)、`aria-label="复制路径"` + `title`(962 / 966)、`title={step.detail}`(1089)

`TaskDetailSummaryHeader.tsx`：`task-detail-id-chip`(121)、`task-detail-summary-header`(297)、`task-detail-meta-row`(332)、`task-detail-time-range`(354)、`task-detail-metrics-strip`(404)、`task-detail-outcome-summary`(449)、`task-detail-progress-fill`(469)；动态 aria-label「已复制任务 ID / 复制任务 ID {id}」(119)

role：`separator`（ResizableColumns）、`tooltip`（TruncatedText / LazyTooltip）、`scrollbar`（ResizableColumns）、`dialog`（DialogFrame）

测试断言还依赖 className：`truncate`、`shrink-0`、`text-status-conflict`、`bg-status-conflict`、`bg-status-create`、`bg-status-remove`。

## 5. i18n 使用

走 `t()`（zh / en 均有）：`common.close`、`tasks.page.title`、`tasks.page.description`、`tasks.filter.all/running/completed/failed`、`tasks.action.clearCompleted/cancel/retry`、`tasks.search.placeholder`、`tasks.empty.title/description/noMatch/select`、`tasks.section.stages`、`tasks.section.failures`

已定义但未被使用：`tasks.page.eyebrow`、`tasks.action.clear`、`tasks.section.activities`、`tasks.section.metrics`

硬编码中文示例（`TaskCenterModal.tsx`）：73 / 77 / 81 / 89 / 97（错误边界）、495、535、543、707、723、758–759、778、801、823 / 829、849、865、883、888、907、910、919、962 / 966、1014–1015、1044、1057 / 1060、1118、1150–1192（徽章）、1329、1333、1336、1344、1357、1384–1385、1396、1405。
`TaskDetailSummaryHeader.tsx`：32–35、111、119、176 / 184 / 199、251–252、263 / 266 / 270、343、422、431。
`taskPresentation.tsx`：24–39、48–53、80 / 88 / 97 / 106 / 115 / 124。

## 6. 反模式与债务

- **嵌套滚动容器 4–5 层**：ResizableColumns viewport `overflow-x-auto` → 左栏 `overflow-y-auto`(331) / 右栏 timeline `overflow-y-auto`(480) → Workers `h-28 overflow-y-auto`(914) → 步骤 `h-56 overflow-y-auto`(1047)
- **三套进度口径**：任务行 = task.progress(352)；阶段 = stage.progress(591)；摘要头 = 完成阶段数 / 总阶段数(276–283)
- `overflow-anchor:auto` 硬写在 timeline(480)
- 固定高度槽位防抖：`h-5` / `h-4` / `h-7` / `h-28` / `h-56`、`min-h-[68px]`、`h-[2.5px]`、`max-w-[420px]`、`max-w-[40%]`、`size-4.5`、`text-[11px]`、`w-2/5`
- `!min-w-0` important 覆盖(308)
- 原生 `title` 代替 tooltip：829、966、1089
- 失败步骤识别靠中英文字符串匹配(1056–1061)
- 复制反馈 `setTimeout` 无清理，卸载后仍 setState(585–589)；`TaskShortIdChip` 却有清理(71–77)
- Observer 轮询 effect 依赖仅 `[sessionRef]`，闭包读旧 `result`(1280–1288)
- index 作 key：失败项(528 / 786)、跳过组 `reasonCode-idx`(876)、步骤(1070)；阶段 key fallback `stage.id || stage-${idx}`(503)
- `key={filterStatus}`(348) / `key={selectedTask.id}`(467) 强制重挂载以触发 `ui-view-transition`
- 筛选口径重叠：partial_success 同时落入 completed(148–154) 与 failed(155–162)
- 底栏「全部」用 `tasks.length` 而非 `filteredTasks.length`(253)
- `clearTerminal(taskId?)` 支持单任务但 UI 只调无参(219–227)
- 关闭即卸载（66），本地态全丢
- 无虚拟化 / 分页
- 组件内 ErrorBoundary fallback 全硬编码中文且尺寸写死 `h-[400px] w-[90vw]`

## 7. 外部耦合点

- **importers**：仅 `layouts/app/AppLayout.tsx:43–47`（lazy）+ 两个测试
- **挂载**：AppLayout 274–283 —— `storeTaskCenterOpen` 为真时渲染，外层再包 ErrorBoundary + Suspense
- **props 契约**：`{ open, onClose }`；`open` 在 content 内声明但未使用（109–114）
- **导出名**：`TaskCenterModal`、`TaskCenterModalProps`
- **仅被弹窗使用的导出**（重写后易变 unused）：`TaskDetailSummaryHeader`；`taskPresentation` 的 5 个导出只被这两个文件引用
- **开关状态**：`store/ui/appUiStore.ts` `taskCenterOpen`(34)、`setTaskCenterOpen`(55 / 123)、初值 false(75)；`TaskNotificationBubble.tsx:25–27` 读它抑制气泡
- **Provider 挂载**：`app/AppProviders.tsx:59–66`
- **依赖组件 / 服务**：DialogFrame、ResizableColumns、EmptyState、ErrorBoundary、TruncatedText、Button、PillTabs、ToolbarSearch、`components/agent-session`（AgentSessionWorkspace、mapSessionItemSnapshotToView）、`services/agentSessionService`（getAgentSession、subscribeAgentSessionUpdated）、`types/agentSession`（isAgentSessionAvailable）、`utils/path`（abbreviateHomePath）
- **测试 mock 面**：两个测试都整体 mock `useTaskCenter`（8 个字段），并 mock `agentSessionService`；重写若新增 context 字段依赖会直接打破现有 mock

## 8. 重写最易漏掉的能力

1. `ResizableColumns` 的 `storageKey="assetiweave.taskCenterColumns.v1"` 持久化 + 列宽 22% / 50% 约束
2. StageCard 的定高槽位设计（running 态 note / 进度 / Workers 常驻、0→N→0 不卸载）——防布局抖动的关键
3. 步骤列表自动滚底 + `isNearBottom` 24px 阈值 + 首次展开仅 running 才滚底
4. 三处复制反馈（失败 path / identity、worker path、任务短 ID）1.5s Check 态
5. 驼峰 / 下划线双字段兼容遍布全文（`startedAt ?? started_at`、`currentActivities ?? current_activities`、`agentSessionRef ?? agent_session_ref`、`reasonCode ?? reason_code`、`durationMs ?? duration_ms` 等）
6. 不确定进度态 `ui-indeterminate-bar` + `data-indeterminate` + total ≤ 0 → 0%
7. 观察者只读能力矩阵（仅 copy / openArtifact 为 true）+ unavailable / 终态文案分支 + 终态停轮询
8. 双层 ErrorBoundary（外层 onReset 关闭弹窗）
9. 部分成功 / 失败 / 跳过在两套徽章（TaskStateBadge vs StageStatusBadge）里的不同颜色口径
10. 搜索同时匹配原始 category 与友好分类名；筛选里 partial_success 的双重归属
11. 现有测试对 `stage.id` 拼 testid、`role="tooltip"`、`role="separator"`、具体 className 的强依赖
12. 关闭即卸载导致的「选中态在 context 保留、筛选 / 搜索 / 展开态丢失」这一隐含行为
13. `stage-steps-wrapper-${stage.id}` 在有 / 无步骤两条分支上重复使用同一 testid
14. 底栏「清空已完成」在全部任务仍活跃时禁用的判定（259–268）
