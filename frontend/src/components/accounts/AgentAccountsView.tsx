import { useCallback, useEffect, useMemo, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { KeyRound, RefreshCw, ServerCog } from "lucide-react";

import { useOptionalTaskCenter } from "../../app/backgroundTasks/TaskCenterProvider";
import { taskInvalidationRegistry } from "../../app/backgroundTasks/taskInvalidationRegistry";
import {
  accountUsageSourcesQueryOptions,
  providerInstancesQueryOptions,
  providerKeys,
  providerRuntimesQueryOptions,
  providerStatusesQueryOptions,
} from "../../app/query/providerQueries";
import { notify } from "../../store/notifications/notificationStore";
import {
  checkProviderRuntime,
  deleteProviderInstance,
  refreshAccountUsageSource,
  refreshAccountUsageSources,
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
  AccountUsageSource,
  ModelVerificationResult,
  ProviderCustomModelInput,
  ProviderEnvVarInput,
  ProviderModelPreference,
  ProviderRuntimeParamsInput,
  UpdateProviderInstanceInput,
} from "../../types/agentProviders";
import type { TaskView } from "../../types/taskCenter";
import { ConfirmDialog } from "../common/ConfirmDialog";
import { PillTabs, type PillTabItem } from "../common/PillTabs";
import { RenderSafeScrollSurface } from "../common/rendering/RenderSafeScrollSurface";
import { EmptyState } from "../foundation/EmptyState";
import { AppSkeleton } from "../foundation/skeleton";
import { ResizableColumns } from "../layout/ResizableColumns";
import { Button } from "../ui/button";
import { useProviderTaskProgress } from "../runtime/useProviderTaskProgress";
import {
  AccountDetailEmpty,
  AccountDetailPanel,
} from "./AccountDetailPanel";
import { AccountListRow } from "./AccountListRow";
import { AccountEngineQuotaSummary } from "./quota/AccountEngineQuotaSummary";
import {
  accountBrandFilters,
  buildAccountRows,
  groupAccountsByBrand,
  type AccountBrandFilter,
} from "./accountsModel";

export interface AgentAccountsViewProps {
  /** 深链跳转要求过滤到的引擎品牌；`null` 表示不做品牌过滤。 */
  brandFilter?: string | null;
  /** 深链跳转要求定位到的账号实例。 */
  focusInstanceId?: string | null;
  /** 双向深链：跳回一级「运行时管理 → 已装运行时」引擎台账。 */
  onOpenEngineLedger?: () => void;
}

function toMessage(cause: unknown): string {
  if (typeof cause === "string") return cause;
  if (cause instanceof Error) return cause.message;
  return "操作失败，请稍后重试。";
}

function probeKey(instanceId: string): string {
  return `probe:${instanceId}`;
}

function verifyKey(instanceId: string): string {
  return `verify:${instanceId}`;
}

function readVerifyTaskMeta(task: TaskView): {
  action?: string;
  instanceId?: string;
  model?: string;
} {
  const fromRoot = task.metadata as Record<string, unknown> | undefined;
  const fromStage = task.stages?.find((stage) => stage.metadata)
    ?.metadata as Record<string, unknown> | undefined;
  const raw = fromRoot ?? fromStage ?? {};
  return {
    action: typeof raw.action === "string" ? raw.action : undefined,
    instanceId: typeof raw.instanceId === "string" ? raw.instanceId : undefined,
    model: typeof raw.model === "string" ? raw.model : undefined,
  };
}

function parseVerificationResult(
  task: TaskView,
  instanceId: string,
): ModelVerificationResult | null {
  const result = task.result as Record<string, unknown> | undefined;
  if (
    result &&
    typeof result.verified === "boolean" &&
    result.instanceId === instanceId &&
    typeof result.requestedModel === "string"
  ) {
    return {
      verified: result.verified,
      instanceId: result.instanceId,
      requestedModel: result.requestedModel,
      elapsedMs: typeof result.elapsedMs === "number" ? result.elapsedMs : 0,
      responsePreview:
        typeof result.responsePreview === "string"
          ? result.responsePreview
          : null,
      sessionDeleted:
        typeof result.sessionDeleted === "boolean"
          ? result.sessionDeleted
          : null,
      errorCode:
        typeof result.errorCode === "string" ? result.errorCode : null,
      diagnostic:
        typeof result.diagnostic === "string" ? result.diagnostic : null,
    };
  }
  const meta = readVerifyTaskMeta(task);
  if (
    meta.action === "verify_model" &&
    meta.instanceId === instanceId &&
    task.state === "failed"
  ) {
    return {
      verified: false,
      instanceId,
      requestedModel: meta.model ?? "",
      elapsedMs: 0,
      responsePreview: null,
      sessionDeleted: null,
      errorCode: task.failures?.[0]?.code ?? "verification_failed",
      diagnostic:
        task.errorSummary ??
        task.error_summary ??
        task.failures?.[0]?.message ??
        "模型实测失败。",
    };
  }
  return null;
}

/**
 * 「Agent 账号与凭证」主视图：左栏按引擎分组的账号列表 + 右栏账号详情。
 *
 * 读：三个控制面缓存投影（零子进程）。写：账号资产 patch、启停、模型偏好、
 * 敏感环境变量与安全删除；单账号探活走 ADR-0017 两阶段流水线。
 * 所有交互反馈统一走全局通知广播站 —— 这里绝不渲染顶部错误横幅。
 */
export function AgentAccountsView({
  brandFilter = null,
  focusInstanceId = null,
  onOpenEngineLedger,
}: AgentAccountsViewProps) {
  const queryClient = useQueryClient();
  const statuses = useQuery(providerStatusesQueryOptions());
  const instances = useQuery(providerInstancesQueryOptions());
  const runtimes = useQuery(providerRuntimesQueryOptions());
  const usageSources = useQuery(accountUsageSourcesQueryOptions());
  const taskCenter = useOptionalTaskCenter();
  const { activeProviderTasks, activeTaskForTarget, trackSubmittedTask } =
    useProviderTaskProgress();

  const [filter, setFilter] = useState<AccountBrandFilter>("all");
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [busyAction, setBusyAction] = useState<string | null>(null);
  const [deleteTarget, setDeleteTarget] = useState<string | null>(null);

  useEffect(() => {
    if (!brandFilter) return;
    const known = accountBrandFilters().some((item) => item.id === brandFilter);
    if (known) setFilter(brandFilter as AccountBrandFilter);
  }, [brandFilter]);

  useEffect(() => {
    if (focusInstanceId) setSelectedId(focusInstanceId);
  }, [focusInstanceId]);

  const usageByInstance = useMemo(() => {
    const map = new Map<string, AccountUsageSource>();
    for (const source of usageSources.data ?? []) {
      map.set(source.instance_id, source);
    }
    return map;
  }, [usageSources.data]);

  const rows = useMemo(
    () =>
      buildAccountRows({
        statuses: statuses.data ?? [],
        instances: instances.data ?? [],
        runtimes: runtimes.data ?? [],
      }),
    [statuses.data, instances.data, runtimes.data],
  );

  const groups = useMemo(
    () => groupAccountsByBrand(rows, filter),
    [rows, filter],
  );

  const activeRow =
    rows.find((row) => row.instanceId === selectedId) ?? null;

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

  // 进入工作区只触发一次带冷却的自动批量刷新；`manual_only` 账号由后端硬跳过。
  useEffect(() => {
    if (!usageSources.isSuccess) return;
    void refreshAccountUsageSources().catch(() => {
      // 自动刷新是尽力而为：失败由任务中心与通知广播站呈现，这里不打断浏览。
    });
  }, [usageSources.isSuccess]);

  const handleRefreshQuota = useCallback(async () => {
    if (!activeRow) return;
    setBusyAction(`quota:${activeRow.instanceId}`);
    try {
      await refreshAccountUsageSource(activeRow.instanceId);
    } catch (cause) {
      setBusyAction(null);
      notify.error(toMessage(cause), {
        dedupeKey: `accounts:quota:${activeRow.instanceId}:error`,
      });
    }
  }, [activeRow]);

  const handleProbe = useCallback(async () => {
    if (!activeRow) return;
    setBusyAction(probeKey(activeRow.instanceId));
    try {
      const task = await checkProviderRuntime(activeRow.instanceId);
      trackSubmittedTask(probeKey(activeRow.instanceId), task);
    } catch (cause) {
      setBusyAction(null);
      notify.error(toMessage(cause), {
        dedupeKey: `accounts:probe:${activeRow.instanceId}:error`,
      });
    }
  }, [activeRow, trackSubmittedTask]);

  const handleVerifyModel = useCallback(
    async (model: string) => {
      if (!activeRow) return;
      setBusyAction(verifyKey(activeRow.instanceId));
      try {
        const task = await verifyProviderInstanceModel(
          activeRow.instanceId,
          model,
        );
        trackSubmittedTask(verifyKey(activeRow.instanceId), task);
      } catch (cause) {
        setBusyAction(null);
        notify.error(toMessage(cause), {
          dedupeKey: `accounts:verify:${activeRow.instanceId}:error`,
        });
      }
    },
    [activeRow, trackSubmittedTask],
  );

  const activeVerifyTask = useMemo(() => {
    if (!activeRow) return null;
    return (
      activeProviderTasks.find((task) => {
        const meta = readVerifyTaskMeta(task);
        return (
          meta.action === "verify_model" &&
          meta.instanceId === activeRow.instanceId
        );
      }) ?? null
    );
  }, [activeProviderTasks, activeRow]);

  const latestVerificationResult = useMemo(() => {
    if (!activeRow || !taskCenter?.terminalTasks) return null;
    for (const task of taskCenter.terminalTasks) {
      const parsed = parseVerificationResult(task, activeRow.instanceId);
      if (parsed) return parsed;
    }
    return null;
  }, [activeRow, taskCenter?.terminalTasks]);

  const handleSaveRuntimeParams = useCallback(
    async (input: ProviderRuntimeParamsInput) => {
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
      } catch (cause) {
        notify.error(toMessage(cause), {
          dedupeKey: `accounts:params:${input.instanceId}:error`,
        });
      } finally {
        setBusyAction(null);
      }
    },
    [invalidate],
  );

  const handleSaveAndProbe = useCallback(
    async (input: ProviderRuntimeParamsInput) => {
      await handleSaveRuntimeParams(input);
      setBusyAction(probeKey(input.instanceId));
      try {
        await checkProviderRuntime(input.instanceId);
      } catch (cause) {
        setBusyAction(null);
        notify.error(toMessage(cause), {
          dedupeKey: `accounts:probe:${input.instanceId}:error`,
        });
      }
    },
    [handleSaveRuntimeParams],
  );

  const loading =
    statuses.isLoading || instances.isLoading || runtimes.isLoading;
  const loadError = statuses.error ?? instances.error ?? runtimes.error;

  const filterItems: PillTabItem<AccountBrandFilter>[] = accountBrandFilters()
    .map((item) => ({
      id: item.id,
      label: item.label,
      count:
        item.id === "all"
          ? rows.length
          : rows.filter((row) => row.brand === item.id).length,
    }));

  return (
    <div className="flex min-h-0 flex-1 flex-col gap-3">
      <div className="flex shrink-0 flex-wrap items-center justify-between gap-3">
        <PillTabs<AccountBrandFilter>
          activeId={filter}
          ariaLabel="Agent 账号品牌筛选"
          items={filterItems}
          onSelect={(id) => setFilter(id)}
          size="sm"
        />
        <div className="flex items-center gap-2">
          {onOpenEngineLedger ? (
            <Button onClick={onOpenEngineLedger} size="sm" variant="ghost">
              <ServerCog aria-hidden className="mr-1.5 size-4" />
              引擎台账
            </Button>
          ) : null}
          <Button onClick={() => void invalidate()} size="sm" variant="outline">
            <RefreshCw aria-hidden className="mr-1.5 size-4" />
            刷新
          </Button>
        </div>
      </div>

      {loading ? (
        <AppSkeleton label="Loading" layout="columns" />
      ) : loadError ? (
        <EmptyState
          description={toMessage(loadError)}
          icon={<ServerCog className="size-5" />}
          title="读取控制面账号失败"
        />
      ) : rows.length === 0 ? (
        <EmptyState
          description="控制面里还没有任何账号实例。重启应用会补齐本机默认槽位。"
          icon={<KeyRound className="size-5" />}
          title="暂无账号"
        />
      ) : (
        <ResizableColumns
          ariaLabel="Agent 账号与凭证"
          className="min-h-0 flex-1"
          columns={[{ defaultWeight: 36 }, { defaultWeight: 64 }]}
          minimumWidth={720}
          storageKey="accounts.agent.columns"
        >
          <RenderSafeScrollSurface
            aria-label="账号列表"
            className="h-full min-h-0 overflow-y-auto pr-1"
            scrollRole="local"
            tabIndex={0}
          >
            <div className="flex flex-col gap-3">
              {groups.map((group) => (
                <section className="flex flex-col gap-1.5" key={group.brand}>
                  <header className="flex items-center justify-between gap-2 px-1">
                    <h3 className="text-label-caps uppercase text-on-surface-variant">
                      {group.label}
                    </h3>
                    <span className="flex items-center gap-3">
                      <AccountEngineQuotaSummary
                        brand={group.brand}
                        sources={usageSources.data ?? []}
                      />
                      <span className="text-label-caps text-on-surface-variant">
                        启用 {group.enabledCount} / {group.rows.length}
                      </span>
                    </span>
                  </header>
                  {group.rows.map((row) => (
                    <AccountListRow
                      active={row.instanceId === activeRow?.instanceId}
                      key={row.instanceId}
                      onSelect={() => setSelectedId(row.instanceId)}
                      row={row}
                      usage={usageByInstance.get(row.instanceId) ?? null}
                    />
                  ))}
                </section>
              ))}
            </div>
          </RenderSafeScrollSurface>

          <RenderSafeScrollSurface
            aria-label="账号详情"
            className="h-full min-h-0 overflow-y-auto pr-1"
            scrollRole="primary"
            tabIndex={0}
          >
            {activeRow ? (() => {
              const matchedActive = activeTaskForTarget(activeRow.instanceId);
              const matchedMeta = matchedActive
                ? readVerifyTaskMeta(matchedActive)
                : null;
              const nonVerifyTask =
                matchedMeta?.action === "verify_model" ? null : matchedActive;
              return (
                <AccountDetailPanel
                  activeTask={nonVerifyTask}
                  busy={
                    busyAction !== null &&
                    !busyAction.startsWith("probe:") &&
                    !busyAction.startsWith("verify:") &&
                    busyAction !== `params:${activeRow.instanceId}`
                  }
                  onDelete={() => setDeleteTarget(activeRow.instanceId)}
                  onProbe={() => void handleProbe()}
                  onRefreshQuota={() => void handleRefreshQuota()}
                  onSaveAndProbe={(input) => void handleSaveAndProbe(input)}
                  onSetDefault={() =>
                    void run(
                      `default:${activeRow.instanceId}`,
                      async () => {
                        await setDriverDefaultInstance(
                          activeRow.driver,
                          activeRow.instanceId,
                        );
                      },
                      "已设为该引擎的默认账号。",
                    )
                  }
                  onSetDefaultModel={(slug) =>
                    void handleSaveRuntimeParams({
                      instanceId: activeRow.instanceId,
                      binaryOverridePath: activeRow.binaryOverridePath,
                      launchArgs: activeRow.launchArgs,
                      defaultModel: slug,
                      driverConfig: activeRow.driverConfig,
                    })
                  }
                  onVerifyModel={(model) => void handleVerifyModel(model)}
                  verificationResult={latestVerificationResult}
                  verifyTask={activeVerifyTask}
                  verifying={
                    busyAction === verifyKey(activeRow.instanceId) ||
                    Boolean(activeVerifyTask)
                  }
                onSaveCustomModels={(models: ProviderCustomModelInput[]) =>
                  void run(
                    `models:${activeRow.instanceId}`,
                    async () => {
                      await updateProviderInstanceModels(
                        activeRow.instanceId,
                        models,
                      );
                    },
                    "自定义补充模型已保存。",
                  )
                }
                onSaveEnvVars={(vars: ProviderEnvVarInput[]) =>
                  void run(
                    `env:${activeRow.instanceId}`,
                    async () => {
                      await updateProviderInstanceEnvVars(
                        activeRow.instanceId,
                        vars,
                      );
                    },
                    "环境变量已保存；敏感值不会回显。",
                  )
                }
                onSaveIdentity={(input: UpdateProviderInstanceInput) =>
                  void run(
                    `identity:${activeRow.instanceId}`,
                    async () => {
                      await updateProviderInstance(input);
                    },
                    "账号身份与职责已保存。",
                  )
                }
                onSavePreferences={(preferences: ProviderModelPreference[]) =>
                  void run(
                    `prefs:${activeRow.instanceId}`,
                    async () => {
                      await updateProviderInstanceModelPreferences(
                        activeRow.instanceId,
                        preferences,
                      );
                    },
                    "模型收藏 / 隐藏 / 排序已保存。",
                  )
                }
                onSaveRuntimeParams={(input) =>
                  void handleSaveRuntimeParams(input)
                }
                onToggleEnabled={() =>
                  void run(
                    `toggle:${activeRow.instanceId}`,
                    async () => {
                      await setProviderInstanceEnabled(
                        activeRow.instanceId,
                        !activeRow.enabled,
                      );
                    },
                    activeRow.enabled ? "账号已停用。" : "账号已启用。",
                  )
                }
                probing={busyAction === probeKey(activeRow.instanceId)}
                quotaRefreshing={busyAction === `quota:${activeRow.instanceId}`}
                row={activeRow}
                usage={usageByInstance.get(activeRow.instanceId) ?? null}
              />
              );
            })() : (
              <AccountDetailEmpty />
            )}
          </RenderSafeScrollSurface>
        </ResizableColumns>
      )}

      <ConfirmDialog
        busy={
          deleteTarget !== null && busyAction === `delete:${deleteTarget}`
        }
        confirmLabel="确认删除"
        message="将物理删除该受管账号及其已存凭据，操作不可撤销。本机默认槽位不会被删除，控制面会直接拒绝。"
        onClose={() => setDeleteTarget(null)}
        onConfirm={() => {
          const target = deleteTarget;
          if (!target) return;
          setDeleteTarget(null);
          void run(
            `delete:${target}`,
            async () => {
              await deleteProviderInstance(target);
              setSelectedId((current) => (current === target ? null : current));
            },
            "受管账号已删除。",
          );
        }}
        open={deleteTarget !== null}
        title="删除受管账号"
        tone="danger"
      />
    </div>
  );
}
