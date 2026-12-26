import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { KeyRound, ServerCog } from "lucide-react";

import {
  accountUsageSourcesQueryOptions,
  providerInstancesQueryOptions,
  providerRuntimesQueryOptions,
  providerStatusesQueryOptions,
} from "../../app/query/providerQueries";
import { useRafScrollReporter } from "../../hooks/useRafScrollReporter";
import { refreshAccountUsageSources } from "../../services/agentProviders";
import { useAiProvidersUiStore } from "../../store/ui/aiProvidersUiStore";
import type { AccountUsageSource } from "../../types/agentProviders";
import { useCollapsibleHeader } from "../common/CollapsibleHeader";
import { ConfirmDialog } from "../common/ConfirmDialog";
import type { PageMetric } from "../common/PageMetrics";
import type { PillTabItem } from "../common/PillTabs";
import {
  RenderSafeScrollSurface,
  useRestoredScrollTop,
} from "../common/rendering";
import { WorkspaceToolbarSlot } from "../common/WorkspacePageShell";
import { EmptyState } from "../foundation/EmptyState";
import { AppSkeleton } from "../foundation/skeleton";
import { AccountBrandGroupSection } from "./AccountBrandGroupSection";
import { AccountGridCard } from "./AccountGridCard";
import { AccountListRow } from "./AccountListRow";
import { AgentAccountsToolbar } from "./AgentAccountsToolbar";
import type { AccountItemProps } from "./AccountAtomicParts";
import { toMessage } from "./accountVerification";
import {
  accountBrandFilters,
  accountStatusFilters,
  buildAccountRows,
  filterAccountRows,
  groupAccountsByBrand,
  type AccountBrandFilter,
  type AccountRow,
  type AccountStatusFilter,
} from "./accountsModel";
import { AccountInfoDialog } from "./dialogs/AccountInfoDialog";
import { AccountModelsDialog } from "./dialogs/AccountModelsDialog";
import { AccountRuntimeDialog } from "./dialogs/AccountRuntimeDialog";
import { useAccountActions } from "./useAccountActions";

export interface AgentAccountsViewProps {
  /** 新增账号动作（置于唯一工具栏）。 */
  onAddAccount?: () => void;
  /** 外部导入动作（置于唯一工具栏）。 */
  onImport?: () => void;
  /** 将指标胶囊上报至外层可折叠页头。 */
  onMetricsChange?: (metrics: PageMetric[]) => void;
  /** 双向深链：跳回「AI 接入 → ACP」。 */
  onOpenAcpEngines?: (driver?: string | null) => void;
}

type AccountDialogState = {
  kind: "models" | "runtime" | "info";
  instanceId: string;
};

/**
 * 「Agent 账号与凭证」全宽原子画布（工单 431）。
 *
 * 取消 50/50 左右分栏与纵向 6 卡片详情：主画布 100% 呈现账号视图，
 * 唯一工具栏负责品牌 / 关键词 / 状态筛选 / 主操作与「卡片网格 ⇄ 紧凑列表」切换，
 * 详情按职责拆成三类 `DialogFrame` 轻量弹窗。
 *
 * 所有交互反馈统一走全局通知广播站 —— 这里绝不渲染顶部错误横幅。
 */
