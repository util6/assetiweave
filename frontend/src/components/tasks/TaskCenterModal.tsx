import { useEffect, useMemo, useState } from "react";
import { AlertCircle, ListTodo, RotateCcw } from "lucide-react";
import { DialogFrame } from "../foundation/DialogFrame";
import { ResizableColumns } from "../layout/ResizableColumns";
import { EmptyState } from "../foundation/EmptyState";
import { ErrorBoundary } from "../foundation/ErrorBoundary";
import { PillTabs, type PillTabItem } from "../common/PillTabs";
import { Button } from "../ui/button";
import { Badge } from "../foundation/Badge";
import { useI18n } from "../../i18n/I18nProvider";
import { useTaskCenter } from "../../app/backgroundTasks/TaskCenterProvider";
import type { AgentSessionRef } from "../../types/agentSession";
import { isActiveTaskState, type TaskView } from "../../types/taskCenter";
import { TaskCenterQueue, isAttentionTask } from "./TaskCenterQueue";
import { TaskCenterSummary } from "./TaskCenterSummary";
import { TaskCenterLanes, type TaskInspectorTarget } from "./TaskCenterLanes";
import { TaskCenterInspector } from "./TaskCenterInspector";
import { TaskCenterSessionView } from "./TaskCenterSessionView";
import { projectTaskTopology } from "./taskTopology";
import { formatResourcePoolLabel } from "./taskPresentation";

export interface TaskCenterModalProps {
  open: boolean;
  onClose: () => void;
}

type DetailView = "topology" | "scene";

function isSameInspectorTarget(
  a: TaskInspectorTarget | null,
  b: TaskInspectorTarget,
): boolean {
  if (!a || a.kind !== b.kind) return false;
  if (a.kind === "lane" && b.kind === "lane") {
    return a.laneKey === b.laneKey;
  }
  return true;
}

function collectSessionRefs(task: TaskView): AgentSessionRef[] {
  const refs: AgentSessionRef[] = [];
  const seen = new Set<string>();
  const push = (ref?: AgentSessionRef | null) => {
    if (!ref?.value || seen.has(ref.value)) return;
    seen.add(ref.value);
    refs.push(ref);
  };
  push(task.agentSessionRef ?? task.agent_session_ref);
  for (const stage of task.stages ?? []) {
    push(stage.agentSessionRef ?? stage.agent_session_ref);
  }
  return refs;
}

/** 底栏资源域槽位：只展示运行/排队计数与调度规则，不镜像后端容量常量（避免重复真相源）。 */
function ResourcePoolFooter({ tasks }: { tasks: TaskView[] }) {
  const { t } = useI18n();
  const pools = useMemo(() => {
    const usage = new Map<string, { running: number; queued: number }>();
    for (const task of tasks) {
      const pool = task.resourcePool ?? task.resource_pool;
      if (!pool || pool === "unbounded") continue;
      if (!isActiveTaskState(task.state)) continue;
      const entry = usage.get(pool) ?? { running: 0, queued: 0 };
      if (task.state === "pending") {
        entry.queued += 1;
      } else {
        entry.running += 1;
      }
      usage.set(pool, entry);
    }
    return [...usage.entries()];
  }, [tasks]);

  return (
    <div
      className="flex min-w-0 flex-wrap items-center gap-2 text-caption text-on-surface-variant"
      data-testid="task-footer-pools"
    >
      {pools.length > 0 ? (
        <>
          <span>{t("tasks.footer.pools")}</span>
          {pools.map(([pool, entry]) => (
            <Badge key={pool} tone={entry.queued > 0 ? "conflict" : "neutral"}>
              {formatResourcePoolLabel(pool, (key) => t(key)) ?? pool}
              <span className="ml-1 font-mono tabular-nums">
                {entry.queued > 0
                  ? t("tasks.footer.poolSlotQueued", {
                      running: entry.running,
                      queued: entry.queued,
                    })
                  : t("tasks.footer.poolSlotRunning", {
                      running: entry.running,
                    })}
              </span>
            </Badge>
          ))}
        </>
      ) : null}
      <span className="text-code-xs text-outline">
        {t("tasks.footer.poolPolicyHint")}
      </span>
    </div>
  );
}

