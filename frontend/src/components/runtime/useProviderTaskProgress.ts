import { useCallback, useEffect, useMemo, useState } from "react";
import { taskInvalidationRegistry } from "../../app/backgroundTasks/taskInvalidationRegistry";
import { useOptionalTaskCenter } from "../../app/backgroundTasks/TaskCenterProvider";
import { isActiveTaskState, type TaskView } from "../../types/taskCenter";

export interface ProviderTaskMetadata {
  action?: string;
  agentId?: string;
  driver?: string;
  instanceId?: string;
}

function readTaskMetadata(task: TaskView): ProviderTaskMetadata {
  const fromRoot = task.metadata;
  const fromStage = task.stages?.find((stage) => stage.metadata)?.metadata;
  const raw = (fromRoot ?? fromStage ?? {}) as Record<string, unknown>;
  return {
    action: typeof raw.action === "string" ? raw.action : undefined,
    agentId: typeof raw.agentId === "string" ? raw.agentId : undefined,
    driver: typeof raw.driver === "string" ? raw.driver : undefined,
    instanceId: typeof raw.instanceId === "string" ? raw.instanceId : undefined,
  };
}

function isProviderOpsTask(task: TaskView): boolean {
  return (
    task.kind?.toLowerCase() === "providerops" ||
    task.category?.toLowerCase() === "provider/ops"
  );
}

function matchesTarget(meta: ProviderTaskMetadata, target: string): boolean {
  if (!target) return false;
  return (
    meta.agentId === target ||
    meta.driver === target ||
    meta.instanceId === target
  );
}

export function formatTaskStageSummary(task: TaskView): string {
  const runningStage = task.stages?.find((stage) => stage.status === "running");
  const currentStage =
    runningStage ?? task.stages?.find((stage) => stage.status === "pending");
  const label = currentStage?.name || task.title || "执行中";
  const progress = currentStage?.progress ?? task.progress;
  if (progress && typeof progress.total === "number" && progress.total > 0) {
    return `${label} (${progress.current}/${progress.total})`;
  }
  return label;
}

export function extractTaskFailureMessage(task: TaskView): string | null {
  if (task.state !== "failed") return null;
  const firstFailure = task.failures?.[0];
  if (firstFailure?.message) {
    return firstFailure.message;
  }
  return task.errorSummary ?? task.error_summary ?? null;
}

/**
 * 联动 `TaskCenterProvider` 跟踪 `ProviderOps` 后台流水线任务：
 * - 实时提供每个目标（agentId / driver / instanceId）的单飞锁与阶段进度；
 * - 任务运行期间仅对存在锁冲突的目标按钮做局部禁用，绝不锁死浏览或切页；
 * - 即使在测试环境或未挂载 TaskCenterProvider 时也能用本地待处理队列平滑降级。
 */
export function useProviderTaskProgress() {
  const taskCenter = useOptionalTaskCenter();
  const [optimisticTasks, setOptimisticTasks] = useState<
    Record<string, TaskView>
  >({});

  useEffect(() => {
    const clearOptimistic = () => {
      setOptimisticTasks({});
    };
    const unregisterOps = taskInvalidationRegistry.register(
      "providerops",
      clearOptimistic,
    );
    const unregisterSlash = taskInvalidationRegistry.register(
      "provider/ops",
      clearOptimistic,
    );
    return () => {
      unregisterOps();
      unregisterSlash();
    };
  }, []);

  const trackSubmittedTask = useCallback((key: string, task: TaskView) => {
    setOptimisticTasks((prev) => ({ ...prev, [key]: task }));
  }, []);

  const activeProviderTasks = useMemo(() => {
    const fromCenter = (taskCenter?.activeTasks ?? []).filter(
      isProviderOpsTask,
    );
    const byId = new Map<string, TaskView>();
    for (const task of fromCenter) {
      byId.set(task.id, task);
    }
    for (const task of Object.values(optimisticTasks)) {
      if (isActiveTaskState(task.state) && !byId.has(task.id)) {
        // 如果任务中心已经进入终态，则不再用乐观快照覆盖终态。
        const alreadyTerminal = taskCenter?.terminalTasks?.some(
          (terminal) => terminal.id === task.id,
        );
        if (!alreadyTerminal) {
          byId.set(task.id, task);
        }
      }
    }
    return Array.from(byId.values());
  }, [optimisticTasks, taskCenter?.activeTasks, taskCenter?.terminalTasks]);

  const activeMarketTask = useMemo(() => {
    return (
      activeProviderTasks.find((task) => {
        const meta = readTaskMetadata(task);
        return (
          meta.action === "market_refresh" ||
          (meta.action === "check_updates" && !meta.agentId)
        );
      }) ?? null
    );
  }, [activeProviderTasks]);

  const activeTaskForTarget = useCallback(
    (target: string | null | undefined, secondary?: string | null): TaskView | null => {
      if (!target && !secondary) return null;
      return (
        activeProviderTasks.find((task) => {
          const meta = readTaskMetadata(task);
          return (
            (target ? matchesTarget(meta, target) : false) ||
            (secondary ? matchesTarget(meta, secondary) : false)
          );
        }) ?? null
      );
    },
    [activeProviderTasks],
  );

  const latestFailureForTarget = useCallback(
    (target: string | null | undefined, secondary?: string | null): string | null => {
      const terminals = (taskCenter?.terminalTasks ?? [])
        .filter(isProviderOpsTask)
        .sort((left, right) => {
          const leftTime =
            left.finishedAt ??
            left.finished_at ??
            left.updatedAt ??
            left.updated_at ??
            left.startedAt ??
            left.started_at ??
            "";
          const rightTime =
            right.finishedAt ??
            right.finished_at ??
            right.updatedAt ??
            right.updated_at ??
            right.startedAt ??
            right.started_at ??
            "";
          return rightTime.localeCompare(leftTime);
        });
      for (const task of terminals) {
        const meta = readTaskMetadata(task);
        const hit =
          (target ? matchesTarget(meta, target) : false) ||
          (secondary ? matchesTarget(meta, secondary) : false);
        if (!hit) continue;
        return task.state === "failed" ? extractTaskFailureMessage(task) : null;
      }
      return null;
    },
    [taskCenter?.terminalTasks],
  );

  return {
    activeMarketTask,
    activeProviderTasks,
    activeTaskForTarget,
    latestFailureForTarget,
    trackSubmittedTask,
  };
}
