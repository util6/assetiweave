import { useCallback, useEffect, useMemo, useState } from "react";
import { useQueryClient } from "@tanstack/react-query";

import { useOptionalTaskCenter } from "../../app/backgroundTasks/TaskCenterProvider";
import { taskInvalidationRegistry } from "../../app/backgroundTasks/taskInvalidationRegistry";
import { providerKeys } from "../../app/query/providerQueries";
import { notify } from "../../store/notifications/notificationStore";
import {
  checkProviderRuntime,
  checkProviderRuntimes,
  deleteProviderInstance,
  refreshAccountUsageSource,
  setDriverDefaultInstance,
  setProviderInstanceEnabled,
  updateProviderInstance,
  updateProviderInstanceEnvVars,
  updateProviderInstanceModelPreferences,
  updateProviderInstanceModels,
  updateProviderInstanceRuntimeParams,
  verifyProviderInstanceModel,
} from "../../services/agentProviders";
import type {
  ModelVerificationResult,
  ProviderCustomModelInput,
  ProviderEnvVarInput,
  ProviderModelPreference,
  ProviderRuntimeParamsInput,
  UpdateProviderInstanceInput,
} from "../../types/agentProviders";
import type { TaskView } from "../../types/taskCenter";
import { useProviderTaskProgress } from "../runtime/useProviderTaskProgress";
import {
  parseVerificationResult,
  probeKey,
  readVerifyTaskMeta,
  toMessage,
  verifyKey,
} from "./accountVerification";

/**
 * 账号工作区的全部写操作与后台任务编排（工单 431 从主视图抽出）。
 *
 * 契约三条：
 * 1. 所有交互反馈只走右上角 `notify.*` 广播站，绝不渲染页面内横幅；
 * 2. 探活 / 配额 / 实测是后台长任务：提交后静默，终态由任务中心气泡汇报；
 * 3. 写后不自己重读，统一 `invalidateQueries(providerKeys.root())`。
 */
