import { useCallback, useEffect, useMemo, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { Plus, RefreshCw, Rocket, ServerCog } from "lucide-react";
import { taskInvalidationRegistry } from "../../../app/backgroundTasks/taskInvalidationRegistry";
import {
  acpMarketCatalogQueryOptions,
  providerInstancesQueryOptions,
  providerKeys,
  providerRuntimesQueryOptions,
  providerStatusesQueryOptions,
} from "../../../app/query/providerQueries";
import { ConfirmDialog } from "../../common/ConfirmDialog";
import { PageMetrics } from "../../common/PageMetrics";
import { EmptyState } from "../../foundation/EmptyState";
import { AppSkeleton } from "../../foundation/skeleton";
import { notify } from "../../../store/notifications/notificationStore";
import {
  checkAcpMarketUpdates,
  checkProviderRuntime,
  registerCustomProviderRuntime,
  setProviderInstanceEnabled,
  uninstallProviderRuntime,
  updateProviderInstanceEnvVars,
  updateProviderInstanceModelPreferences,
  updateProviderInstanceModels,
  updateProviderInstanceRuntimeParams,
  upgradeAcpMarketRuntime,
} from "../../../services/agentProviders";
import type {
  ProviderCustomModelInput,
  ProviderEnvVarInput,
  ProviderModelPreference,
  ProviderRuntimeParamsInput,
  ProviderRuntimeRow,
} from "../../../types/agentProviders";
import { CustomAcpCommandDialog } from "../CustomAcpCommandDialog";
import { ResizableColumns } from "../../layout/ResizableColumns";
import { Button } from "../../ui/button";
import { formatRuntimeDiagnostic } from "../market/runtimeMarketModel";
import { buildRuntimeRows } from "../runtimeModel";
import { useProviderTaskProgress } from "../useProviderTaskProgress";
import { RuntimeDetailPanel } from "./RuntimeDetailPanel";
import { RuntimeListRow } from "./RuntimeListRow";

/**
 * 「已装运行时与模型」工作区（Issue 379）。
 *
 * 读：三个控制面投影合并成左侧列表（纯缓存，零子进程）。
 * 写：探活走 ADR-0017 两阶段流水线；启停与自定义模型是轻量控制面写入。
 * 刷新：任务终态（`providerops`）与 `providers` 域 `state-invalidated` 都只
 * 失效 `providers` 树，不做全量刷新。
 */
export function RuntimeInstalledView() {
  const queryClient = useQueryClient();
  const statuses = useQuery(providerStatusesQueryOptions());
  const instances = useQuery(providerInstancesQueryOptions());
  const runtimes = useQuery(providerRuntimesQueryOptions());
  const market = useQuery(acpMarketCatalogQueryOptions());
  const { activeTaskForTarget, trackSubmittedTask } = useProviderTaskProgress();

  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [dialogOpen, setDialogOpen] = useState(false);
  const [busyAction, setBusyAction] = useState<string | null>(null);
  const [uninstallRow, setUninstallRow] = useState<ProviderRuntimeRow | null>(
    null,
  );

  const rows = useMemo(
    () =>
      buildRuntimeRows({
        statuses: statuses.data ?? [],
        instances: instances.data ?? [],
        runtimes: runtimes.data ?? [],
      }),
    [statuses.data, instances.data, runtimes.data],
  );

  const activeRow =
    rows.find((row) => row.instanceId === selectedId) ?? rows[0] ?? null;

  const marketEntryByDriver = useMemo(() => {
    const map = new Map(
      (market.data?.entries ?? []).map((entry) => [entry.id, entry]),
    );
    return map;
  }, [market.data?.entries]);

  const activeMarketEntry = activeRow
    ? (marketEntryByDriver.get(activeRow.runtimeDriver) ?? null)
    : null;
  const activeTargetTask = activeRow
    ? activeTaskForTarget(activeRow.runtimeDriver, activeRow.instanceId)
    : null;

  // 探活任务的终态本地状态清理：全局 `taskInvalidationRegistry` 已失效 providers 树，
  // 这里仅同步清除本页的 probe 忙锁。
  useEffect(() => {
    const clearProbeBusy = () => {
      setBusyAction((current) =>
        current?.startsWith("probe:") ? null : current,
      );
    };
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

  const invalidateProviders = useCallback(async () => {
    await queryClient.invalidateQueries({ queryKey: providerKeys.root() });
  }, [queryClient]);

  const handleProbe = useCallback(async () => {
    if (!activeRow) return;
    setBusyAction(probeKey(activeRow.instanceId));
    try {
      await checkProviderRuntime(activeRow.instanceId);
    } catch (cause) {
      setBusyAction(null);
      notify.error(toMessage(cause), {
        dedupeKey: `runtime:installed:probe:${activeRow.instanceId}:error`,
      });
    }
  }, [activeRow]);

  const handleToggle = useCallback(async () => {
    if (!activeRow) return;
    setBusyAction(`toggle:${activeRow.instanceId}`);
    try {
      await setProviderInstanceEnabled(
        activeRow.instanceId,
        !activeRow.enabled,
      );
      await invalidateProviders();
    } catch (cause) {
      notify.error(toMessage(cause), {
        dedupeKey: `runtime:installed:toggle:${activeRow.instanceId}:error`,
      });
    } finally {
      setBusyAction(null);
    }
  }, [activeRow, invalidateProviders]);

  const handleSaveModels = useCallback(
    async (models: ProviderCustomModelInput[]) => {
      if (!activeRow) return;
      setBusyAction(`models:${activeRow.instanceId}`);
      try {
        await updateProviderInstanceModels(activeRow.instanceId, models);
        await invalidateProviders();
        notify.success("自定义补充模型已保存。", {
          dedupeKey: `runtime:installed:models:${activeRow.instanceId}`,
        });
      } catch (cause) {
        notify.error(toMessage(cause), {
          dedupeKey: `runtime:installed:models:${activeRow.instanceId}`,
        });
      } finally {
        setBusyAction(null);
      }
    },
    [activeRow, invalidateProviders],
  );

  const saveRuntimeParams = useCallback(
    async (input: ProviderRuntimeParamsInput) => {
      setBusyAction(`params:${input.instanceId}`);
      try {
        const result = await updateProviderInstanceRuntimeParams(input);
        await invalidateProviders();
        if (result.binaryPathExists) {
          notify.success("运行参数已保存。", {
            dedupeKey: `runtime:installed:params:${input.instanceId}`,
          });
        } else {
          notify.warning(
            "运行参数已保存，但填写可执行路径当前不存在，启动前请确认。",
            {
              dedupeKey: `runtime:installed:params:${input.instanceId}`,
            },
          );
        }
        return result;
      } catch (cause) {
        notify.error(toMessage(cause), {
          dedupeKey: `runtime:installed:params:${input.instanceId}`,
        });
        return null;
      } finally {
        setBusyAction(null);
      }
    },
    [invalidateProviders],
  );

  const handleSaveRuntimeParams = useCallback(
    (input: ProviderRuntimeParamsInput) => {
      void saveRuntimeParams(input);
    },
    [saveRuntimeParams],
  );

  const handleSaveAndProbe = useCallback(
    async (input: ProviderRuntimeParamsInput) => {
      const saved = await saveRuntimeParams(input);
      if (!saved || !activeRow) return;
      setBusyAction(probeKey(activeRow.instanceId));
      try {
        await checkProviderRuntime(input.instanceId);
      } catch (cause) {
        setBusyAction(null);
        notify.error(toMessage(cause), {
          dedupeKey: `runtime:installed:probe:${activeRow.instanceId}:error`,
        });
      }
    },
    [activeRow, saveRuntimeParams],
  );

  const handleSaveEnvVars = useCallback(
    async (vars: ProviderEnvVarInput[]) => {
      if (!activeRow) return;
      setBusyAction(`env:${activeRow.instanceId}`);
      try {
        await updateProviderInstanceEnvVars(activeRow.instanceId, vars);
        await invalidateProviders();
        notify.success("环境变量已保存；敏感值不会回显。", {
          dedupeKey: `runtime:installed:env:${activeRow.instanceId}`,
        });
      } catch (cause) {
        notify.error(toMessage(cause), {
          dedupeKey: `runtime:installed:env:${activeRow.instanceId}`,
        });
      } finally {
        setBusyAction(null);
      }
    },
    [activeRow, invalidateProviders],
  );

  const handleSavePreferences = useCallback(
    async (preferences: ProviderModelPreference[]) => {
      if (!activeRow) return;
      setBusyAction(`prefs:${activeRow.instanceId}`);
      try {
        await updateProviderInstanceModelPreferences(
          activeRow.instanceId,
          preferences,
        );
        await invalidateProviders();
        notify.success("模型收藏 / 隐藏 / 排序已保存。", {
          dedupeKey: `runtime:installed:prefs:${activeRow.instanceId}`,
        });
      } catch (cause) {
        notify.error(toMessage(cause), {
          dedupeKey: `runtime:installed:prefs:${activeRow.instanceId}`,
        });
      } finally {
        setBusyAction(null);
      }
    },
    [activeRow, invalidateProviders],
  );

  const handleRegisterCustom = useCallback(
    async (input: {
      args: string[];
      displayName: string;
      executable: string;
    }) => {
      setBusyAction("register");
      try {
        const created = await registerCustomProviderRuntime(input);
        await invalidateProviders();
        setSelectedId(created.instanceId);
        setDialogOpen(false);
        notify.success(`已登记「${input.displayName}」，可以立即探活。`, {
          dedupeKey: "runtime:installed:register-custom",
        });
      } catch (cause) {
        notify.error(toMessage(cause), {
          dedupeKey: "runtime:installed:register-custom",
        });
      } finally {
        setBusyAction((current) => (current === "register" ? null : current));
      }
    },
    [invalidateProviders],
  );

  const handleCheckUpdate = useCallback(async () => {
    if (!activeRow) return;
    setBusyAction(`check:${activeRow.runtimeDriver}`);
    try {
      const task = await checkAcpMarketUpdates(activeRow.runtimeDriver);
      trackSubmittedTask(`check:${activeRow.runtimeDriver}`, task);
    } catch (cause) {
      notify.error(formatRuntimeDiagnostic(cause), {
        dedupeKey: `runtime:installed:check:${activeRow.runtimeDriver}:error`,
      });
    } finally {
      setBusyAction(null);
    }
  }, [activeRow, trackSubmittedTask]);

  const handleUpgrade = useCallback(async () => {
    if (!activeRow) return;
    setBusyAction(`upgrade:${activeRow.runtimeDriver}`);
    try {
      const task = await upgradeAcpMarketRuntime(
        activeRow.runtimeDriver,
        activeRow.form ?? undefined,
      );
      trackSubmittedTask(`maint:${activeRow.runtimeDriver}`, task);
    } catch (cause) {
      notify.error(formatRuntimeDiagnostic(cause), {
        dedupeKey: `runtime:installed:upgrade:${activeRow.runtimeDriver}:error`,
      });
    } finally {
      setBusyAction(null);
    }
  }, [activeRow, trackSubmittedTask]);

  const handleConfirmUninstall = useCallback(async () => {
    if (!uninstallRow) return;
    const target = uninstallRow;
    setBusyAction(`uninstall:${target.runtimeDriver}`);
    try {
      const task = await uninstallProviderRuntime(
        target.runtimeDriver,
        target.enabled || (activeMarketEntry?.enabledInstances ?? 0) > 0,
      );
      trackSubmittedTask(`maint:${target.runtimeDriver}`, task);
      setUninstallRow(null);
    } catch (cause) {
      setUninstallRow(null);
      notify.error(formatRuntimeDiagnostic(cause), {
        dedupeKey: `runtime:installed:uninstall:${target.runtimeDriver}:error`,
      });
    } finally {
      setBusyAction(null);
    }
  }, [activeMarketEntry?.enabledInstances, trackSubmittedTask, uninstallRow]);

  const loading =
    statuses.isLoading || instances.isLoading || runtimes.isLoading;
  const loadError = statuses.error ?? instances.error ?? runtimes.error;

  return (
    <div className="flex h-full min-h-0 flex-col gap-3">
      <div className="flex shrink-0 items-center justify-between gap-3">
        <PageMetrics
          metrics={[
            { label: "运行时", value: rows.length },
            { label: "已连接", value: rows.filter((row) => row.available).length },
            {
              label: "已停用",
              value: rows.filter((row) => !row.enabled).length,
            },
          ]}
        />
        <div className="flex items-center gap-2">
          <Button
            onClick={() => void invalidateProviders()}
            size="sm"
            variant="outline"
          >
            <RefreshCw aria-hidden className="mr-1.5 size-4" />
            刷新
          </Button>
          <Button
            onClick={() => setDialogOpen(true)}
            size="sm"
            variant="default"
          >
            <Plus aria-hidden className="mr-1.5 size-4" />
            添加本地自定义 ACP 命令
          </Button>
        </div>
      </div>

      {loading ? (
        <AppSkeleton label="Loading" layout="columns" />
      ) : loadError ? (
        <EmptyState
          description={toMessage(loadError)}
          icon={<ServerCog className="size-5" />}
          title="读取控制面状态失败"
        />
      ) : rows.length === 0 ? (
        <EmptyState
          description="控制面里还没有任何 Provider 实例。重启应用会补齐内置的 Claude / Codex / Antigravity。"
          icon={<Rocket className="size-5" />}
          title="暂无运行时"
        />
      ) : (
        <ResizableColumns
          ariaLabel="已装运行时与模型"
          className="min-h-0 flex-1"
          columns={[{ defaultWeight: 38 }, { defaultWeight: 62 }]}
          minimumWidth={720}
          storageKey="runtime.installed.columns"
        >
          <div className="flex h-full min-h-0 flex-col gap-1.5 overflow-y-auto pr-1">
            {rows.map((row) => (
              <RuntimeListRow
                active={row.instanceId === activeRow?.instanceId}
                key={row.instanceId}
                onSelect={() => setSelectedId(row.instanceId)}
                row={row}
              />
            ))}
          </div>
          {activeRow ? (
            <RuntimeDetailPanel
              activeTask={activeTargetTask}
              busy={
                busyAction === probeKey(activeRow.instanceId) ||
                busyAction === `toggle:${activeRow.instanceId}` ||
                busyAction === `models:${activeRow.instanceId}` ||
                busyAction === `params:${activeRow.instanceId}` ||
                busyAction === `env:${activeRow.instanceId}` ||
                busyAction === `prefs:${activeRow.instanceId}` ||
                busyAction === `check:${activeRow.runtimeDriver}` ||
                busyAction === `upgrade:${activeRow.runtimeDriver}` ||
                busyAction === `uninstall:${activeRow.runtimeDriver}`
              }
              marketEntry={activeMarketEntry}
              onCheckUpdate={() => void handleCheckUpdate()}
              onProbe={() => void handleProbe()}
              onRequestUninstall={() => setUninstallRow(activeRow)}
              onSaveAndProbe={(input) => void handleSaveAndProbe(input)}
              onSaveCustomModels={(models) => void handleSaveModels(models)}
              onSaveEnvVars={(vars) => void handleSaveEnvVars(vars)}
              onSavePreferences={(prefs) => void handleSavePreferences(prefs)}
              onSaveRuntimeParams={handleSaveRuntimeParams}
              onToggleEnabled={() => void handleToggle()}
              onUpgrade={() => void handleUpgrade()}
              probing={busyAction === probeKey(activeRow.instanceId)}
              row={activeRow}
              saving={
                busyAction === `models:${activeRow.instanceId}` ||
                busyAction === `params:${activeRow.instanceId}` ||
                busyAction === `env:${activeRow.instanceId}` ||
                busyAction === `prefs:${activeRow.instanceId}`
              }
            />
          ) : (
            <EmptyState title="选择一个运行时查看详情" />
          )}
        </ResizableColumns>
      )}

      <CustomAcpCommandDialog
        busy={busyAction === "register"}
        onClose={() => setDialogOpen(false)}
        onSubmit={(input) => void handleRegisterCustom(input)}
        open={dialogOpen}
      />

      <ConfirmDialog
        busy={
          uninstallRow !== null &&
          busyAction === `uninstall:${uninstallRow.runtimeDriver}`
        }
        confirmLabel="确认安全卸载"
        message={
          uninstallRow
            ? uninstallRow.enabled
              ? `即将移除「${uninstallRow.displayName}」的受管版本目录。卸载前将先停用关联实例；若仍有活跃会话租约正在运行，卸载将被安全拦截。`
              : `确认移除「${uninstallRow.displayName}」的受管版本目录？若仍有活跃会话租约，卸载将被安全拦截。`
            : ""
        }
        onClose={() => setUninstallRow(null)}
        onConfirm={() => void handleConfirmUninstall()}
        open={uninstallRow !== null}
        title="安全卸载受管运行时"
        tone="danger"
      />
    </div>
  );
}

function probeKey(instanceId: string): string {
  return `probe:${instanceId}`;
}

function toMessage(cause: unknown): string {
  if (typeof cause === "string") return cause;
  if (cause instanceof Error) return cause.message;
  return "操作失败，请稍后重试。";
}