export function AgentAccountsView({
  onAddAccount,
  onImport,
  onMetricsChange,
  onOpenAcpEngines,
}: AgentAccountsViewProps) {
  const collapsible = useCollapsibleHeader();
  const statuses = useQuery(providerStatusesQueryOptions());
  const instances = useQuery(providerInstancesQueryOptions());
  const runtimes = useQuery(providerRuntimesQueryOptions());
  const usageSources = useQuery(accountUsageSourcesQueryOptions());
  const actions = useAccountActions();

  const brand = useAiProvidersUiStore((state) => state.accounts.brand);
  const query = useAiProvidersUiStore((state) => state.accounts.query);
  const status = useAiProvidersUiStore((state) => state.accounts.status);
  const viewMode = useAiProvidersUiStore((state) => state.accounts.viewMode);
  const collapsed = useAiProvidersUiStore((state) => state.accounts.collapsed);
  const focusInstanceId = useAiProvidersUiStore(
    (state) => state.accounts.focusInstanceId,
  );
  const setBrand = useAiProvidersUiStore((state) => state.setAccountsBrand);
  const setQuery = useAiProvidersUiStore((state) => state.setAccountsQuery);
  const setStatus = useAiProvidersUiStore((state) => state.setAccountsStatus);
  const setViewMode = useAiProvidersUiStore(
    (state) => state.setAccountsViewMode,
  );
  const toggleBrandCollapsed = useAiProvidersUiStore(
    (state) => state.toggleAccountsBrandCollapsed,
  );
  const setFocusInstanceId = useAiProvidersUiStore(
    (state) => state.setAccountsFocusInstanceId,
  );
  const setAccountsScrollTop = useAiProvidersUiStore(
    (state) => state.setAccountsScrollTop,
  );
  const [initialScrollTop] = useState(
    () => useAiProvidersUiStore.getState().accounts.scrollTop,
  );
  const scrollRef = useRef<HTMLDivElement | null>(null);
  const reportScrollTop = useRafScrollReporter(setAccountsScrollTop);

  const [dialog, setDialog] = useState<AccountDialogState | null>(null);
  const [deleteTarget, setDeleteTarget] = useState<string | null>(null);

  useEffect(() => {
    if (!focusInstanceId) return;
    setDialog({ kind: "info", instanceId: focusInstanceId });
    setFocusInstanceId(null);
  }, [focusInstanceId, setFocusInstanceId]);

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
      }).filter((row) => row.brand !== "direct_http"),
    [statuses.data, instances.data, runtimes.data],
  );

  const visibleRows = useMemo(
    () => filterAccountRows(rows, { query, status }),
    [rows, query, status],
  );

  const groups = useMemo(
    () => groupAccountsByBrand(visibleRows, brand),
    [visibleRows, brand],
  );
  const enabledCount = useMemo(
    () => rows.filter((row) => row.enabled).length,
    [rows],
  );
  const attentionCount = useMemo(
    () => filterAccountRows(rows, { query: "", status: "attention" }).length,
    [rows],
  );

  useEffect(() => {
    onMetricsChange?.([
      { label: "账号数", value: rows.length },
      { label: "已启用", value: enabledCount },
      { label: "待处理", tone: attentionCount > 0 ? "conflict" : "default", value: attentionCount },
    ]);
  }, [attentionCount, enabledCount, onMetricsChange, rows.length]);

  useRestoredScrollTop({
    collapsible,
    ready: groups.length > 0,
    resetKey: "ai-providers-accounts",
    scrollElementRef: scrollRef,
    targetScrollTop: initialScrollTop,
    virtualized: false,
  });

  // 进入工作区只触发一次带冷却的自动批量刷新；`manual_only` 账号由后端硬跳过。
  useEffect(() => {
    if (!usageSources.isSuccess) return;
    void refreshAccountUsageSources().catch(() => {
      // 自动刷新是尽力而为：失败由任务中心与通知广播站呈现，这里不打断浏览。
    });
  }, [usageSources.isSuccess]);

  const itemProps = useCallback(
    (row: AccountRow): AccountItemProps => ({
      busy: actions.busy.isMutating(row.instanceId),
      onOpenInfo: () => setDialog({ kind: "info", instanceId: row.instanceId }),
      onOpenModels: () =>
        setDialog({ kind: "models", instanceId: row.instanceId }),
      onOpenRuntime: () =>
        setDialog({ kind: "runtime", instanceId: row.instanceId }),
      onProbe: () => void actions.probe(row.instanceId),
      onRefreshQuota: () => void actions.refreshQuota(row.instanceId),
      onSetDefault: () => actions.setDefault(row.driver, row.instanceId),
      onToggleEnabled: () => actions.toggleEnabled(row.instanceId, row.enabled),
      probing: actions.busy.isProbing(row.instanceId),
      quotaRefreshing: actions.busy.isRefreshingQuota(row.instanceId),
      row,
      usage: usageByInstance.get(row.instanceId) ?? null,
    }),
    [actions, usageByInstance],
  );

  const loading =
    statuses.isLoading || instances.isLoading || runtimes.isLoading;
  const loadError = statuses.error ?? instances.error ?? runtimes.error;

  const brandItems: PillTabItem<AccountBrandFilter>[] = accountBrandFilters({
    excludeDirectHttp: true,
  }).map((item) => ({
    id: item.id,
    label: item.label,
    count:
      item.id === "all"
        ? visibleRows.length
        : visibleRows.filter((row) => row.brand === item.id).length,
  }));

  const statusItems: PillTabItem<AccountStatusFilter>[] =
    accountStatusFilters().map((item) => ({ id: item.id, label: item.label }));

  const dialogRow = dialog
    ? (rows.find((row) => row.instanceId === dialog.instanceId) ?? null)
    : null;

  const visibleEnabledIds = useMemo(
    () =>
      groups
        .flatMap((group) => group.rows)
        .filter((row) => row.enabled)
        .map((row) => row.instanceId),
    [groups],
  );

  return (
    <div className="flex min-h-0 flex-1 flex-col gap-3">
      <WorkspaceToolbarSlot>
        <AgentAccountsToolbar
          batchProbeLabel={status === "attention" ? "探活待处理" : "批量探活"}
          batchProbing={actions.busy.isBatchProbing()}
          brandFilter={brand}
          brandItems={brandItems}
          onAddAccount={onAddAccount}
          onBatchProbe={
            visibleEnabledIds.length > 0
              ? () =>
                  void actions.probeBatch({
                    instanceIds: visibleEnabledIds,
                    onlyAttention: status === "attention",
                  })
              : undefined
          }
          onBrandChange={setBrand}
          onImport={onImport}
          onOpenAcpEngines={
            onOpenAcpEngines
              ? () => onOpenAcpEngines(brand === "all" ? null : brand)
              : undefined
          }
          onQueryChange={setQuery}
          onRefresh={() => void actions.invalidate()}
          onStatusChange={setStatus}
          onViewModeChange={setViewMode}
          query={query}
          status={status}
          statusItems={statusItems}
          viewMode={viewMode}
        />
      </WorkspaceToolbarSlot>

      {loading ? (
        <AppSkeleton label="Loading" layout="cards" scope="content" />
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
      ) : groups.length === 0 ? (
        <EmptyState
          description="没有匹配当前筛选条件的账号，请放宽关键词或状态筛选。"
          icon={<KeyRound className="size-5" />}
          title="没有匹配的账号"
        />
      ) : (
        <RenderSafeScrollSurface
          aria-label="账号列表"
          className="min-h-0 flex-1 overflow-y-auto pr-1"
          onScroll={(event) => reportScrollTop(event.currentTarget.scrollTop)}
          ref={scrollRef}
          scrollRole="primary"
          tabIndex={0}
        >
          <div className="flex flex-col gap-4">
            {groups.map((group) => (
              <AccountBrandGroupSection
                collapsed={Boolean(collapsed[group.brand])}
                group={group}
                key={group.brand}
                onProbeGroup={
                  group.enabledCount > 0
                    ? () =>
                        void actions.probeBatch({
                          instanceIds: group.rows
                            .filter((row) => row.enabled)
                            .map((row) => row.instanceId),
                          key: `group:${group.brand}`,
                        })
                    : undefined
                }
                onToggle={() => toggleBrandCollapsed(group.brand)}
                probingGroup={actions.busy.isBatchProbing(
                  `group:${group.brand}`,
                )}
                usageSources={usageSources.data ?? []}
              >
                {viewMode === "grid" ? (
                  <div className="grid grid-cols-1 gap-3 xl:grid-cols-2 2xl:grid-cols-3">
                    {group.rows.map((row) => (
                      <AccountGridCard
                        key={row.instanceId}
                        {...itemProps(row)}
                      />
                    ))}
                  </div>
                ) : (
                  <div className="flex flex-col gap-2">
                    {group.rows.map((row) => (
                      <AccountListRow
                        key={row.instanceId}
                        {...itemProps(row)}
                      />
                    ))}
                  </div>
                )}
              </AccountBrandGroupSection>
            ))}
          </div>
        </RenderSafeScrollSurface>
      )}

      {dialogRow && dialog?.kind === "models" ? (
        <AccountModelsDialog
          activeProbeTask={actions.nonVerifyTaskFor(dialogRow.instanceId)}
          busy={actions.busy.isMutating(dialogRow.instanceId)}
          onClose={() => setDialog(null)}
          onProbe={() => void actions.probe(dialogRow.instanceId)}
          onSaveCustomModels={(models) =>
            actions.saveCustomModels(dialogRow.instanceId, models)
          }
          onSavePreferences={(preferences) =>
            actions.savePreferences(dialogRow.instanceId, preferences)
          }
          onSetDefaultModel={(slug) =>
            void actions.saveRuntimeParams({
              instanceId: dialogRow.instanceId,
              binaryOverridePath: dialogRow.binaryOverridePath,
              launchArgs: dialogRow.launchArgs,
              defaultModel: slug,
              driverConfig: dialogRow.driverConfig,
            })
          }
          onVerifyModel={(model) =>
            void actions.verifyModel(dialogRow.instanceId, model)
          }
          probing={
            actions.busy.isProbing(dialogRow.instanceId) ||
            Boolean(actions.nonVerifyTaskFor(dialogRow.instanceId))
          }
          row={dialogRow}
          verificationResult={actions.verificationResultFor(
            dialogRow.instanceId,
          )}
          verifyTask={actions.verifyTaskFor(dialogRow.instanceId)}
          verifying={
            actions.busy.isVerifying(dialogRow.instanceId) ||
            Boolean(actions.verifyTaskFor(dialogRow.instanceId))
          }
        />
      ) : null}

      {dialogRow && dialog?.kind === "runtime" ? (
        <AccountRuntimeDialog
          busy={actions.busy.isMutating(dialogRow.instanceId)}
          onClose={() => setDialog(null)}
          onSaveAndProbe={(input) => void actions.saveAndProbe(input)}
          onSaveEnvVars={(vars) =>
            actions.saveEnvVars(dialogRow.instanceId, vars)
          }
          onSaveRuntimeParams={(input) => void actions.saveRuntimeParams(input)}
          row={dialogRow}
        />
      ) : null}

      {dialogRow && dialog?.kind === "info" ? (
        <AccountInfoDialog
          activeTask={actions.nonVerifyTaskFor(dialogRow.instanceId)}
          busy={actions.busy.isMutating(dialogRow.instanceId)}
          onClose={() => setDialog(null)}
          onRefreshQuota={() => void actions.refreshQuota(dialogRow.instanceId)}
          onRequestDelete={() => setDeleteTarget(dialogRow.instanceId)}
          onSaveIdentity={(input) => actions.saveIdentity(input)}
          quotaRefreshing={actions.busy.isRefreshingQuota(dialogRow.instanceId)}
          row={dialogRow}
          usage={usageByInstance.get(dialogRow.instanceId) ?? null}
        />
      ) : null}

      <ConfirmDialog
        busy={deleteTarget !== null && actions.busy.isDeleting(deleteTarget)}
        confirmLabel="确认删除"
        layer="top"
        message="将物理删除该受管账号及其已存凭据，操作不可撤销。本机默认槽位不会被删除，控制面会直接拒绝。"
        onClose={() => setDeleteTarget(null)}
        onConfirm={() => {
          const target = deleteTarget;
          if (!target) return;
          setDeleteTarget(null);
          setDialog((current) =>
            current?.instanceId === target ? null : current,
          );
          actions.remove(target);
        }}
        open={deleteTarget !== null}
        title="删除受管账号"
        tone="danger"
      />
    </div>
  );
}
