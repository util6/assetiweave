import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { ArrowUpCircle, Filter, Loader2, RefreshCw, Store } from "lucide-react";
import { acpMarketCatalogQueryOptions } from "../../../app/query/providerQueries";
import { notify } from "../../../store/notifications/notificationStore";
import {
  checkAcpMarketUpdates,
  installAcpMarketRuntime,
  refreshAcpMarketCatalog,
  uninstallProviderRuntime,
  upgradeAcpMarketRuntime,
} from "../../../services/agentProviders";
import type {
  AcpDistributionKind,
  AcpMarketEntryView,
} from "../../../types/agentProviders";
import type { TaskView } from "../../../types/taskCenter";
import { ConfirmDialog } from "../../common/ConfirmDialog";
import {
  DataToolbar,
  ToolbarActionButton,
  ToolbarCluster,
  ToolbarSearch,
} from "../../common/DataToolbar";
import { PageMetrics } from "../../common/PageMetrics";
import { PillTabs, type PillTabItem } from "../../common/PillTabs";
import { Badge } from "../../foundation/Badge";
import { EmptyState } from "../../foundation/EmptyState";
import { AppSkeleton } from "../../foundation/skeleton";
import { ResizableColumns } from "../../layout/ResizableColumns";
import { LazyTooltip } from "../../ui/tooltip";
import {
  formatTaskStageSummary,
  useProviderTaskProgress,
} from "../useProviderTaskProgress";
import { RuntimeMarketDetailPanel } from "./RuntimeMarketDetailPanel";
import { RuntimeMarketRow } from "./RuntimeMarketRow";
import {
  filterMarketEntries,
  formatDegradedCatalogNotice,
  formatMarketTimestamp,
  formatOfflineSourceTooltip,
  formatRuntimeDiagnostic,
  isMarketEntryUpdatable,
  marketSourceLabel,
  type MarketDistributionFilter,
} from "./runtimeMarketModel";

const ACP_MARKET_DEGRADED_NOTICE_KEY = "runtime:acp-market:degraded-notice";

const DISTRIBUTION_TABS: PillTabItem<MarketDistributionFilter>[] = [
  { id: "all", label: "全部" },
  { id: "binary_archive", label: "二进制包" },
  { id: "npx", label: "npx" },
  { id: "uvx", label: "uvx" },
];

/**
 * 一级「运行时管理」工作区内的独立「ACP 市场」视图（Issue 380）。
 *
 * 专职管理官方 ACP 注册表目录与受管 ACP 运行时包交付；对话 Adapter 市场与
 * 网页同步市场保持各自独立自治，绝不混入同一面板。
 */
