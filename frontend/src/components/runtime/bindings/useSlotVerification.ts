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

export interface SlotVerificationState {
  /** 某个槽位当前是否有实测任务在飞。 */
  isVerifying: (instanceId: string | null) => boolean;
  /** 某个槽位最近一次终态实测结果。 */
  resultFor: (instanceId: string | null) => ModelVerificationResult | null;
  /** 用户点击「测试当前绑定」时调用。 */
  verify: (instanceId: string, model: string | null) => Promise<void>;
}

/**
 * `model` 为 `null` 表示「跟随实例默认模型」，由后端在准备阶段解析并如实回填。
 */
export function useSlotVerification(): SlotVerificationState {
  const taskCenter = useOptionalTaskCenter();
  const { activeProviderTasks, trackSubmittedTask } = useProviderTaskProgress();
  const [submitting, setSubmitting] = useState<string | null>(null);

  const verify = useCallback(
    async (instanceId: string, model: string | null) => {
      setSubmitting(instanceId);
      try {
        const task = await verifyProviderInstanceModel(instanceId, model);
        trackSubmittedTask(verifyKey(instanceId), task);
      } catch (cause) {
        notify.error(toMessage(cause), {
          dedupeKey: `ai-bindings:verify:${instanceId}:error`,
        });
      } finally {
        setSubmitting(null);
      }
    },
    [trackSubmittedTask],
  );

  const isVerifying = useCallback(
    (instanceId: string | null) => {
      if (!instanceId) return false;
      if (submitting === instanceId) return true;
      return activeProviderTasks.some((task) => {
        const meta = readVerifyTaskMeta(task);
        return meta.action === "verify_model" && meta.instanceId === instanceId;
      });
    },
    [activeProviderTasks, submitting],
  );

  const terminalTasks = taskCenter?.terminalTasks;
  const resultFor = useCallback(
    (instanceId: string | null) => {
      if (!instanceId || !terminalTasks) return null;
      for (const task of terminalTasks) {
        const parsed = parseVerificationResult(task, instanceId);
        if (parsed) return parsed;
      }
      return null;
    },
    [terminalTasks],
  );

  return useMemo(
    () => ({ isVerifying, resultFor, verify }),
    [isVerifying, resultFor, verify],
  );
}
