import clsx from "clsx";
import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import {
  ArrowUpCircle,
  ChevronRight,
  Filter,
  Loader2,
  Package,
  Plus,
  RefreshCw,
  Store,
} from "lucide-react";

import { taskInvalidationRegistry } from "../../../app/backgroundTasks/taskInvalidationRegistry";
import {
  acpMarketCatalogQueryOptions,
  providerInstancesQueryOptions,
  providerKeys,
  providerRuntimesQueryOptions,
  providerStatusesQueryOptions,
} from "../../../app/query/providerQueries";
import { useRafScrollReporter } from "../../../hooks/useRafScrollReporter";
import {
  checkAcpMarketUpdates,
  checkProviderRuntime,
  installAcpMarketRuntime,
  refreshAcpMarketCatalog,
  registerCustomProviderRuntime,
  uninstallProviderRuntime,
  upgradeAcpMarketRuntime,
} from "../../../services/agentProviders";
import { notify } from "../../../store/notifications/notificationStore";
import { useAiProvidersUiStore } from "../../../store/ui/aiProvidersUiStore";
import type { AcpStatusFilter } from "../../../store/ui/appUiStore";
import type { TaskView } from "../../../types/taskCenter";
import { AppBrandBadge } from "../../apps/AppBrandBadge";
import { ColumnPanel, EmptyPanel } from "../../common/ColumnPanel";
import { ConfirmDialog } from "../../common/ConfirmDialog";
import {
  ResponsiveDataToolbar,
  ToolbarSingleSelectDropdown,
  type ResponsiveToolbarActionItem,
  type ResponsiveToolbarControlItem,
  type ToolbarSelectOption,
} from "../../common/DataToolbar";
import type { PageMetric } from "../../common/PageMetrics";
import {
  RenderActivityProvider,
  useRestoredScrollTop,
  VirtualizedCollection,
  VIRTUALIZATION_MIN_ITEMS,
  renderingFlags,
} from "../../common/rendering";
import { WorkspaceToolbarSlot } from "../../common/WorkspacePageShell";
import { Badge } from "../../foundation/Badge";
import { EmptyState } from "../../foundation/EmptyState";
import { AppSkeleton } from "../../foundation/skeleton";
import { TruncatedText } from "../../foundation/TruncatedText";
import { ResizableColumns } from "../../layout/ResizableColumns";
import { Button } from "../../ui/button";
import { LazyTooltip } from "../../ui/tooltip";
import { CustomAcpCommandDialog } from "../../runtime/CustomAcpCommandDialog";
import { engineOriginLabel } from "../../runtime/engineLedgerModel";
import {
  distributionLabel,
  formatDegradedCatalogNotice,
  formatMarketTimestamp,
  formatOfflineSourceTooltip,
  formatRuntimeDiagnostic,
  marketEntryBadge,
  marketSourceLabel,
  type MarketDistributionFilter,
} from "../../runtime/market/runtimeMarketModel";
import {
  formatTaskStageSummary,
  useProviderTaskProgress,
} from "../../runtime/useProviderTaskProgress";
import { AcpProviderDetailPanel } from "./AcpProviderDetailPanel";
import {
  buildAcpProviderRows,
  filterAcpProviderRows,
  partitionAcpProviderRows,
  type AcpProviderRow,
} from "./acpProvidersModel";

const ACP_MARKET_DEGRADED_NOTICE_KEY = "ai-providers:acp:degraded-notice";

type AcpCombinedStatusFilter = AcpStatusFilter | "updatable";

const DISTRIBUTION_OPTIONS: ToolbarSelectOption<MarketDistributionFilter>[] = [
  { value: "all", label: "全部分发" },
  { value: "binary_archive", label: "二进制包" },
  { value: "npx", label: "npx" },
  { value: "uvx", label: "uvx" },
];

type AcpListStreamItem =
  | { kind: "header"; key: string; title: string; count: number }
  | { kind: "row"; key: string; row: AcpProviderRow };

export interface AcpProvidersViewProps {
  onHeaderExtrasChange?: (node: ReactNode) => void;
  onMetricsChange?: (metrics: PageMetric[]) => void;
  onOpenAccounts: (target: {
    brand?: string | null;
    instanceId?: string | null;
  }) => void;
}