function TaskCenterModalContent({ onClose }: { onClose: () => void }) {
  const { t } = useI18n();
  const taskCenter = useTaskCenter();
  const tasks = useMemo(() => taskCenter.tasks ?? [], [taskCenter.tasks]);
  const selectedTaskId = taskCenter.selectedTaskId;
  const setSelectedTaskId = taskCenter.setSelectedTaskId;
  const cancelTask = taskCenter.cancelTask;
  const retryTask = taskCenter.retryTask;
  const clearTerminal = taskCenter.clearTerminal;

  const [actionBusy, setActionBusy] = useState(false);
  const [detailView, setDetailView] = useState<DetailView>("topology");
  const [inspectingTarget, setInspectingTarget] =
    useState<TaskInspectorTarget | null>(null);
  const [sceneSessionRef, setSceneSessionRef] =
    useState<AgentSessionRef | null>(null);

  const selectedTask = useMemo(() => {
    if (selectedTaskId) {
      const found = tasks.find((task) => task.id === selectedTaskId);
      if (found) return found;
    }
    return tasks[0] ?? null;
  }, [selectedTaskId, tasks]);

  const effectiveTaskId = selectedTask?.id ?? null;

  // 实际选中任务变化时复位本地视图状态（选中态本身存 context，跨关闭保留）。
  useEffect(() => {
    setDetailView("topology");
    setInspectingTarget(null);
    setSceneSessionRef(null);
  }, [effectiveTaskId]);

  const topology = useMemo(
    () => projectTaskTopology(selectedTask?.stages),
    [selectedTask],
  );

  const runningCount = useMemo(
    () =>
      tasks.filter(
        (task) => task.state === "running" || task.state === "cancelling",
      ).length,
    [tasks],
  );
  const queuedCount = useMemo(
    () => tasks.filter((task) => task.state === "pending").length,
    [tasks],
  );
  const attentionCount = useMemo(
    () => tasks.filter(isAttentionTask).length,
    [tasks],
  );

  const handleCancel = async (task: TaskView) => {
    if (actionBusy || !task.capabilities?.cancellable) return;
    setActionBusy(true);
    try {
      await cancelTask(task.id);
    } finally {
      setActionBusy(false);
    }
  };

  const handleRetry = async (task: TaskView) => {
    if (actionBusy || !task.capabilities?.retryable) return;
    setActionBusy(true);
    try {
      await retryTask(task.id);
    } finally {
      setActionBusy(false);
    }
  };

  const handleClearTerminal = async () => {
    if (actionBusy) return;
    setActionBusy(true);
    try {
      await clearTerminal();
    } finally {
      setActionBusy(false);
    }
  };

  const allTaskStages = useMemo(
    () => [
      ...topology.lanes.flatMap((lane) => lane.stages.map((e) => e.stage)),
      ...topology.globalStages.map((entry) => entry.stage),
    ],
    [topology],
  );

  const inspectorState = useMemo(() => {
    if (!inspectingTarget) return null;
    if (inspectingTarget.kind === "lane") {
      const lane =
        topology.lanes.find((item) => item.key === inspectingTarget.laneKey) ??
        null;
      if (!lane) return null;
      return {
        label: lane.label,
        stages: lane.stages.map((entry) => entry.stage),
        taskFailures: [],
        isFailuresView: false,
      };
    }
    if (inspectingTarget.kind === "global") {
      return {
        label: t("tasks.lanes.merge"),
        stages: topology.globalStages.map((entry) => entry.stage),
        taskFailures: [],
        isFailuresView: false,
      };
    }
    if (inspectingTarget.kind === "failures") {
      const failingStages = allTaskStages.filter(
        (stage) =>
          stage.status === "failed" || (stage.failures?.length ?? 0) > 0,
      );
      return {
        label: t("tasks.detail.diagnostics"),
        stages: failingStages.length > 0 ? failingStages : allTaskStages,
        taskFailures: selectedTask?.failures ?? [],
        isFailuresView: true,
      };
    }
    return {
      label: t("tasks.lanes.compactRow"),
      stages: allTaskStages,
      taskFailures: selectedTask?.failures ?? [],
      isFailuresView: false,
    };
  }, [allTaskStages, inspectingTarget, selectedTask, t, topology]);

  const sessionRefs = useMemo(
    () => (selectedTask ? collectSessionRefs(selectedTask) : []),
    [selectedTask],
  );

  const handleOpenScene = (sessionRef: AgentSessionRef) => {
    setSceneSessionRef(sessionRef);
    setDetailView("scene");
  };

  const activeSceneRef = sceneSessionRef ?? sessionRefs[0] ?? null;

  const viewTabItems: PillTabItem<DetailView>[] = useMemo(
    () => [
      {
        id: "topology",
        label: t("tasks.view.topology"),
        testId: "task-view-topology",
      },
      {
        id: "scene",
        label: t("tasks.view.scene"),
        disabled: !activeSceneRef,
        testId: "task-view-scene",
      },
    ],
    [activeSceneRef, t],
  );

  return (
    <DialogFrame
      className="flex h-[86vh] max-h-[920px] w-[95vw] max-w-[1240px] flex-col overflow-hidden"
      closeLabel={t("common.close")}
      contentClassName="flex min-h-0 flex-1 overflow-hidden p-0"
      description={t("tasks.page.description")}
      footer={
        <div className="flex w-full items-center justify-between gap-3">
          <ResourcePoolFooter tasks={tasks} />
          <Button
            className="ml-auto shrink-0"
            onClick={onClose}
            size="default"
            type="button"
            variant="default"
          >
            {t("common.close")}
          </Button>
        </div>
      }
      headerActions={
        <div
          className="flex shrink-0 items-center gap-2"
          data-testid="task-status-summary"
        >
          <Badge tone="primary">
            {t("tasks.summary.running")}
            <span className="ml-1 font-mono tabular-nums">{runningCount}</span>
          </Badge>
          <Badge tone="neutral">
            {t("tasks.summary.queued")}
            <span className="ml-1 font-mono tabular-nums">{queuedCount}</span>
          </Badge>
          {attentionCount > 0 ? (
            <Badge tone="conflict">
              {t("tasks.summary.attention")}
              <span className="ml-1 font-mono tabular-nums">
                {attentionCount}
              </span>
            </Badge>
          ) : null}
        </div>
      }
      icon={<ListTodo className="size-5 text-primary" />}
      onClose={onClose}
      size="2xl"
      title={t("tasks.page.title")}
    >
      <ResizableColumns
        className="h-full min-h-0 w-full flex-1"
        columns={[
          { defaultWeight: 0.29, maxSize: "50%", minSize: "22%" },
          { defaultWeight: 0.71, minSize: "50%" },
        ]}
        scrollBarMode="auto"
        storageKey="assetiweave.taskCenterColumns.v1"
      >
        <TaskCenterQueue
          actionBusy={actionBusy}
          onClearTerminal={() => void handleClearTerminal()}
          onSelect={(taskId) => setSelectedTaskId(taskId)}
          selectedTaskId={selectedTask?.id ?? null}
          tasks={tasks}
        />

        <main className="relative flex h-full min-h-0 flex-1 flex-col overflow-hidden bg-surface p-5">
          {selectedTask ? (
            <div className="flex min-h-0 flex-1 flex-col gap-3">
              {/* 详情区一级视图切换：拓扑 | 现场 */}
              <div
                className="flex shrink-0 items-center justify-end"
                data-testid="task-view-switch"
              >
                <PillTabs<DetailView>
                  activeId={detailView}
                  items={viewTabItems}
                  onSelect={setDetailView}
                  size="sm"
                />
              </div>

              {detailView === "scene" && activeSceneRef ? (
                <TaskCenterSessionView
                  initialSessionRef={activeSceneRef}
                  key={selectedTask.id}
                  sessionRefs={sessionRefs}
                />
              ) : (
                <div className="flex min-h-0 flex-1 flex-col gap-4">
                  <TaskCenterSummary
                    actionBusy={actionBusy}
                    onCancel={(task) => void handleCancel(task)}
                    onOpenFailures={() =>
                      setInspectingTarget({ kind: "failures" })
                    }
                    onRetry={(task) => void handleRetry(task)}
                    task={selectedTask}
                    topology={topology}
                  />

                  <div
                    className="flex min-h-0 flex-1 flex-col overflow-y-auto pr-1"
                    data-testid="task-detail-timeline-scroll"
                  >
                    <TaskCenterLanes
                      inspectingTarget={inspectingTarget}
                      onInspect={(target) =>
                        setInspectingTarget((prev) =>
                          isSameInspectorTarget(prev, target) ? null : target,
                        )
                      }
                      topology={topology}
                    />
                  </div>

                  {inspectorState ? (
                    <TaskCenterInspector
                      isFailuresView={inspectorState.isFailuresView}
                      laneLabel={inspectorState.label}
                      onClose={() => setInspectingTarget(null)}
                      onViewSession={handleOpenScene}
                      stages={inspectorState.stages}
                      taskErrorSummary={
                        selectedTask.errorSummary ?? selectedTask.error_summary
                      }
                      taskFailures={inspectorState.taskFailures}
                    />
                  ) : null}
                </div>
              )}
            </div>
          ) : (
            <div className="flex flex-1 flex-col items-center justify-center text-center text-on-surface-variant">
              <EmptyState
                description={t("tasks.empty.select")}
                icon={<ListTodo className="size-10 stroke-1 text-outline" />}
                title={t("tasks.empty.title")}
              />
            </div>
          )}
        </main>
      </ResizableColumns>
    </DialogFrame>
  );
}

