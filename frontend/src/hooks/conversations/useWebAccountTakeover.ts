import { useCallback, useMemo, useRef, useState } from "react";
import { isWebAccountTask } from "../../app/backgroundTasks/webAccountTasks";
import { accountPrimaryLabel } from "../../components/conversations/webAccounts/webAccountPresentation";
import { cancelPublicTask } from "../../services/taskCenterService";
import type { AccountView } from "../../types/accounts";
import {
  isActiveTaskState,
  type TaskStageView,
  type TaskView,
} from "../../types/taskCenter";
import { formatErrorMessage } from "../../utils/error";

export interface UseWebAccountTakeoverParams {
  tasks: TaskView[];
  accounts: AccountView[];
  onCancelError: (message: string) => void;
}

export interface WebAccountTakeoverState {
  task: TaskView | null;
  account: AccountView | null;
  accountLabel: string;
  cancel: () => Promise<void>;
}

/**
 * 网页账号任务的「接管」判定：找出正在等待浏览器交互的账号任务，
 * 关联到本地账号并暴露取消动作。页面只消费返回值，不再内联判定与运行态。
 */
export function useWebAccountTakeover({
  tasks,
  accounts,
  onCancelError,
}: UseWebAccountTakeoverParams): WebAccountTakeoverState {
  const [dismissedTaskIds, setDismissedTaskIds] = useState<ReadonlySet<string>>(
    () => new Set(),
  );
  const onCancelErrorRef = useRef(onCancelError);
  onCancelErrorRef.current = onCancelError;

  const task = useMemo(
    () =>
      tasks.find(
        (candidate) =>
          isActiveTaskState(candidate.state) &&
          isWebAccountTask(candidate) &&
          !dismissedTaskIds.has(candidate.id) &&
          findWaitingInteractiveStage(candidate) !== null,
      ) ?? null,
    [dismissedTaskIds, tasks],
  );

  const stage = useMemo(
    () => (task ? findWaitingInteractiveStage(task) : null),
    [task],
  );
  const metadata = stage?.metadata ?? null;

  const account = useMemo(() => {
    const accountId = readMetadataString(metadata, "account_id");
    if (!accountId) {
      return null;
    }
    return accounts.find((item) => item.account.id === accountId) ?? null;
  }, [accounts, metadata]);

  const accountLabel = useMemo(() => {
    if (account) {
      return accountPrimaryLabel(account);
    }
    return (
      readMetadataString(metadata, "site_id") ??
      readMetadataString(metadata, "account_id") ??
      task?.title ??
      ""
    );
  }, [account, metadata, task?.title]);

  const cancel = useCallback(async () => {
    const taskId = task?.id;
    if (!taskId) {
      return;
    }
    // 先记下已取消的任务，避免取消请求往返期间重复弹出接管条。
    setDismissedTaskIds((current) => {
      if (current.has(taskId)) {
        return current;
      }
      const next = new Set(current);
      next.add(taskId);
      return next;
    });
    try {
      await cancelPublicTask(taskId);
    } catch (error) {
      onCancelErrorRef.current(formatErrorMessage(error));
    }
  }, [task?.id]);

  return { task, account, accountLabel, cancel };
}

/**
 * 接管等待阶段：阶段本身是 `waiting_interactive`，或该阶段记录了同名操作步骤
 * （浏览器窗口内等待用户确认时两种投影都可能出现）。
 */
function findWaitingInteractiveStage(task: TaskView): TaskStageView | null {
  for (const stage of task.stages ?? []) {
    const waitingStage =
      stage.id === "waiting_interactive" &&
      (stage.status === "running" || stage.status === "pending");
    const waitingStep = (stage.steps ?? []).some(
      (step) => step.operation === "waiting_interactive",
    );
    if (waitingStage || waitingStep) {
      return stage;
    }
  }
  return null;
}

function readMetadataString(
  metadata: Record<string, unknown> | null | undefined,
  key: string,
): string | null {
  const value = metadata?.[key];
  if (typeof value !== "string") {
    return null;
  }
  const trimmed = value.trim();
  return trimmed.length > 0 ? trimmed : null;
}