/**
 * 「AI 接入 → ACP」统一视图（工单 532）：
 * 合并已装引擎台账与官方 ACP 市场，指标与来源徽标上浮至外层 PageHeader 随顶栏同步折叠，
 * WorkspaceToolbarSlot 内仅承载唯一 ResponsiveDataToolbar。
 */
export function AcpProvidersView({
  onHeaderExtrasChange,
  onMetricsChange,
  onOpenAccounts,
}: AcpProvidersViewProps) {
  const queryClient = useQueryClient();
  const marketQuery = useQuery(acpMarketCatalogQueryOptions());
  const statusesQuery = useQuery(providerStatusesQueryOptions());
  const instancesQuery = useQuery(providerInstancesQueryOptions());
  const runtimesQuery = useQuery(providerRuntimesQueryOptions());

  const {
    activeMarketTask,
    activeProviderTasks,
    activeTaskForTarget,
    trackSubmittedTask,
  } = useProviderTaskProgress();

  const statusFilter = useAiProvidersUiStore((state) => state.acp.statusFilter);
  const distribution = useAiProvidersUiStore((state) => state.acp.distribution);
  const updatesOnly = useAiProvidersUiStore((state) => state.acp.updatesOnly);
  const query = useAiProvidersUiStore((state) => state.acp.query);
  const selectedId = useAiProvidersUiStore((state) => state.acp.selectedId);
  const selectedAccountByDriver = useAiProvidersUiStore(
    (state) => state.acp.selectedAccountByDriver,
  );
  const setStatusFilter = useAiProvidersUiStore(
    (state) => state.setAcpStatusFilter,
  );
  const setDistribution = useAiProvidersUiStore(
    (state) => state.setAcpDistribution,
  );
  const setUpdatesOnly = useAiProvidersUiStore(
    (state) => state.setAcpUpdatesOnly,
  );
  const setQuery = useAiProvidersUiStore((state) => state.setAcpQuery);
  const setSelectedId = useAiProvidersUiStore(
    (state) => state.setAcpSelectedId,
  );
  const setSelectedAccount = useAiProvidersUiStore(
    (state) => state.setAcpSelectedAccount,
  );
  const setAcpListScrollTop = useAiProvidersUiStore(
    (state) => state.setAcpListScrollTop,
  );

  const [initialListScrollTop] = useState(
    () => useAiProvidersUiStore.getState().acp.listScrollTop,
  );
  const listScrollRef = useRef<HTMLDivElement | null>(null);
  const reportListScrollTop = useRafScrollReporter(setAcpListScrollTop);

  const [probingInstanceId, setProbingInstanceId] = useState<string | null>(
    null,
  );
  const [submittingMarket, setSubmittingMarket] = useState(false);
  const [submittingTarget, setSubmittingTarget] = useState<string | null>(null);
  const [customDialogOpen, setCustomDialogOpen] = useState(false);
  const [registeringCustom, setRegisteringCustom] = useState(false);
  const [uninstallTarget, setUninstallTarget] = useState<AcpProviderRow | null>(
    null,
  );

  useEffect(() => {
    const clear = () => setProbingInstanceId(null);
    const u1 = taskInvalidationRegistry.register("providerops", clear);
    const u2 = taskInvalidationRegistry.register("provider/ops", clear);
    return () => {
      u1();
      u2();
    };
  }, []);

  const catalog = marketQuery.data;
  const rows = useMemo(
    () =>
      buildAcpProviderRows({
        catalogEntries: catalog?.entries ?? [],
        statuses: statusesQuery.data ?? [],
        instances: instancesQuery.data ?? [],
        runtimes: runtimesQuery.data ?? [],
      }),
    [
      catalog?.entries,
      instancesQuery.data,
      runtimesQuery.data,
      statusesQuery.data,
    ],
  );

  const installedCount = useMemo(
    () => rows.filter((row) => row.installed).length,
    [rows],
  );
  const customCount = useMemo(
    () => rows.filter((row) => row.isCustomCommand).length,
    [rows],
  );
  const updatableCount = useMemo(
    () => rows.filter((row) => row.updatable).length,
    [rows],
  );

  useEffect(() => {
    onMetricsChange?.([
      { label: "已安装", value: installedCount },
      { label: "自定义命令", value: customCount },
      { label: "市场总数", value: rows.length },
      { label: "可更新", value: updatableCount },
    ]);
  }, [
    customCount,
    installedCount,
    onMetricsChange,
    rows.length,
    updatableCount,
  ]);

  const filteredRows = useMemo(
    () =>
      filterAcpProviderRows(rows, {
        status: statusFilter,
        distribution,
        updatesOnly,
        query,
      }),
    [distribution, query, rows, statusFilter, updatesOnly],
  );

  const { installedCore, installedOther, registryAvailable } = useMemo(
    () => partitionAcpProviderRows(filteredRows),
    [filteredRows],
  );

  const listItems = useMemo<AcpListStreamItem[]>(() => {
    const next: AcpListStreamItem[] = [];
    if (installedCore.length > 0) {
      next.push({
        kind: "header",
        key: "header:core",
        title: "核心原生引擎 · 已安装",
        count: installedCore.length,
      });
      for (const row of installedCore) {
        next.push({ kind: "row", key: `row:${row.id}`, row });
      }
    }
    if (installedOther.length > 0) {
      next.push({
        kind: "header",
        key: "header:other",
        title: "受管与自定义命令 · 已安装",
        count: installedOther.length,
      });
      for (const row of installedOther) {
        next.push({ kind: "row", key: `row:${row.id}`, row });
      }
    }
    if (registryAvailable.length > 0) {
      next.push({
        kind: "header",
        key: "header:registry",
        title: "官方 ACP 注册表",
        count: registryAvailable.length,
      });
      for (const row of registryAvailable) {
        next.push({ kind: "row", key: `row:${row.id}`, row });
      }
    }
    return next;
  }, [installedCore, installedOther, registryAvailable]);

  const listVirtualized =
    renderingFlags.conversationListVirtualization &&
    listItems.length >= VIRTUALIZATION_MIN_ITEMS;

  useRestoredScrollTop({
    ready: listItems.length > 0,
    resetKey: "acp-providers-list",
    scrollElementRef: listScrollRef,
    targetScrollTop: initialListScrollTop,
    virtualized: listVirtualized,
  });

  const activeRow =
    filteredRows.find(
      (item) => item.id === selectedId || item.driver === selectedId,
    ) ??
    filteredRows[0] ??
    null;

  const invalidateProviders = useCallback(async () => {
    await queryClient.invalidateQueries({ queryKey: providerKeys.root() });
  }, [queryClient]);

  const runTargetTask = useCallback(
    async (
      targetId: string,
      trackKey: string,
      submit: () => Promise<TaskView>,
    ) => {
      setSubmittingTarget(targetId);
      try {
        const task = await submit();
        trackSubmittedTask(trackKey, task);
      } catch (cause) {
        notify.error(formatRuntimeDiagnostic(cause), {
          dedupeKey: `ai-providers:acp:${targetId}:error`,
        });
      } finally {
        setSubmittingTarget(null);
      }
    },
    [trackSubmittedTask],
  );

  const handleRefreshCatalog = useCallback(async () => {
    setSubmittingMarket(true);
    try {
      const task = await refreshAcpMarketCatalog();
      trackSubmittedTask("market:refresh", task);
    } catch (cause) {
      notify.error(formatRuntimeDiagnostic(cause), {
        dedupeKey: "ai-providers:acp:refresh:error",
      });
    } finally {
      setSubmittingMarket(false);
    }
  }, [trackSubmittedTask]);

  const handleCheckAllUpdates = useCallback(async () => {
    setSubmittingMarket(true);
    try {
      const task = await checkAcpMarketUpdates();
      trackSubmittedTask("check:all", task);
    } catch (cause) {
      notify.error(formatRuntimeDiagnostic(cause), {
        dedupeKey: "ai-providers:acp:check-updates:error",
      });
    } finally {
      setSubmittingMarket(false);
    }
  }, [trackSubmittedTask]);

  const handleRegisterCustom = useCallback(
    async (input: {
      args: string[];
      displayName: string;
      executable: string;
    }) => {
      setRegisteringCustom(true);
      try {
        const created = await registerCustomProviderRuntime(input);
        await invalidateProviders();
        setStatusFilter("custom");
        setSelectedId(created.runtimeDriver ?? created.driver);
        setCustomDialogOpen(false);
        notify.success(`已登记「${input.displayName}」。`, {
          dedupeKey: "ai-providers:acp:register-custom",
        });
      } catch (cause) {
        notify.error(formatRuntimeDiagnostic(cause), {
          dedupeKey: "ai-providers:acp:register-custom:error",
        });
      } finally {
        setRegisteringCustom(false);
      }
    },
    [invalidateProviders, setSelectedId, setStatusFilter],
  );

  const handleProbeEngineAccount = useCallback(
    async (instanceId: string) => {
      setProbingInstanceId(instanceId);
      try {
        const task = await checkProviderRuntime(instanceId);
        trackSubmittedTask(`probe:${instanceId}`, task);
      } catch (cause) {
        setProbingInstanceId(null);
        notify.error(formatRuntimeDiagnostic(cause), {
          dedupeKey: `ai-providers:acp:probe:${instanceId}:error`,
        });
      }
    },
    [trackSubmittedTask],
  );

  const handleConfirmUninstall = useCallback(async () => {
    if (!uninstallTarget?.market) return;
    const target = uninstallTarget;
    setUninstallTarget(null);
    const entry = target.market!;
    const driver = entry.builtinDriver ?? entry.id;
    await runTargetTask(target.id, `maint:${target.id}`, () =>
      uninstallProviderRuntime(driver, entry.enabledInstances > 0),
    );
  }, [runTargetTask, uninstallTarget]);

  const offlineTooltip = catalog ? formatOfflineSourceTooltip(catalog) : null;
  const cacheTimeLabel = catalog
    ? `缓存时间：${formatMarketTimestamp(catalog.cachedAt ?? catalog.fetchedAt)}`
    : null;
  const sourceTooltip =
    offlineTooltip && cacheTimeLabel
      ? `${offlineTooltip}\n${cacheTimeLabel}`
      : (offlineTooltip ?? cacheTimeLabel);
  const degradedNotice = catalog ? formatDegradedCatalogNotice(catalog) : null;
  const lastNoticeRef = useRef<string | null>(null);
  const marketBusy = activeMarketTask !== null || submittingMarket;

  useEffect(() => {
    if (degradedNotice) {
      if (lastNoticeRef.current !== degradedNotice) {
        lastNoticeRef.current = degradedNotice;
        notify.warning(degradedNotice, {
          dedupeKey: ACP_MARKET_DEGRADED_NOTICE_KEY,
        });
      }
      return;
    }
    if (lastNoticeRef.current !== null) {
      lastNoticeRef.current = null;
      notify.dismissByDedupeKey(ACP_MARKET_DEGRADED_NOTICE_KEY);
    }
  }, [degradedNotice]);

  const loading =
    marketQuery.isLoading ||
    statusesQuery.isLoading ||
    instancesQuery.isLoading ||
    runtimesQuery.isLoading;

  const probeInstanceId = activeRow?.ledger
    ? activeRow.ledger.enabledInstances.some(
        (item) =>
          item.instanceId === selectedAccountByDriver[activeRow.ledger!.driver],
      )
      ? selectedAccountByDriver[activeRow.ledger.driver]
      : activeRow.ledger.defaultInstanceId
    : null;
  const selectedStatus = probeInstanceId
    ? ((statusesQuery.data ?? []).find(
        (item) => item.instance_id === probeInstanceId,
      ) ?? null)
    : null;
  const probeTask = probeInstanceId
    ? (activeProviderTasks.find((task) => {
        const raw = (task.metadata ??
          task.stages?.find((stage) => stage.metadata)?.metadata ??
          {}) as Record<string, unknown>;
        const action = typeof raw.action === "string" ? raw.action : undefined;
        const instanceId =
          typeof raw.instanceId === "string" ? raw.instanceId : undefined;
        return (
          instanceId === probeInstanceId && (action === "probe" || !action)
        );
      }) ?? null)
    : null;

  useEffect(() => {
    if (!onHeaderExtrasChange) return undefined;
    const hasSource = Boolean(catalog && sourceTooltip);
    if (!hasSource && !activeMarketTask) {
      onHeaderExtrasChange(null);
      return () => onHeaderExtrasChange(null);
    }
    onHeaderExtrasChange(
      <>
        {catalog && sourceTooltip ? (
          <LazyTooltip content={sourceTooltip}>
            <Badge
              className="cursor-help focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary-strong/55"
              tabIndex={0}
              tone={catalog.offline ? "update" : "create"}
            >
              {marketSourceLabel(catalog.source)}
            </Badge>
          </LazyTooltip>
        ) : null}
        {activeMarketTask ? (
          <Badge tone="primary">
            <Loader2 aria-hidden className="mr-1 size-3 animate-spin" />
            {formatTaskStageSummary(activeMarketTask)}
          </Badge>
        ) : null}
      </>,
    );
    return () => onHeaderExtrasChange(null);
  }, [activeMarketTask, catalog, onHeaderExtrasChange, sourceTooltip]);

  const combinedStatusValue: AcpCombinedStatusFilter = updatesOnly
    ? "updatable"
    : statusFilter;

  const statusOptions = useMemo<ToolbarSelectOption<AcpCombinedStatusFilter>[]>(
    () => [
      { value: "installed", label: `已安装 (${installedCount})` },
      { value: "all", label: `全部市场 (${rows.length})` },
      { value: "custom", label: `自定义命令 (${customCount})` },
      { value: "updatable", label: `可更新 (${updatableCount})` },
    ],
    [customCount, installedCount, rows.length, updatableCount],
  );

  const toolbarControls = useMemo<ResponsiveToolbarControlItem[]>(
    () => [
      {
        id: "status",
        activeCount: combinedStatusValue !== "installed" ? 1 : 0,
        overflowPriority: 10,
        render: () => (
          <ToolbarSingleSelectDropdown<AcpCombinedStatusFilter>
            active={combinedStatusValue !== "installed"}
            ariaLabel="安装状态筛选"
            icon={<Filter aria-hidden className="size-3.5" />}
            onChange={(next) => {
              if (next === "updatable") {
                setStatusFilter("installed");
                setUpdatesOnly(true);
                return;
              }
              setStatusFilter(next);
              setUpdatesOnly(false);
            }}
            options={statusOptions}
            value={combinedStatusValue}
          />
        ),
      },
      {
        id: "distribution",
        activeCount: distribution !== "all" ? 1 : 0,
        overflowPriority: 20,
        render: () => (
          <ToolbarSingleSelectDropdown<MarketDistributionFilter>
            active={distribution !== "all"}
            ariaLabel="分发方式筛选"
            icon={<Package aria-hidden className="size-3.5" />}
            onChange={(next) => setDistribution(next)}
            options={DISTRIBUTION_OPTIONS}
            value={distribution}
          />
        ),
      },
    ],
    [
      combinedStatusValue,
      distribution,
      setDistribution,
      setStatusFilter,
      setUpdatesOnly,
      statusOptions,
    ],
  );

  const toolbarActions = useMemo<ResponsiveToolbarActionItem[]>(
    () => [
      {
        id: "check-updates",
        disabled: marketBusy,
        icon: marketBusy ? (
          <Loader2 aria-hidden className="size-4 animate-spin" />
        ) : (
          <ArrowUpCircle aria-hidden className="size-4" />
        ),
        label: "检查更新",
        onClick: () => void handleCheckAllUpdates(),
        role: "direct",
        text: "检查更新",
      },
      {
        id: "register-custom",
        icon: <Plus aria-hidden className="size-4" />,
        label: "登记自定义命令",
        onClick: () => setCustomDialogOpen(true),
        role: "dialog",
        text: "登记自定义命令",
      },
      {
        id: "refresh-catalog",
        disabled: marketBusy,
        icon: marketBusy ? (
          <Loader2 aria-hidden className="size-4 animate-spin" />
        ) : (
          <RefreshCw aria-hidden className="size-4" />
        ),
        label: "刷新目录",
        onClick: () => void handleRefreshCatalog(),
        primary: true,
        role: "primary",
        text: "刷新目录",
      },
    ],
    [handleCheckAllUpdates, handleRefreshCatalog, marketBusy],
  );

  return (
    <div className="flex h-full min-h-0 flex-col gap-3">
      <WorkspaceToolbarSlot>
        <ResponsiveDataToolbar
          actions={toolbarActions}
          ariaLabel="ACP 引擎与市场工具栏"
          compact
          controls={toolbarControls}
          search={{
            ariaLabel: "搜索 ACP 引擎或市场条目",
            commitDelayMs: 200,
            onChange: (value) => setQuery(value),
            placeholder: "搜索 ACP 引擎名称或 ID",
            value: query,
          }}
        />
      </WorkspaceToolbarSlot>

      {loading ? (
        <AppSkeleton label="Loading" layout="columns" scope="content" />
      ) : filteredRows.length === 0 ? (
        <EmptyState
          actions={
            statusFilter !== "all" ? (
              <Button
                onClick={() => {
                  setStatusFilter("all");
                  setDistribution("all");
                  setUpdatesOnly(false);
                  setQuery("");
                }}
                size="sm"
                variant="outline"
              >
                浏览全部市场
              </Button>
            ) : undefined
          }
          description="没有匹配当前筛选条件的 ACP 引擎或市场条目。"
          icon={<Store className="size-5" />}
          title="没有匹配的 ACP 条目"
        />
      ) : (
        <ResizableColumns
          ariaLabel="调整 ACP 列表与详情列宽"
          className="conversation-surface h-full min-h-0 flex-1 rounded-2xl shadow-[0_18px_42px_rgb(var(--theme-panel-shadow)/0.18)]"
          columns={[
            { defaultWeight: 0.42, minSize: "260px" },
            { defaultWeight: 0.58, minSize: "320px" },
          ]}
          storageKey="ai-providers.acp.columns"
        >
          <ColumnPanel
            badge={<Badge tone="neutral">{filteredRows.length}</Badge>}
            icon={<Store size={16} />}
            onScroll={(event) =>
              reportListScrollTop(event.currentTarget.scrollTop)
            }
            scrollRef={listScrollRef}
            scrollRole="local"
            title="ACP 列表"
          >
            <div className="p-2.5">
              <RenderActivityProvider scrollElementRef={listScrollRef}>
                <div className="render-safe-scroll-content">
                  <VirtualizedCollection
                    className={
                      listVirtualized ? undefined : "flex flex-col gap-1.5"
                    }
                    deferredRenderingEnabled={
                      renderingFlags.deferredSkeletonRendering &&
                      listVirtualized
                    }
                    enabled={renderingFlags.conversationListVirtualization}
                    estimateSize={(item) => (item.kind === "header" ? 28 : 74)}
                    fallback={(item) =>
                      item.kind === "header" ? (
                        <div
                          aria-hidden="true"
                          className="h-6 w-32 rounded-full bg-theme-control/50"
                        />
                      ) : (
                        <div
                          aria-hidden="true"
                          className="h-[68px] animate-pulse rounded-xl border border-theme-card-border/45 bg-theme-control/25"
                        />
                      )
                    }
                    gap={6}
                    getItemKey={(item) => item.key}
                    items={listItems}
                    minItems={VIRTUALIZATION_MIN_ITEMS}
                    renderItem={(item) =>
                      item.kind === "header" ? (
                        <h3 className="px-1 pt-1 text-label-caps uppercase text-on-surface-variant">
                          {item.title} ({item.count})
                        </h3>
                      ) : (
                        <AcpProviderListRow
                          active={item.row.id === activeRow?.id}
                          activeTask={activeTaskForTarget(item.row.id)}
                          onSelect={() => setSelectedId(item.row.id)}
                          row={item.row}
                        />
                      )
                    }
                    scrollElementRef={listScrollRef}
                    size="compact"
                  />
                </div>
              </RenderActivityProvider>
            </div>
          </ColumnPanel>

          {activeRow ? (
            <AcpProviderDetailPanel
              activeTask={activeTaskForTarget(activeRow.id)}
              checkingMarket={marketBusy || submittingTarget === activeRow.id}
              onCheckUpdate={() => {
                if (!activeRow.market) return;
                void runTargetTask(activeRow.id, `check:${activeRow.id}`, () =>
                  checkAcpMarketUpdates(activeRow.id),
                );
              }}
              onInstall={(form) => {
                if (!activeRow.market) return;
                void runTargetTask(activeRow.id, `maint:${activeRow.id}`, () =>
                  installAcpMarketRuntime(activeRow.id, form),
                );
              }}
              onOpenAccounts={onOpenAccounts}
              onProbe={(instanceId) =>
                void handleProbeEngineAccount(instanceId)
              }
              onRequestUninstall={() => setUninstallTarget(activeRow)}
              onSelectProbeInstance={(driver, instanceId) =>
                setSelectedAccount(driver, instanceId)
              }
              onUpgrade={(form) => {
                if (!activeRow.market) return;
                void runTargetTask(activeRow.id, `maint:${activeRow.id}`, () =>
                  upgradeAcpMarketRuntime(activeRow.id, form),
                );
              }}
              probeInstanceId={probeInstanceId}
              probeTask={probeTask}
              probing={
                Boolean(probeInstanceId) &&
                (probingInstanceId === probeInstanceId || Boolean(probeTask))
              }
              row={activeRow}
              selectedStatus={selectedStatus}
            />
          ) : (
            <EmptyPanel>选择一个 ACP 引擎查看详情</EmptyPanel>
          )}
        </ResizableColumns>
      )}

      <CustomAcpCommandDialog
        busy={registeringCustom}
        onClose={() => setCustomDialogOpen(false)}
        onSubmit={(input) => void handleRegisterCustom(input)}
        open={customDialogOpen}
      />

      <ConfirmDialog
        busy={
          uninstallTarget !== null && submittingTarget === uninstallTarget.id
        }
        confirmLabel="确认安全卸载"
        layer="top"
        message={
          uninstallTarget
            ? `将停用并卸载「${uninstallTarget.name}」的受管运行时文件。若存在活跃会话租约，后端会自动拦截。`
            : ""
        }
        onClose={() => setUninstallTarget(null)}
        onConfirm={() => void handleConfirmUninstall()}
        open={uninstallTarget !== null}
        title="安全卸载 ACP 运行时"
        tone="danger"
      />
    </div>
  );
}

