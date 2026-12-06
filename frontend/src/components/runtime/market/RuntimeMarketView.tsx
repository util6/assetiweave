import { useCallback, useMemo, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { ArrowUpCircle, Loader2, RefreshCw, Store } from "lucide-react";
import {
  acpMarketCatalogQueryOptions,
  providerKeys,
} from "../../../app/query/providerQueries";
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
import { ConfirmDialog } from "../../common/ConfirmDialog";
import {
  DataToolbar,
  ToolbarCluster,
  ToolbarSearch,
} from "../../common/DataToolbar";
import { PageMetrics } from "../../common/PageMetrics";
import { PillTabs, type PillTabItem } from "../../common/PillTabs";
import { Badge } from "../../foundation/Badge";
import { EmptyState } from "../../foundation/EmptyState";
import { Panel } from "../../foundation/Panel";
import { AppSkeleton } from "../../foundation/skeleton";
import { ResizableColumns } from "../../layout/ResizableColumns";
import { Button } from "../../ui/button";
import {
  formatTaskStageSummary,
  useProviderTaskProgress,
} from "../useProviderTaskProgress";
import { RuntimeMarketDetailPanel } from "./RuntimeMarketDetailPanel";
import { RuntimeMarketRow } from "./RuntimeMarketRow";
import {
  filterMarketEntries,
  formatMarketTimestamp,
  formatOfflineNotice,
  formatRuntimeDiagnostic,
  isMarketEntryUpdatable,
  marketSourceLabel,
  type MarketDistributionFilter,
} from "./runtimeMarketModel";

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
  const queryClient = useQueryClient();
  const marketQuery = useQuery(acpMarketCatalogQueryOptions());
  const {
    activeMarketTask,
    activeTaskForTarget,
    latestFailureForTarget,
    trackSubmittedTask,
  } = useProviderTaskProgress();

  const [query, setQuery] = useState("");
  const [distribution, setDistribution] =
    useState<MarketDistributionFilter>("all");
  const [updatesOnly, setUpdatesOnly] = useState(false);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [actionErrors, setActionErrors] = useState<Record<string, string>>({});
  const [submittingAction, setSubmittingAction] = useState<string | null>(null);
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

  const setErrorFor = useCallback((key: string, message: string | null) => {
    setActionErrors((prev) => {
      if (!message) {
        if (!(key in prev)) return prev;
        const next = { ...prev };
        delete next[key];
        return next;
      }
      return { ...prev, [key]: message };
    });
  }, []);

  const handleRefreshCatalog = useCallback(async () => {
    setErrorFor("__market__", null);
    setSubmittingAction("refresh");
    try {
      const task = await refreshAcpMarketCatalog();
      trackSubmittedTask("market:refresh", task);
      setNotice("已提交 ACP 市场目录刷新任务，进度见任务中心。");
      await queryClient.invalidateQueries({ queryKey: providerKeys.acpMarket() });
    } catch (cause) {
      setErrorFor("__market__", formatRuntimeDiagnostic(cause));
    } finally {
      setSubmittingAction(null);
    }
  }, [queryClient, setErrorFor, trackSubmittedTask]);

  const handleCheckUpdates = useCallback(
    async (agentId?: string) => {
      const errorKey = agentId ?? "__market__";
      setErrorFor(errorKey, null);
      setSubmittingAction(agentId ? `check:${agentId}` : "check_all");
      try {
        const task = await checkAcpMarketUpdates(agentId);
        trackSubmittedTask(`check:${agentId ?? "all"}`, task);
        setNotice(
          agentId
            ? `已提交「${agentId}」的更新检查任务。`
            : "已提交全量 ACP 更新检查任务，进度见任务中心。",
        );
      } catch (cause) {
        setErrorFor(errorKey, formatRuntimeDiagnostic(cause));
      } finally {
        setSubmittingAction(null);
      }
    },
    [setErrorFor, trackSubmittedTask],
  );

  const handleInstall = useCallback(
    async (entry: AcpMarketEntryView, form: AcpDistributionKind) => {
      setErrorFor(entry.id, null);
      setSubmittingAction(`install:${entry.id}`);
      try {
        const task = await installAcpMarketRuntime(entry.id, form);
        trackSubmittedTask(`maint:${entry.id}`, task);
        setNotice(`已提交「${entry.name}」安装任务，进度见任务中心。`);
      } catch (cause) {
        setErrorFor(entry.id, formatRuntimeDiagnostic(cause));
      } finally {
        setSubmittingAction(null);
      }
    },
    [setErrorFor, trackSubmittedTask],
  );

  const handleUpgrade = useCallback(
    async (entry: AcpMarketEntryView, form: AcpDistributionKind) => {
      setErrorFor(entry.id, null);
      setSubmittingAction(`upgrade:${entry.id}`);
      try {
        const task = await upgradeAcpMarketRuntime(entry.id, form);
        trackSubmittedTask(`maint:${entry.id}`, task);
        setNotice(`已提交「${entry.name}」升级任务，进度见任务中心。`);
      } catch (cause) {
        setErrorFor(entry.id, formatRuntimeDiagnostic(cause));
      } finally {
        setSubmittingAction(null);
      }
    },
    [setErrorFor, trackSubmittedTask],
  );

  const handleConfirmUninstall = useCallback(async () => {
    if (!uninstallTarget) return;
    const target = uninstallTarget;
    setErrorFor(target.id, null);
    setSubmittingAction(`uninstall:${target.id}`);
    try {
      const task = await uninstallProviderRuntime(
        target.id,
        target.enabledInstances > 0,
      );
      trackSubmittedTask(`maint:${target.id}`, task);
      setUninstallTarget(null);
      setNotice(`已提交「${target.name}」安全卸载任务，进度见任务中心。`);
    } catch (cause) {
      setUninstallTarget(null);
      setErrorFor(target.id, formatRuntimeDiagnostic(cause));
    } finally {
      setSubmittingAction(null);
    }
  }, [setErrorFor, trackSubmittedTask, uninstallTarget]);

  const offlineBanner = catalog ? formatOfflineNotice(catalog) : null;
  const marketBusy =
    activeMarketTask !== null ||
    submittingAction === "refresh" ||
    submittingAction === "check_all";

  const activeEntryTask = activeEntry
    ? activeTaskForTarget(activeEntry.id)
    : null;
  const activeEntryFailure = activeEntry
    ? (actionErrors[activeEntry.id] ?? latestFailureForTarget(activeEntry.id))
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
              <Badge tone={catalog.offline ? "update" : "create"}>
                {marketSourceLabel(catalog.source)}
              </Badge>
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
          <div className="flex items-center gap-2">
            <Button
              disabled={marketBusy}
              onClick={() => void handleCheckUpdates()}
              size="sm"
              variant="outline"
            >
              {marketBusy ? (
                <Loader2 aria-hidden className="mr-1.5 size-4 animate-spin" />
              ) : (
                <ArrowUpCircle aria-hidden className="mr-1.5 size-4" />
              )}
              检查更新
            </Button>
            <Button
              disabled={marketBusy}
              onClick={() => void handleRefreshCatalog()}
              size="sm"
              variant="default"
            >
              {marketBusy ? (
                <Loader2 aria-hidden className="mr-1.5 size-4 animate-spin" />
              ) : (
                <RefreshCw aria-hidden className="mr-1.5 size-4" />
              )}
              刷新目录
            </Button>
          </div>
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
            <Button
              aria-pressed={updatesOnly}
              onClick={() => setUpdatesOnly((prev) => !prev)}
              size="sm"
              variant={updatesOnly ? "default" : "outline"}
            >
              仅看可更新 ({updatableCount})
            </Button>
          </>
        }
      />

      {offlineBanner ? (
        <Panel className="shrink-0" padding="sm">
          <p className="text-body-sm text-status-update">{offlineBanner}</p>
        </Panel>
      ) : null}
      {notice ? (
        <Panel className="shrink-0" padding="sm">
          <p className="text-body-sm text-on-surface-variant">{notice}</p>
        </Panel>
      ) : null}
      {actionErrors.__market__ ? (
        <Panel className="shrink-0" padding="sm">
          <p className="text-body-sm text-status-remove">
            {actionErrors.__market__}
          </p>
        </Panel>
      ) : null}

      <p className="shrink-0 text-label-caps text-on-surface-variant">
        Claude、Codex、Antigravity 已由内置主力驱动深度托管并已自动去重，请在「已装运行时与模型」中管理。
      </p>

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
              activeTask={activeEntryTask}
              checkingMarket={marketBusy}
              entry={activeEntry}
              failureDiagnostic={activeEntryFailure}
              onCheckUpdate={() => void handleCheckUpdates(activeEntry.id)}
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
          uninstallTarget !== null &&
          submittingAction === `uninstall:${uninstallTarget.id}`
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