export function RuntimeMarketView() {
  const marketQuery = useQuery(acpMarketCatalogQueryOptions());
  const {
    activeMarketTask,
    activeTaskForTarget,
    trackSubmittedTask,
  } = useProviderTaskProgress();

  const [query, setQuery] = useState("");
  const [distribution, setDistribution] =
    useState<MarketDistributionFilter>("all");
  const [updatesOnly, setUpdatesOnly] = useState(false);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [submittingMarket, setSubmittingMarket] = useState(false);
  const [submittingTarget, setSubmittingTarget] = useState<string | null>(null);
  const [uninstallTarget, setUninstallTarget] =
    useState<AcpMarketEntryView | null>(null);

  const catalog = marketQuery.data;
  const entries = useMemo(() => catalog?.entries ?? [], [catalog?.entries]);
  const updatableCount = useMemo(
    () => entries.filter(isMarketEntryUpdatable).length,
    [entries],
  );
  const filteredEntries = useMemo(
    () =>
      filterMarketEntries(entries, {
        query,
        distribution,
        updatesOnly,
      }),
    [distribution, entries, query, updatesOnly],
  );

  const activeEntry =
    filteredEntries.find((item) => item.id === selectedId) ??
    filteredEntries[0] ??
    null;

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
          dedupeKey: `runtime:market:target:${targetId}:error`,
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
        dedupeKey: "runtime:market:refresh:error",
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
        dedupeKey: "runtime:market:check-updates:error",
      });
    } finally {
      setSubmittingMarket(false);
    }
  }, [trackSubmittedTask]);

  const handleCheckEntryUpdate = useCallback(
    (entry: AcpMarketEntryView) =>
      runTargetTask(entry.id, `check:${entry.id}`, () =>
        checkAcpMarketUpdates(entry.id),
      ),
    [runTargetTask],
  );

  const handleInstall = useCallback(
    (entry: AcpMarketEntryView, form: AcpDistributionKind) =>
      runTargetTask(entry.id, `maint:${entry.id}`, () =>
        installAcpMarketRuntime(entry.id, form),
      ),
    [runTargetTask],
  );

  const handleUpgrade = useCallback(
    (entry: AcpMarketEntryView, form: AcpDistributionKind) =>
      runTargetTask(entry.id, `maint:${entry.id}`, () =>
        upgradeAcpMarketRuntime(entry.id, form),
      ),
    [runTargetTask],
  );

  const handleConfirmUninstall = useCallback(async () => {
    if (!uninstallTarget) return;
    const target = uninstallTarget;
    setUninstallTarget(null);
    await runTargetTask(target.id, `maint:${target.id}`, () =>
      uninstallProviderRuntime(target.id, target.enabledInstances > 0),
    );
  }, [runTargetTask, uninstallTarget]);

  const offlineTooltip = catalog ? formatOfflineSourceTooltip(catalog) : null;
  const degradedNotice = catalog ? formatDegradedCatalogNotice(catalog) : null;
  const lastBroadcastNoticeRef = useRef<string | null>(null);
  const marketBusy = activeMarketTask !== null || submittingMarket;

  useEffect(() => {
    if (degradedNotice) {
      if (lastBroadcastNoticeRef.current !== degradedNotice) {
        lastBroadcastNoticeRef.current = degradedNotice;
        notify.warning(degradedNotice, {
          dedupeKey: ACP_MARKET_DEGRADED_NOTICE_KEY,
        });
      }
      return;
    }
    if (lastBroadcastNoticeRef.current !== null) {
      lastBroadcastNoticeRef.current = null;
      notify.dismissByDedupeKey(ACP_MARKET_DEGRADED_NOTICE_KEY);
    }
  }, [degradedNotice]);

  const activeEntryTask = activeEntry
    ? activeTaskForTarget(activeEntry.id)
    : null;

  return (
    <div className="flex h-full min-h-0 flex-col gap-3">
      <div className="flex shrink-0 flex-wrap items-center justify-between gap-3">
        <PageMetrics
          metrics={[
            { label: "市场条目", value: entries.length },
            {
              label: "已安装",
              value: entries.filter((item) => item.installed).length,
            },
            { label: "可更新", value: updatableCount },
          ]}
        />
        <div className="flex flex-wrap items-center gap-2">
          {catalog ? (
            <>
              {offlineTooltip ? (
                <LazyTooltip content={offlineTooltip}>
                  <Badge
                    className="cursor-help focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary-strong/55"
                    tabIndex={0}
                    tone={catalog.offline ? "update" : "create"}
                  >
                    {marketSourceLabel(catalog.source)}
                  </Badge>
                </LazyTooltip>
              ) : (
                <Badge tone={catalog.offline ? "update" : "create"}>
                  {marketSourceLabel(catalog.source)}
                </Badge>
              )}
              <span className="text-label-caps text-on-surface-variant">
                缓存时间：
                {formatMarketTimestamp(catalog.cachedAt ?? catalog.fetchedAt)}
              </span>
            </>
          ) : null}
          {activeMarketTask ? (
            <Badge tone="primary">
              <Loader2 aria-hidden className="mr-1 size-3 animate-spin" />
              {formatTaskStageSummary(activeMarketTask)}
            </Badge>
          ) : null}
        </div>
      </div>

      <DataToolbar
        actions={
          <>
            <ToolbarActionButton
              disabled={marketBusy}
              icon={
                marketBusy ? (
                  <Loader2 aria-hidden className="size-4 animate-spin" />
                ) : (
                  <ArrowUpCircle aria-hidden className="size-4" />
                )
              }
              label="检查更新"
              onClick={() => void handleCheckAllUpdates()}
              text="检查更新"
            />
            <ToolbarActionButton
              disabled={marketBusy}
              icon={
                marketBusy ? (
                  <Loader2 aria-hidden className="size-4 animate-spin" />
                ) : (
                  <RefreshCw aria-hidden className="size-4" />
                )
              }
              label="刷新目录"
              onClick={() => void handleRefreshCatalog()}
              primary
              text="刷新目录"
            />
          </>
        }
        ariaLabel="ACP 市场筛选与刷新工具栏"
        compact
        leading={
          <>
            <ToolbarSearch
              ariaLabel="搜索 ACP 市场条目"
              onChange={(value) => setQuery(value)}
              placeholder="搜索 ACP 代理名称或 ID"
              value={query}
            />
            <ToolbarCluster ariaLabel="分发方式筛选">
              <PillTabs<MarketDistributionFilter>
                activeId={distribution}
                ariaLabel="分发方式筛选"
                items={DISTRIBUTION_TABS}
                onSelect={(id) => setDistribution(id)}
                size="sm"
              />
            </ToolbarCluster>
            <ToolbarActionButton
              icon={<Filter aria-hidden className="size-4" />}
              label={`仅看可更新 (${updatableCount})`}
              onClick={() => setUpdatesOnly((prev) => !prev)}
              primary={updatesOnly}
              text={`仅看可更新 (${updatableCount})`}
            />
          </>
        }
      />

      {marketQuery.isLoading ? (
        <AppSkeleton label="Loading" layout="columns" />
      ) : marketQuery.error ? (
        <EmptyState
          description={formatRuntimeDiagnostic(marketQuery.error)}
          icon={<Store className="size-5" />}
          title="读取 ACP 市场目录失败"
        />
      ) : filteredEntries.length === 0 ? (
        <EmptyState
          description="没有匹配当前关键词或分发形态的 ACP 运行时条目。"
          icon={<Store className="size-5" />}
          title="无匹配市场条目"
        />
      ) : (
        <ResizableColumns
          ariaLabel="ACP 市场目录与详情"
          className="min-h-0 flex-1"
          columns={[{ defaultWeight: 38 }, { defaultWeight: 62 }]}
          minimumWidth={720}
          storageKey="runtime.market.columns"
        >
          <div className="flex h-full min-h-0 flex-col gap-1.5 overflow-y-auto pr-1">
            {filteredEntries.map((entry) => (
              <RuntimeMarketRow
                active={entry.id === activeEntry?.id}
                activeTask={activeTaskForTarget(entry.id)}
                entry={entry}
                key={entry.id}
                onSelect={() => setSelectedId(entry.id)}
              />
            ))}
          </div>

          {activeEntry ? (
            <RuntimeMarketDetailPanel
              activeTask={
                activeEntryTask ??
                (submittingTarget === activeEntry.id
                  ? ({
                      id: `submitting:${activeEntry.id}`,
                      kind: "providerops",
                      title: "正在提交任务",
                      state: "pending",
                      stages: [],
                      metrics: [],
                      failures: [],
                      capabilities: {
                        cancellable: false,
                        retryable: false,
                        clearable: false,
                      },
                      revision: 0,
                    } satisfies TaskView)
                  : null)
              }
              checkingMarket={marketBusy}
              entry={activeEntry}
              key={activeEntry.id}
              onCheckUpdate={() => void handleCheckEntryUpdate(activeEntry)}
              onInstall={(form) => void handleInstall(activeEntry, form)}
              onRequestUninstall={() => setUninstallTarget(activeEntry)}
              onUpgrade={(form) => void handleUpgrade(activeEntry, form)}
            />
          ) : (
            <EmptyState title="选择一个 ACP 代理查看详情" />
          )}
        </ResizableColumns>
      )}

      <ConfirmDialog
        busy={
          uninstallTarget !== null && submittingTarget === uninstallTarget.id
        }
        confirmLabel="确认安全卸载"
        message={
          uninstallTarget
            ? uninstallTarget.enabledInstances > 0
              ? `即将移除「${uninstallTarget.name}」的应用受管版本目录。检测到当前有 ${uninstallTarget.enabledInstances} 个已启用的关联实例，确认后将先停用这些实例再执行卸载；若存在活跃会话租约，卸载仍会被安全拦截。`
              : `确认移除「${uninstallTarget.name}」的应用受管版本目录？若存在活跃会话租约，卸载将被安全拦截。`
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
