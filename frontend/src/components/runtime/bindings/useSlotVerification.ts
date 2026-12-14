/**
 * 「测试当前绑定」的编排（工单 428）。
 *
 * 严格复用工单 427 已落地的 ADR-0017 两阶段实测流水线（`verify_provider_instance_model`），
 * **绝不新造任务轨道**，也**绝不后台自动触发** —— 只在用户点击槽位卡片上的按钮时发起。
 * 提交后静默：进行中状态由按钮忙碌态承担，终态由左下角任务气泡汇报；只有提交本身被拒
 * 才走 `notify.error`。
 */
import { useCallback, useMemo, useState } from "react";
import { useOptionalTaskCenter } from "../../../app/backgroundTasks/TaskCenterProvider";
import { notify } from "../../../store/notifications/notificationStore";
import { verifyProviderInstanceModel } from "../../../services/agentProviders";
import type { ModelVerificationResult } from "../../../types/agentProviders";
import {
  parseVerificationResult,
  readVerifyTaskMeta,
  toMessage,
  verifyKey,
} from "../../common/verificationTask";
import { useProviderTaskProgress } from "../useProviderTaskProgress";

interface RecordedSlotVerification {
  taskId: string;
  instanceId: string;
  model: string | null;
}

export interface SlotVerificationState {
  /** 某个槽位当前是否有实测任务在飞。 */
  isVerifying: (
    slotKey: string,
    instanceId: string | null,
    model: string | null,
  ) => boolean;
  /** 某个槽位最近一次终态实测结果。 */
  resultFor: (
    slotKey: string,
    instanceId: string | null,
    model: string | null,
  ) => ModelVerificationResult | null;
  /** 用户点击「测试当前绑定」时调用。 */
  verify: (
    slotKey: string,
    instanceId: string,
    model: string | null,
  ) => Promise<void>;
}

/**
 * `model` 为 `null` 表示「跟随实例默认模型」，由后端在准备阶段解析并如实回填。
 * 状态严格按 `slotKey` + `(instanceId, model)` 隔离：多个槽位绑定到同一个
 * 账号实例时，在一个槽位发起实测绝不能把正在运行态或结果串到另一个槽位上。
 */
export function useSlotVerification(): SlotVerificationState {
  const taskCenter = useOptionalTaskCenter();
  const { activeProviderTasks, trackSubmittedTask } = useProviderTaskProgress();
  const [submittingSlot, setSubmittingSlot] = useState<string | null>(null);
  const [lastTaskBySlot, setLastTaskBySlot] = useState<
    Record<string, RecordedSlotVerification>
  >({});

  const verify = useCallback(
    async (slotKey: string, instanceId: string, model: string | null) => {
      setSubmittingSlot(slotKey);
      try {
        const task = await verifyProviderInstanceModel(instanceId, model);
        setLastTaskBySlot((prev) => ({
          ...prev,
          [slotKey]: { taskId: task.id, instanceId, model: model ?? null },
        }));
        trackSubmittedTask(`${slotKey}:${verifyKey(instanceId)}`, task);
      } catch (cause) {
        notify.error(toMessage(cause), {
          dedupeKey: `ai-bindings:verify:${slotKey}:${instanceId}:error`,
        });
      } finally {
        setSubmittingSlot((current) => (current === slotKey ? null : current));
      }
    },
    [trackSubmittedTask],
  );

  const isVerifying = useCallback(
    (slotKey: string, instanceId: string | null, model: string | null) => {
      if (!instanceId) return false;
      if (submittingSlot === slotKey) return true;
      const recorded = lastTaskBySlot[slotKey];
      if (
        !recorded ||
        recorded.instanceId !== instanceId ||
        recorded.model !== (model ?? null)
      ) {
        return false;
      }
      return activeProviderTasks.some((task) => {
        if (task.id !== recorded.taskId) return false;
        const meta = readVerifyTaskMeta(task);
        return !meta.action || meta.action === "verify_model";
      });
    },
    [activeProviderTasks, lastTaskBySlot, submittingSlot],
  );

  const terminalTasks = taskCenter?.terminalTasks;
  const resultFor = useCallback(
    (slotKey: string, instanceId: string | null, model: string | null) => {
      if (!instanceId || !terminalTasks) return null;
      const recorded = lastTaskBySlot[slotKey];
      if (
        !recorded ||
        recorded.instanceId !== instanceId ||
        recorded.model !== (model ?? null)
      ) {
        return null;
      }
      const task = terminalTasks.find((item) => item.id === recorded.taskId);
      return task ? parseVerificationResult(task, instanceId) : null;
    },
    [lastTaskBySlot, terminalTasks],
  );

  return useMemo(
    () => ({ isVerifying, resultFor, verify }),
    [isVerifying, resultFor, verify],
  );
}
