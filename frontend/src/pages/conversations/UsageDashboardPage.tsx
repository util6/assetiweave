import React, { useState, useEffect, useCallback, useRef } from "react";
import type {
  UsageDashboardDto,
  UsageDashboardFilter,
} from "../../types/usage";
import { getConversationUsageDashboard } from "../../services/usage";
import {
  syncConversations,
  type ConversationSyncMode,
} from "../../services/conversations";
import { useOptionalConversationSync } from "../../app/backgroundTasks/ConversationSyncProvider";
import { taskInvalidationRegistry } from "../../app/backgroundTasks/taskInvalidationRegistry";
import { UsageHeader } from "../../components/conversations/usage/UsageHeader";
import {
  UsageToolbar,
  type TimeRangeValue,
} from "../../components/conversations/usage/UsageToolbar";
import { UsageHeroCard } from "../../components/conversations/usage/UsageHeroCard";
import { UsageTrendChart } from "../../components/conversations/usage/UsageTrendChart";
import { UsageBreakdownTables } from "../../components/conversations/usage/UsageBreakdownTables";
import { AppSkeleton } from "../../components/foundation/skeleton";
import { AlertCircle } from "lucide-react";
import { useAppUiStore } from "../../store/ui/appUiStore";
import type { AppShortcut } from "../../types";

interface UsageDashboardPageProps {
  appShortcuts?: AppShortcut[];
}

/** 对话同步任务终态后自动刷新看板：category 与 kind 双口径兜底。 */
const SYNC_INVALIDATION_KEYS = [
  "conversation/sync",
  "conversation/session_sync",
  "conversationsync",
];

/** 同一批同步终态回调可能在极短时间内连发，合并为一次看板查询。 */
const AUTO_REFRESH_DEBOUNCE_MS = 150;