export function useAccountActions() {
  const queryClient = useQueryClient();
  const taskCenter = useOptionalTaskCenter();
  const { activeProviderTasks, activeTaskForTarget, trackSubmittedTask } =
    useProviderTaskProgress();
  const [busyAction, setBusyAction] = useState<string | null>(null);

  const invalidate = useCallback(async () => {
    await queryClient.invalidateQueries({ queryKey: providerKeys.root() });
  }, [queryClient]);

  // 探活任务终态由全局 registry 失效 providers 树，这里只同步清掉本页忙锁。
  useEffect(() => {
    const clearProbeBusy = () =>
      setBusyAction((current) =>
        current?.startsWith("probe:") ||
        current?.startsWith("quota:") ||
        current?.startsWith("verify:")
          ? null
          : current,
      );
    const unregisterOps = taskInvalidationRegistry.register(
      "providerops",
      clearProbeBusy,
    );
    const unregisterSlash = taskInvalidationRegistry.register(
      "provider/ops",
      clearProbeBusy,
    );
    return () => {
      unregisterOps();
      unregisterSlash();
    };
  }, []);

  const run = useCallback(
    async (
      key: string,
      action: () => Promise<void>,
      successMessage?: string,
    ) => {
      setBusyAction(key);
      try {
        await action();
        await invalidate();
        if (successMessage) {
          notify.success(successMessage, { dedupeKey: `accounts:${key}` });
        }
      } catch (cause) {
        notify.error(toMessage(cause), { dedupeKey: `accounts:${key}:error` });
      } finally {
        setBusyAction(null);
      }
    },
    [invalidate],
  );

  const probe = useCallback(
    async (instanceId: string) => {
      setBusyAction(probeKey(instanceId));
      try {
        const task = await checkProviderRuntime(instanceId);
        trackSubmittedTask(probeKey(instanceId), task);
      } catch (cause) {
        setBusyAction(null);
        notify.error(toMessage(cause), {
          dedupeKey: `accounts:probe:${instanceId}:error`,
        });
      }
    },
    [trackSubmittedTask],
  );

  const probeBatch = useCallback(
    async (options?: {
      instanceIds?: string[];
      onlyAttention?: boolean;
      key?: string;
    }) => {
      const lockKey = options?.key ? `probe:${options.key}` : "probe:batch";
      setBusyAction(lockKey);
      try {
        const task = await checkProviderRuntimes({
          instanceIds: options?.instanceIds,
          onlyAttention: options?.onlyAttention,
        });
        trackSubmittedTask(lockKey, task);
      } catch (cause) {
        setBusyAction(null);
        notify.error(toMessage(cause), {
          dedupeKey: `accounts:${lockKey}:error`,
        });
      }
    },
    [trackSubmittedTask],
  );

  const refreshQuota = useCallback(async (instanceId: string) => {
    setBusyAction(`quota:${instanceId}`);
    try {
      await refreshAccountUsageSource(instanceId);
    } catch (cause) {
      setBusyAction(null);
      notify.error(toMessage(cause), {
        dedupeKey: `accounts:quota:${instanceId}:error`,
      });
    }
  }, []);

  const verifyModel = useCallback(
    async (instanceId: string, model: string) => {
      setBusyAction(verifyKey(instanceId));
      try {
        const task = await verifyProviderInstanceModel(instanceId, model);
        trackSubmittedTask(verifyKey(instanceId), task);
      } catch (cause) {
        setBusyAction(null);
        notify.error(toMessage(cause), {
          dedupeKey: `accounts:verify:${instanceId}:error`,
        });
      }
    },
    [trackSubmittedTask],
  );

  const saveRuntimeParams = useCallback(
    async (input: ProviderRuntimeParamsInput): Promise<boolean> => {
      setBusyAction(`params:${input.instanceId}`);
      try {
        const result = await updateProviderInstanceRuntimeParams(input);
        await invalidate();
        if (result.binaryPathExists) {
          notify.success("实例启动参数已保存。", {
            dedupeKey: `accounts:params:${input.instanceId}`,
          });
        } else {
          notify.warning(
            "实例启动参数已保存，但填写可执行路径当前不存在，启动前请确认。",
            { dedupeKey: `accounts:params:${input.instanceId}` },
          );
        }
        return true;
      } catch (cause) {
        notify.error(toMessage(cause), {
          dedupeKey: `accounts:params:${input.instanceId}:error`,
        });
        return false;
      } finally {
        setBusyAction(null);
      }
    },
    [invalidate],
  );

  const saveAndProbe = useCallback(
    async (input: ProviderRuntimeParamsInput) => {
      const saved = await saveRuntimeParams(input);
      if (!saved) return;
      await probe(input.instanceId);
    },
    [probe, saveRuntimeParams],
  );

  const setDefault = useCallback(
    (driver: string, instanceId: string) =>
      void run(
        `default:${instanceId}`,
        async () => {
          await setDriverDefaultInstance(driver, instanceId);
        },
        "已设为该引擎的默认账号。",
      ),
    [run],
  );

  const toggleEnabled = useCallback(
    (instanceId: string, enabled: boolean) =>
      void run(
        `toggle:${instanceId}`,
        async () => {
          await setProviderInstanceEnabled(instanceId, !enabled);
        },
        enabled ? "账号已停用。" : "账号已启用。",
      ),
    [run],
  );

  const saveIdentity = useCallback(
    (input: UpdateProviderInstanceInput) =>
      void run(
        `identity:${input.instanceId}`,
        async () => {
          await updateProviderInstance(input);
        },
        "账号身份与职责已保存。",
      ),
    [run],
  );

  const saveCustomModels = useCallback(
    (instanceId: string, models: ProviderCustomModelInput[]) =>
      void run(
        `models:${instanceId}`,
        async () => {
          await updateProviderInstanceModels(instanceId, models);
        },
        "自定义补充模型已保存。",
      ),
    [run],
  );

  const savePreferences = useCallback(
    (instanceId: string, preferences: ProviderModelPreference[]) =>
      void run(
        `prefs:${instanceId}`,
        async () => {
          await updateProviderInstanceModelPreferences(instanceId, preferences);
        },
        "模型收藏 / 隐藏 / 排序已保存。",
      ),
    [run],
  );

  const saveEnvVars = useCallback(
    (instanceId: string, vars: ProviderEnvVarInput[]) =>
      void run(
        `env:${instanceId}`,
        async () => {
          await updateProviderInstanceEnvVars(instanceId, vars);
        },
        "环境变量已保存；敏感值不会回显。",
      ),
    [run],
  );

  const remove = useCallback(
    (instanceId: string) =>
      void run(
        `delete:${instanceId}`,
        async () => {
          await deleteProviderInstance(instanceId);
        },
        "受管账号已删除。",
      ),
    [run],
  );

  const verifyTaskFor = useCallback(
    (instanceId: string): TaskView | null =>
      activeProviderTasks.find((task) => {
        const meta = readVerifyTaskMeta(task);
        return meta.action === "verify_model" && meta.instanceId === instanceId;
      }) ?? null,
    [activeProviderTasks],
  );

  const verificationResultFor = useCallback(
    (instanceId: string): ModelVerificationResult | null => {
      for (const task of taskCenter?.terminalTasks ?? []) {
        const parsed = parseVerificationResult(task, instanceId);
        if (parsed) return parsed;
      }
      return null;
    },
    [taskCenter?.terminalTasks],
  );

  /** 该实例上除「实测」以外的在跑后台任务（用于忙锁与任务条）。 */
  const nonVerifyTaskFor = useCallback(
    (instanceId: string): TaskView | null => {
      const matched = activeTaskForTarget(instanceId);
      if (!matched) return null;
      return readVerifyTaskMeta(matched).action === "verify_model"
        ? null
        : matched;
    },
    [activeTaskForTarget],
  );

  const busy = useMemo(
    () => ({
      action: busyAction,
      isBatchProbing: (key = "batch") => busyAction === `probe:${key}`,
      isProbing: (instanceId: string) => busyAction === probeKey(instanceId),
      isVerifying: (instanceId: string) => busyAction === verifyKey(instanceId),
      isRefreshingQuota: (instanceId: string) =>
        busyAction === `quota:${instanceId}`,
      isDeleting: (instanceId: string) => busyAction === `delete:${instanceId}`,
      /** 写操作忙锁：探活 / 实测 / 配额刷新是后台任务，不锁编辑表单；仅锁定当前正在保存的实例。 */
      isMutating: (instanceId: string) => {
        if (!busyAction) return false;
        if (
          busyAction.startsWith("probe:") ||
          busyAction.startsWith("verify:") ||
          busyAction.startsWith("quota:") ||
          busyAction.startsWith("delete:")
        ) {
          return false;
        }
        const sep = busyAction.indexOf(":");
        return sep !== -1 && busyAction.slice(sep + 1) === instanceId;
      },
    }),
    [busyAction],
  );

  return {
    activeTaskForTarget,
    busy,
    invalidate,
    nonVerifyTaskFor,
    probe,
    probeBatch,
    refreshQuota,
    remove,
    saveAndProbe,
    saveCustomModels,
    saveEnvVars,
    saveIdentity,
    savePreferences,
    saveRuntimeParams,
    setDefault,
    toggleEnabled,
    verificationResultFor,
    verifyModel,
    verifyTaskFor,
  };
}