function AcpProviderListRow({
  active,
  activeTask,
  onSelect,
  row,
}: {
  active: boolean;
  activeTask: TaskView | null;
  onSelect: () => void;
  row: AcpProviderRow;
}) {
  const statusBadge = row.market
    ? marketEntryBadge(row.market)
    : {
        label: row.installed ? "已安装" : "未安装",
        tone: row.installed ? ("create" as const) : ("neutral" as const),
      };

  return (
    <Button
      aria-current={active ? "true" : undefined}
      className={clsx(
        "group flex h-auto w-full items-center justify-start gap-3 whitespace-normal rounded-xl border px-3 py-2.5 text-left font-normal transition-all",
        active
          ? "border-theme-nav-active-border bg-theme-nav-active text-theme-nav-active-fg shadow-[inset_0_1px_0_rgb(var(--theme-inset-highlight)/0.18)] hover:bg-theme-nav-active"
          : "border-transparent text-on-surface hover:border-theme-control-border hover:bg-theme-nav-hover",
      )}
      onClick={onSelect}
      type="button"
      variant="ghost"
    >
      <AppBrandBadge
        appKind={row.brand}
        className="size-9 shrink-0 rounded-xl"
        displayName={row.name}
        iconClassName="size-5"
      />
      <span className="min-w-0 flex-1">
        <span className="flex min-w-0 flex-wrap items-center gap-1.5">
          <TruncatedText className="text-body-sm font-semibold">
            {row.name}
          </TruncatedText>
          {row.ledger ? (
            <Badge tone="neutral">
              {engineOriginLabel(row.ledger.source, row.ledger.form)}
            </Badge>
          ) : null}
          {row.version ? <Badge tone="neutral">v{row.version}</Badge> : null}
        </span>
        <span className="mt-1 flex min-w-0 flex-wrap items-center gap-1.5 text-label-caps text-on-surface-variant">
          {row.ledger ? (
            <Badge
              tone={row.ledger.enabledAccountCount > 0 ? "create" : "neutral"}
            >
              启用账号 {row.ledger.enabledAccountCount}
            </Badge>
          ) : (
            (row.market?.distributions ?? []).map((dist) => (
              <Badge key={dist.kind} tone="neutral">
                {distributionLabel(dist.kind)}
              </Badge>
            ))
          )}
        </span>
      </span>
      <span className="flex shrink-0 flex-col items-end gap-1">
        {activeTask ? (
          <Badge tone="primary">
            <Loader2 aria-hidden className="mr-1 size-3 animate-spin" />
            {formatTaskStageSummary(activeTask)}
          </Badge>
        ) : (
          <Badge tone={statusBadge.tone}>{statusBadge.label}</Badge>
        )}
        <ChevronRight
          aria-hidden
          className="size-4 text-on-surface-variant/70 transition-transform group-hover:translate-x-0.5"
        />
      </span>
    </Button>
  );
}