export const UsageDashboardPage: React.FC<UsageDashboardPageProps> = ({
  appShortcuts = [],
}) => {
  const [timeRange, setTimeRange] = useState<TimeRangeValue>("last_30_days");
  const [startDate, setStartDate] = useState<string | null>(null);
  const [endDate, setEndDate] = useState<string | null>(null);
  const [selectedInstance, setSelectedInstance] = useState<string>("all");
  const [selectedProject, setSelectedProject] = useState<string>("all");
  const [dashboard, setDashboard] = useState<UsageDashboardDto | null>(null);
  const [loading, setLoading] = useState<boolean>(true);
  const [refreshing, setRefreshing] = useState<boolean>(false);
  const [startingSync, setStartingSync] = useState<boolean>(false);
  const [lastRefreshedAt, setLastRefreshedAt] = useState<Date | null>(null);
  const [error, setError] = useState<string | null>(null);

  const conversationSync = useOptionalConversationSync();
  const syncTask = conversationSync?.taskFor("session") ?? null;
  const handledSyncTaskIdRef = useRef<string | null>(
    syncTask &&
      (syncTask.status === "completed" ||
        syncTask.status === "partial_success" ||
        syncTask.status === "failed" ||
        syncTask.status === "cancelled")
      ? syncTask.id
      : null,
  );

  const loadDashboard = useCallback(
    async (isBackground = false) => {
      if (isBackground) setRefreshing(true);
      else setLoading(true);
      setError(null);
      try {
        const filter: UsageDashboardFilter = {
          timeRange,
          startDate,
          endDate,
          sourceId: selectedInstance === "all" ? undefined : selectedInstance,
          projectPath: selectedProject === "all" ? undefined : selectedProject,
          timezoneOffsetMinutes: -new Date().getTimezoneOffset(),
        };
        const data = await getConversationUsageDashboard(filter);
        setDashboard(data);
        setLastRefreshedAt(new Date());
      } catch (err) {
        setError(err instanceof Error ? err.message : String(err));
      } finally {
        if (isBackground) setRefreshing(false);
        else setLoading(false);
      }
    },
    [timeRange, startDate, endDate, selectedInstance, selectedProject],
  );

  // 失效回调读取最新筛选条件下的 loadDashboard，但注册本身不随筛选重建。
  const loadDashboardRef = useRef(loadDashboard);
  useEffect(() => {
    loadDashboardRef.current = loadDashboard;
  }, [loadDashboard]);

  const refreshTimerRef = useRef<number | null>(null);
  const scheduleAutoRefresh = useCallback(() => {
    if (refreshTimerRef.current !== null) return;
    refreshTimerRef.current = window.setTimeout(() => {
      refreshTimerRef.current = null;
      void loadDashboardRef.current(true);
    }, AUTO_REFRESH_DEBOUNCE_MS);
  }, []);

  // 常规对话同步完成后自动刷新看板（ADR-0017 领域失效中心）。
  useEffect(() => {
    const handleSyncTerminal = () => {
      scheduleAutoRefresh();
    };
    const unregisterCallbacks = SYNC_INVALIDATION_KEYS.map((key) =>
      taskInvalidationRegistry.register(key, handleSyncTerminal),
    );
    return () => {
      for (const unregister of unregisterCallbacks) unregister();
      if (refreshTimerRef.current !== null) {
        window.clearTimeout(refreshTimerRef.current);
        refreshTimerRef.current = null;
      }
    };
  }, [scheduleAutoRefresh]);

  // Initial load.
  useEffect(() => {
    void loadDashboard();
  }, [loadDashboard]);

  // When user returns from settings (e.g. pricing settings), auto-refresh dashboard with updated costs
  const settingsPanel = useAppUiStore((state) => state.settingsPanel);
  const prevSettingsPanelRef = useRef(settingsPanel);
  useEffect(() => {
    if (prevSettingsPanelRef.current && !settingsPanel) {
      void loadDashboard(true);
    }
    prevSettingsPanelRef.current = settingsPanel;
  }, [settingsPanel, loadDashboard]);

  // 跟随 ConversationSyncProvider 的会话同步状态：完成时刷新，失败时提示。
  useEffect(() => {
    if (!syncTask) return;
    if (
      handledSyncTaskIdRef.current &&
      handledSyncTaskIdRef.current !== syncTask.id
    ) {
      handledSyncTaskIdRef.current = null;
    }
    if (handledSyncTaskIdRef.current === syncTask.id) return;

    if (
      syncTask.status === "completed" ||
      syncTask.status === "partial_success"
    ) {
      handledSyncTaskIdRef.current = syncTask.id;
      scheduleAutoRefresh();
    } else if (syncTask.status === "failed") {
      handledSyncTaskIdRef.current = syncTask.id;
      setError(syncTask.error?.message ?? "对话同步失败");
    }
  }, [syncTask, scheduleAutoRefresh]);

  const isSyncRunning =
    startingSync ||
    syncTask?.status === "running" ||
    syncTask?.status === "cancelling";

  const handleSyncConversations = async () => {
    if (isSyncRunning) return;
    setStartingSync(true);
    setError(null);
    handledSyncTaskIdRef.current = null;
    const mode: ConversationSyncMode =
      dashboard && dashboard.hero.totalTokens === 0 ? "full" : "incremental";
    const params = {
      dry_run: false,
      record_kind: "session" as const,
      mode,
    };
    try {
      if (conversationSync) {
        const snapshot = await conversationSync.startSync(params);
        if (
          snapshot.status === "completed" ||
          snapshot.status === "partial_success"
        ) {
          handledSyncTaskIdRef.current = snapshot.id;
          await loadDashboard(true);
        } else if (snapshot.status === "failed") {
          handledSyncTaskIdRef.current = snapshot.id;
          setError(snapshot.error?.message ?? "对话同步失败");
        }
      } else {
        const snapshot = await syncConversations(params);
        if (
          !snapshot?.status ||
          snapshot.status === "completed" ||
          snapshot.status === "partial_success"
        ) {
          await loadDashboard(true);
        } else if (snapshot.status === "failed") {
          setError(snapshot.error?.message ?? "对话同步失败");
        }
      }
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setStartingSync(false);
    }
  };

  return (
    <div className="flex flex-1 flex-col gap-[var(--app-section-gap)] px-[var(--app-page-x)] py-[var(--app-page-y)] pb-12 w-full">
      {/* Header with Title and Back button */}
      <UsageHeader />

      {/* Error notification banner */}
      {error && (
        <div className="flex items-center gap-2 rounded-xl border border-destructive/30 bg-destructive/10 p-4 text-body-sm text-destructive">
          <AlertCircle className="h-4 w-4 shrink-0" />
          <span>{error}</span>
        </div>
      )}

      {/* Toolbar: 时间 / 实例 / 项目筛选 + 刷新/同步入口 + 数据口径元信息 */}
      <UsageToolbar
        timeRange={timeRange}
        onTimeRangeChange={(r) => setTimeRange(r)}
        startDate={startDate}
        endDate={endDate}
        onDateRangeChange={(start, end) => {
          setStartDate(start);
          setEndDate(end);
        }}
        selectedInstance={selectedInstance}
        onInstanceChange={(inst) => setSelectedInstance(inst)}
        selectedProject={selectedProject}
        onProjectChange={(proj) => setSelectedProject(proj)}
        projects={dashboard?.projects || []}
        sources={dashboard?.sources || []}
        onRefresh={() => void loadDashboard(true)}
        refreshing={loading || refreshing}
        onSync={() => void handleSyncConversations()}
        syncing={isSyncRunning}
        totalRequests={dashboard?.hero.requestsCount ?? 0}
        modelCount={dashboard?.models.length ?? 0}
        lastRefreshedAt={lastRefreshedAt}
      />

      {loading && !dashboard ? (
        <div className="py-12">
          <AppSkeleton layout="cards" label="正在统计用量数据..." />
        </div>
      ) : dashboard ? (
        <>
          {/* Summary Hero Cards: Left Big Card + Right 3 Sub-Cards */}
          <UsageHeroCard hero={dashboard.hero} />

          {/* Daily Trend Spline Area Chart with peak badges */}
          <UsageTrendChart data={dashboard.dailyTrend} />

          {/* Side-by-side Tables (By Model & By Instance) + Projects Table + Full-width By Date Table */}
          <UsageBreakdownTables
            models={dashboard.models}
            sources={dashboard.sources}
            projects={dashboard.projects}
            dates={dashboard.dates}
            selectedProject={selectedProject}
            onSelectProject={(proj) => setSelectedProject(proj)}
            appShortcuts={appShortcuts}
          />
        </>
      ) : null}
    </div>
  );
};

export default UsageDashboardPage;