export function TaskCenterModal({ open, onClose }: TaskCenterModalProps) {
  const { t } = useI18n();
  if (!open) return null;

  return (
    <ErrorBoundary
      fallback={(error, reset) => (
        <DialogFrame
          className="flex h-[400px] w-[90vw] max-w-[500px] flex-col overflow-hidden"
          closeLabel={t("common.close")}
          footer={
            <div className="flex w-full items-center justify-end gap-2">
              <Button
                onClick={reset}
                size="default"
                type="button"
                variant="outline"
              >
                <RotateCcw className="mr-1.5 size-4" />
                {t("tasks.error.retry")}
              </Button>
              <Button
                onClick={onClose}
                size="default"
                type="button"
                variant="default"
              >
                {t("common.close")}
              </Button>
            </div>
          }
          icon={<AlertCircle className="size-5 text-status-remove" />}
          onClose={onClose}
          size="md"
          title={t("tasks.error.title")}
        >
          <div className="flex flex-1 flex-col items-center justify-center gap-3 p-4 text-center">
            <p className="text-body-sm font-medium text-status-remove">
              {t("tasks.error.description")}
            </p>
            <p className="max-w-xs font-mono text-caption text-on-surface-variant">
              {error.message}
            </p>
          </div>
        </DialogFrame>
      )}
    >
      <TaskCenterModalContent onClose={onClose} />
    </ErrorBoundary>
  );
}
