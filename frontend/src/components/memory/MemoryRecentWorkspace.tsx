import {
  AlertCircle,
  Clock3,
  Filter,
  FolderOpen,
  GitBranch,
  Layers,
  RefreshCw,
  RotateCcw,
  Sparkles,
  X,
} from "lucide-react";
import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type UIEvent,
} from "react";
import { useQueries, useQuery, useQueryClient } from "@tanstack/react-query";
import { useMemoryTasks } from "../../app/backgroundTasks/MemoryTaskProvider";
import {
  memoryKeys,
  memoryProjectStateQueryOptions,
  memoryRecentSnapshotQueryOptions,
} from "../../app/query/memoryQueries";
import { useQueryScope } from "../../app/query/QueryScopeProvider";
import type { QueryScope } from "../../app/query/catalogQueries";
import { useRafScrollReporter } from "../../hooks/useRafScrollReporter";
import type { Translator } from "../../i18n/I18nProvider";
import {
  emptyMemoryScope,
  rebuildMemoryScope,
  refreshMemoryRecentState,
  subscribeMemoryTasks,
  updateMemoryNodeStatus,
} from "../../services/memory";
import { useMemoryUiStore } from "../../store/ui/memoryUiStore";
import type { AppShortcut } from "../../types";
import type {
  MemoryNavigationTarget,
  MemoryNodeStatus,
  MemoryProjectStateView,
  RecentMemoryEvent,
  RecentTreeNodeView,
} from "../../types/memory";
import {
  DataToolbar,
  DebouncedToolbarSearch,
  ToolbarActionButton,
  ToolbarCluster,
  ToolbarSingleSelectDropdown,
} from "../common/DataToolbar";
import { PillTabs, type PillTabItem } from "../common/PillTabs";
import { Badge } from "../foundation/Badge";
import { EmptyState } from "../foundation/EmptyState";
import { Panel } from "../foundation/Panel";
import { AppSkeleton } from "../foundation/skeleton";
import { TruncatedText } from "../foundation/TruncatedText";
import { ResizableColumns } from "../layout/ResizableColumns";
import { Button } from "../ui/button";
import { RecentTopicTree, parseNodeAnchor } from "./RecentTopicTree";
import { MemoryDateRailView } from "./recent/MemoryDateRailView";
import { MemoryLastSyncBar } from "./recent/MemoryLastSyncBar";
import { MemoryRecentSidebar } from "./recent/MemoryRecentSidebar";
import { MemoryTimeRangeBar } from "./recent/MemoryTimeRangeBar";
import {
  buildLastSyncNodeMap,
  buildNodeLookupMap,
  buildRecentQueryParams,
  computeRecentMetrics,
  filterRecentProjects,
  groupProjectsByDateRail,
  projectStateToRecentProjectView,
  type RecentMetricsSummary,
  type RecentStatusFilter,
  type RecentViewMode,
} from "./recent/recentModel";

export { parseNodeAnchor };

/** 服务端静态渲染没有 layout effect；浏览器内仍用 layout effect 避免恢复滚动时闪一帧。 */
const useIsomorphicLayoutEffect =
  typeof window === "undefined" ? useEffect : useLayoutEffect;

const FALLBACK_SCOPE: QueryScope = { tenantId: "default", epoch: 1 };

export interface MemoryRecentWorkspaceProps {
  appShortcuts?: AppShortcut[];
  onEventOpen?: (event: RecentMemoryEvent) => void;
  onMetricsChange?: (metrics: RecentMetricsSummary) => void;
  onNavigateSession?: (target: MemoryNavigationTarget) => void;
  onStatusFilterChange?: (status: RecentStatusFilter) => void;
  statusFilter?: RecentStatusFilter;
  t: Translator;
}

interface DismissedUndoRecord {
  nodeId: string;
  previousStatus: MemoryNodeStatus;
  projectKey: string;
  summary: string;
}

export function MemoryRecentWorkspace({
  appShortcuts = [],
  onEventOpen: _legacyOnEventOpen,
  onMetricsChange,
  onNavigateSession,
  onStatusFilterChange,
  statusFilter: controlledStatusFilter,
  t,
}: MemoryRecentWorkspaceProps) {
  const queryClient = useQueryClient();
  const queryScope = useQueryScope();
  const activeScope = queryScope ?? FALLBACK_SCOPE;

  const view = useMemoryUiStore((state) => state.view);
  const setView = useMemoryUiStore((state) => state.setView);
  const storedStatusFilter = useMemoryUiStore((state) => state.statusFilter);
  const setStoredStatusFilter = useMemoryUiStore(
    (state) => state.setStatusFilter,
  );
  const selectedProjectKey = useMemoryUiStore(
    (state) => state.selectedProjectKey,
  );
  const setSelectedProjectKey = useMemoryUiStore(
    (state) => state.setSelectedProjectKey,
  );
  const selectedTopicKey = useMemoryUiStore((state) => state.selectedTopicKey);
  const setSelectedTopicKey = useMemoryUiStore(
    (state) => state.setSelectedTopicKey,
  );
  const selectedDateKey = useMemoryUiStore((state) => state.selectedDateKey);
  const setSelectedDateKey = useMemoryUiStore(
    (state) => state.setSelectedDateKey,
  );
  const searchQuery = useMemoryUiStore((state) => state.searchQuery);
  const setSearchQuery = useMemoryUiStore((state) => state.setSearchQuery);
  const timeRange = useMemoryUiStore((state) => state.timeRange);
  const setTimeRange = useMemoryUiStore((state) => state.setTimeRange);
  const onlyLastSync = useMemoryUiStore((state) => state.onlyLastSync);
  const setOnlyLastSync = useMemoryUiStore((state) => state.setOnlyLastSync);
  const expandedHistorySlugList = useMemoryUiStore(
    (state) => state.expandedHistorySlugs,
  );
  const toggleExpandedHistory = useMemoryUiStore(
    (state) => state.toggleExpandedHistory,
  );
  const setRecentScrollTop = useMemoryUiStore(
    (state) => state.setRecentScrollTop,
  );

  const statusFilter = controlledStatusFilter ?? storedStatusFilter;
  const setStatusFilter = useCallback(
    (next: RecentStatusFilter) => {
      if (controlledStatusFilter === undefined) {
        setStoredStatusFilter(next);
      }
      onStatusFilterChange?.(next);
    },
    [controlledStatusFilter, onStatusFilterChange, setStoredStatusFilter],
  );

  const [actionError, setActionError] = useState<string | null>(null);
  const [reslicing, setReslicing] = useState(false);
  const [generating, setGenerating] = useState(false);
  const [updatingNodeId, setUpdatingNodeId] = useState<string | null>(null);
  const [dismissedUndo, setDismissedUndo] =
    useState<DismissedUndoRecord | null>(null);

  const { task } = useMemoryTasks();
  const isMemoryTaskRunning =
    generating || task?.status === "pending" || task?.status === "running";

  const queryParams = useMemo(
    () => buildRecentQueryParams(timeRange),
    [timeRange],
  );

  const recentQuery = useQuery(
    memoryRecentSnapshotQueryOptions(activeScope, queryParams),
  );
  const stateView = recentQuery.data ?? null;
  const loading = recentQuery.isLoading;
  const loadError = recentQuery.error
    ? errorMessageOf(recentQuery.error)
    : null;

  useEffect(() => {
    if (!stateView) return;
    onMetricsChange?.(computeRecentMetrics(stateView));
  }, [onMetricsChange, stateView]);

  useEffect(() => {
    let active = true;
    let cleanup: (() => void) | undefined;

    Promise.resolve(
      subscribeMemoryTasks?.(() => {
        if (!active) return;
        // 静默刷新缓存：有观察者时后台重取，不会退回骨架屏。
        void queryClient.invalidateQueries({
          queryKey: memoryKeys.recentPrefix(activeScope),
        });
        void queryClient.invalidateQueries({
          queryKey: memoryKeys.projectStatePrefix(activeScope),
        });
      }),
    )
      .then((unlisten) => {
        if (active && typeof unlisten === "function") {
          cleanup = unlisten;
        } else if (typeof unlisten === "function") {
          unlisten();
        }
      })
      .catch(() => {
        // Ignore task subscription setup errors in non-Tauri previews.
      });

    return () => {
      active = false;
      cleanup?.();
    };
  }, [activeScope, queryClient]);

  const refreshRecentSnapshot = useCallback(
    async () =>
      await queryClient.fetchQuery({
        ...memoryRecentSnapshotQueryOptions(activeScope, queryParams),
        // 写操作后必须拿后端最新结果，绕过本地新鲜度窗口。
        staleTime: 0,
      }),
    [activeScope, queryClient, queryParams],
  );

  const handleReslice = useCallback(async () => {
    setReslicing(true);
    setActionError(null);
    try {
      const nextSnapshot = await refreshMemoryRecentState(queryParams);
      queryClient.setQueryData(
        memoryKeys.recent(activeScope, queryParams),
        nextSnapshot,
      );
    } catch (error) {
      setActionError(
        t("memory.recent.actionError", {
          message: errorMessageOf(error),
        }),
      );
    } finally {
      setReslicing(false);
    }
  }, [activeScope, queryClient, queryParams, t]);

  const handleGenerateNow = useCallback(async () => {
    setGenerating(true);
    setActionError(null);
    try {
      await rebuildMemoryScope(emptyMemoryScope(), {
        target: "recent",
        reason: "manual",
      });
      await refreshRecentSnapshot();
    } catch (error) {
      setActionError(
        t("memory.recent.actionError", {
          message: errorMessageOf(error),
        }),
      );
    } finally {
      setGenerating(false);
    }
  }, [refreshRecentSnapshot, t]);

  const handleToggleProjectHistory = useCallback(
    (projectKey: string) => {
      // 展开态持久化到 store，全量历史由 useQueries 绑定缓存自动取用。
      toggleExpandedHistory(projectKey);
    },
    [toggleExpandedHistory],
  );

  const expandedHistorySlugs = useMemo(
    () => new Set(expandedHistorySlugList),
    [expandedHistorySlugList],
  );

  const projectStateQueries = useQueries({
    queries: expandedHistorySlugList.map((slug) =>
      memoryProjectStateQueryOptions(activeScope, slug),
    ),
  });

  const fullProjectStates = useMemo(() => {
    const states: Record<string, MemoryProjectStateView | null> = {};
    expandedHistorySlugList.forEach((slug, index) => {
      const result = projectStateQueries[index];
      if (!result || result.data === undefined) return;
      states[slug] = result.data ?? null;
    });
    return states;
  }, [expandedHistorySlugList, projectStateQueries]);

  const loadingProjectSlugs = useMemo(() => {
    const slugs = new Set<string>();
    expandedHistorySlugList.forEach((slug, index) => {
      if (projectStateQueries[index]?.isPending) {
        slugs.add(slug);
      }
    });
    return slugs;
  }, [expandedHistorySlugList, projectStateQueries]);

  const invalidateProjectState = useCallback(
    (projectKey: string) => {
      void queryClient.invalidateQueries({
        queryKey: memoryKeys.projectState(activeScope, projectKey),
      });
    },
    [activeScope, queryClient],
  );

  const handleStatusChange = useCallback(
    async (
      node: RecentTreeNodeView,
      nextStatus: MemoryNodeStatus,
      projectKey: string,
    ) => {
      setUpdatingNodeId(node.id);
      setActionError(null);
      try {
        await updateMemoryNodeStatus({
          nodeId: node.id,
          status: nextStatus,
          projectSlug: projectKey,
        });

        if (nextStatus === "dismissed") {
          setDismissedUndo({
            nodeId: node.id,
            previousStatus: node.status,
            projectKey,
            summary: node.summary,
          });
        } else if (dismissedUndo?.nodeId === node.id) {
          setDismissedUndo(null);
        }

        await refreshRecentSnapshot();
        if (expandedHistorySlugs.has(projectKey)) {
          invalidateProjectState(projectKey);
        }
      } catch (error) {
        setActionError(
          t("memory.recent.actionError", {
            message: errorMessageOf(error),
          }),
        );
      } finally {
        setUpdatingNodeId(null);
      }
    },
    [
      dismissedUndo?.nodeId,
      expandedHistorySlugs,
      invalidateProjectState,
      refreshRecentSnapshot,
      t,
    ],
  );

  const handleUndoDismiss = useCallback(async () => {
    if (!dismissedUndo) return;
    const target = dismissedUndo;
    setDismissedUndo(null);
    setUpdatingNodeId(target.nodeId);
    setActionError(null);
    try {
      await updateMemoryNodeStatus({
        nodeId: target.nodeId,
        status: target.previousStatus,
        projectSlug: target.projectKey,
      });
      await refreshRecentSnapshot();
      if (expandedHistorySlugs.has(target.projectKey)) {
        invalidateProjectState(target.projectKey);
      }
    } catch (error) {
      setActionError(
        t("memory.recent.actionError", {
          message: errorMessageOf(error),
        }),
      );
    } finally {
      setUpdatingNodeId(null);
    }
  }, [
    dismissedUndo,
    expandedHistorySlugs,
    invalidateProjectState,
    refreshRecentSnapshot,
    t,
  ]);

  const rawProjects = useMemo(
    () => stateView?.snapshot?.projects ?? [],
    [stateView],
  );

  const scrollContainerRef = useRef<HTMLDivElement | null>(null);
  const restoredScrollRef = useRef(false);

  // 切换租户/作用域后允许对新数据重新恢复一次滚动位置。
  useEffect(() => {
    restoredScrollRef.current = false;
  }, [activeScope]);

  useIsomorphicLayoutEffect(() => {
    if (restoredScrollRef.current) return;
    const element = scrollContainerRef.current;
    if (!element || !stateView) return;
    const target = useMemoryUiStore.getState().recentScrollTop;
    if (target > 0 && element.scrollTop !== target) {
      element.scrollTop = target;
    }
    restoredScrollRef.current = true;
  }, [stateView]);

  const reportPrimaryScrollTop = useRafScrollReporter(setRecentScrollTop);

  const handlePrimaryScroll = useCallback(
    (event: UIEvent<HTMLDivElement>) => {
      reportPrimaryScrollTop(event.currentTarget.scrollTop);
    },
    [reportPrimaryScrollTop],
  );

  const viewTabs: PillTabItem<RecentViewMode>[] = useMemo(
    () => [
      {
        id: "project",
        label: t("memory.recent.projectView"),
        icon: <Layers size={14} />,
      },
      {
        id: "time",
        label: t("memory.recent.timeView"),
        icon: <Clock3 size={14} />,
      },
    ],
    [t],
  );

  const statusOptions = useMemo(
    () => [
      { value: "all" as const, label: t("memory.recent.filterStatusAll") },
      {
        value: "unexplored" as const,
        label: t("memory.recent.filterStatusUnexplored"),
      },
      {
        value: "completed" as const,
        label: t("memory.recent.filterStatusCompleted"),
      },
    ],
    [t],
  );

  const projectOptions = useMemo(
    () => [
      { value: "all", label: t("memory.recent.filterProjectAll") },
      ...rawProjects.map((project) => ({
        value: project.projectKey,
        label: project.projectTitle,
      })),
    ],
    [rawProjects, t],
  );

  const lastSyncMap = useMemo(
    () => buildLastSyncNodeMap(stateView?.lastSync),
    [stateView?.lastSync],
  );
  const lastSyncNodeIds = useMemo(
    () => new Set(lastSyncMap.keys()),
    [lastSyncMap],
  );
  const effectiveOnlyLastSync = onlyLastSync && lastSyncNodeIds.size > 0;

  const filteredProjects = useMemo(
    () =>
      filterRecentProjects(rawProjects, {
        lastSyncNodeIds,
        onlyLastSync: effectiveOnlyLastSync,
        projectKey: selectedProjectKey,
        query: searchQuery,
        statusFilter,
      }),
    [
      effectiveOnlyLastSync,
      lastSyncNodeIds,
      rawProjects,
      searchQuery,
      selectedProjectKey,
      statusFilter,
    ],
  );

  const sidebarProjects = useMemo(() => {
    return filteredProjects.map((project) => {
      const fullState = fullProjectStates[project.projectKey];
      if (!expandedHistorySlugs.has(project.projectKey) || !fullState) {
        return project;
      }
      const converted = projectStateToRecentProjectView(fullState, project);
      const trimmed = searchQuery.trim();
      if (!trimmed && statusFilter === "all" && !effectiveOnlyLastSync) {
        return converted;
      }
      const refiltered = filterRecentProjects([converted], {
        lastSyncNodeIds,
        onlyLastSync: effectiveOnlyLastSync,
        projectKey: "all",
        query: trimmed,
        statusFilter,
      });
      return refiltered[0] ?? { ...converted, topics: [] };
    });
  }, [
    effectiveOnlyLastSync,
    expandedHistorySlugs,
    filteredProjects,
    fullProjectStates,
    lastSyncNodeIds,
    searchQuery,
    statusFilter,
  ]);

  const globalNodeLookup = useMemo(() => {
    const map = buildNodeLookupMap(rawProjects);
    for (const fullState of Object.values(fullProjectStates)) {
      if (!fullState) continue;
      for (const topic of fullState.topics) {
        for (const node of topic.nodes) {
          if (!map.has(node.id)) {
            map.set(node.id, node);
          }
        }
      }
    }
    return map;
  }, [fullProjectStates, rawProjects]);

  const dateGroups = useMemo(
    () => groupProjectsByDateRail(filteredProjects, t),
    [filteredProjects, t],
  );

  const totalVisibleNodes = useMemo(() => {
    if (view === "time") {
      return dateGroups.reduce((sum, day) => sum + day.totalNodes, 0);
    }
    return sidebarProjects.reduce(
      (sum, project) =>
        sum +
        (project.topics ?? []).reduce(
          (topicSum, topic) => topicSum + topic.nodes.length,
          0,
        ),
      0,
    );
  }, [dateGroups, sidebarProjects, view]);

  const rightHeaderMeta = useMemo(() => {
    if (view === "time") {
      if (selectedDateKey === "all") {
        return {
          title: t("memory.recent.nodeStreamTitle"),
          count: totalVisibleNodes,
          hasSelection: false,
        };
      }
      const matchedDay = dateGroups.find((d) => d.dateKey === selectedDateKey);
      return {
        title: matchedDay
          ? matchedDay.relativeLabel
            ? `${matchedDay.relativeLabel} · ${matchedDay.dateTitle}`
            : matchedDay.dateTitle
          : selectedDateKey,
        count: matchedDay?.totalNodes ?? 0,
        hasSelection: true,
      };
    }

    if (selectedTopicKey === "all") {
      return {
        title: t("memory.recent.nodeStreamTitle"),
        count: totalVisibleNodes,
        hasSelection: false,
      };
    }

    if (selectedTopicKey.startsWith("project:")) {
      const targetProjKey = selectedTopicKey.slice("project:".length);
      const matchedProj = sidebarProjects.find(
        (p) => p.projectKey === targetProjKey,
      );
      const count = (matchedProj?.topics ?? []).reduce(
        (s, tp) => s + tp.nodes.length,
        0,
      );
      return {
        title: matchedProj?.projectTitle ?? targetProjKey,
        count,
        hasSelection: true,
      };
    }

    for (const project of sidebarProjects) {
      for (const topic of project.topics ?? []) {
        if (`${project.projectKey}::${topic.topicId}` === selectedTopicKey) {
          return {
            title: `${project.projectTitle} · ${topic.topic}`,
            count: topic.nodes.length,
            hasSelection: true,
          };
        }
      }
    }

    return {
      title: t("memory.recent.nodeStreamTitle"),
      count: totalVisibleNodes,
      hasSelection: false,
    };
  }, [
    dateGroups,
    selectedDateKey,
    selectedTopicKey,
    sidebarProjects,
    t,
    totalVisibleNodes,
    view,
  ]);

  const hasActiveFilters =
    statusFilter !== "all" ||
    selectedProjectKey !== "all" ||
    searchQuery.trim().length > 0 ||
    effectiveOnlyLastSync;

  function clearFilters() {
    setStatusFilter("all");
    setSelectedProjectKey("all");
    setSelectedTopicKey("all");
    setSelectedDateKey("all");
    setSearchQuery("");
    setOnlyLastSync(false);
  }

  return (
    <div
      className="flex min-h-0 flex-1 flex-col gap-3"
      data-testid="memory-recent-workspace"
    >
      <DataToolbar
        actions={
          <ToolbarCluster
            ariaLabel={t("memory.recent.toolbarLabel")}
            className="flex-wrap justify-end"
          >
            <DebouncedToolbarSearch
              className="w-52 min-w-0 sm:w-56"
              commitDelayMs={150}
              commitImmediatelyWhen={(next) => next.trim().length === 0}
              onChange={setSearchQuery}
              placeholder={t("memory.recent.searchPlaceholder")}
              value={searchQuery}
            />
            <ToolbarActionButton
              disabled={reslicing || loading}
              icon={
                <RefreshCw
                  className={reslicing ? "animate-spin" : undefined}
                  size={15}
                />
              }
              label={t("memory.recent.resliceTitle")}
              onClick={() => void handleReslice()}
              text={t("memory.recent.reslice")}
            />
            <ToolbarActionButton
              disabled={isMemoryTaskRunning}
              icon={
                <Sparkles
                  className={isMemoryTaskRunning ? "animate-pulse" : undefined}
                  size={15}
                />
              }
              label={
                isMemoryTaskRunning
                  ? t("memory.recent.generating")
                  : t("memory.recent.triggerGenerate")
              }
              onClick={() => void handleGenerateNow()}
              primary
              text={
                isMemoryTaskRunning
                  ? t("memory.recent.generating")
                  : t("memory.recent.triggerGenerate")
              }
            />
          </ToolbarCluster>
        }
        ariaLabel={t("memory.recent.toolbarLabel")}
        className="relative z-30"
        leading={
          <ToolbarCluster
            ariaLabel={t("memory.recent.viewToggleLabel")}
            className="flex-wrap"
          >
            <PillTabs
              activeId={view}
              ariaLabel={t("memory.recent.viewToggleLabel")}
              items={viewTabs}
              onSelect={(id) => {
                setView(id);
                setSelectedTopicKey("all");
                setSelectedDateKey("all");
              }}
              size="sm"
            />
            <ToolbarSingleSelectDropdown
              ariaLabel={t("memory.recent.filterStatusAll")}
              icon={<Filter size={14} />}
              onChange={setStatusFilter}
              options={statusOptions}
              value={statusFilter}
            />
            <ToolbarSingleSelectDropdown
              ariaLabel={t("memory.recent.filterProjectAria")}
              icon={<FolderOpen size={14} />}
              onChange={(nextProj) => {
                setSelectedProjectKey(nextProj);
                setSelectedTopicKey("all");
              }}
              options={projectOptions}
              value={selectedProjectKey}
            />
          </ToolbarCluster>
        }
      />

      <div className="flex flex-wrap items-center justify-between gap-2">
        <MemoryTimeRangeBar onChange={setTimeRange} t={t} value={timeRange} />
      </div>

      {stateView?.lastSync && stateView.lastSync.nodes.length > 0 && (
        <MemoryLastSyncBar
          lastSync={stateView.lastSync}
          onToggleOnlyLastSync={() => setOnlyLastSync(!onlyLastSync)}
          onlyLastSync={effectiveOnlyLastSync}
          t={t}
        />
      )}

      {actionError && (
        <Panel
          className="flex items-center justify-between gap-3 border-status-remove/40"
          padding="sm"
          variant="inset"
        >
          <div className="flex items-center gap-2 text-body-sm text-status-remove">
            <AlertCircle className="shrink-0" size={16} />
            <span>{actionError}</span>
          </div>
          <Button
            aria-label={t("memory.recent.searchClear")}
            onClick={() => setActionError(null)}
            size="icon-sm"
            type="button"
            variant="ghost"
          >
            <X size={14} />
          </Button>
        </Panel>
      )}

      {dismissedUndo && (
        <Panel
          className="flex flex-wrap items-center justify-between gap-3"
          padding="sm"
          variant="inset"
        >
          <TruncatedText className="min-w-0 flex-1 text-body-sm text-on-surface-variant">
            {t("memory.recent.dismissedNotice", {
              summary: dismissedUndo.summary,
            })}
          </TruncatedText>
          <div className="flex items-center gap-2">
            <Button
              onClick={() => void handleUndoDismiss()}
              size="sm"
              type="button"
              variant="secondary"
            >
              <RotateCcw size={13} />
              <span>{t("memory.recent.action.restore")}</span>
            </Button>
            <Button
              onClick={() => setDismissedUndo(null)}
              size="icon-sm"
              type="button"
              variant="ghost"
            >
              <X size={14} />
            </Button>
          </div>
        </Panel>
      )}

      <div className="min-h-0 flex-1 overflow-hidden">
        {loading ? (
          <AppSkeleton label={t("memory.recent.generating")} layout="list" />
        ) : loadError ? (
          <EmptyState
            actions={
              <Button
                onClick={() => void recentQuery.refetch()}
                size="sm"
                type="button"
                variant="outline"
              >
                <RefreshCw size={14} />
                <span>{t("memory.recent.refresh")}</span>
              </Button>
            }
            description={loadError}
            icon={<AlertCircle size={20} />}
            title={t("memory.recent.errorTitle")}
          />
        ) : rawProjects.length === 0 ? (
          <EmptyState
            actions={
              <div className="flex flex-wrap items-center justify-center gap-2.5">
                <Button
                  disabled={isMemoryTaskRunning}
                  onClick={() => void handleGenerateNow()}
                  size="default"
                  type="button"
                  variant="default"
                >
                  <Sparkles size={15} />
                  <span>
                    {isMemoryTaskRunning
                      ? t("memory.recent.generating")
                      : t("memory.recent.generateNow")}
                  </span>
                </Button>
                <Button
                  disabled={reslicing}
                  onClick={() => void handleReslice()}
                  size="default"
                  type="button"
                  variant="outline"
                >
                  <RefreshCw size={15} />
                  <span>{t("memory.recent.reslice")}</span>
                </Button>
              </div>
            }
            description={t("memory.recent.emptyDescription")}
            icon={<GitBranch size={20} />}
            title={t("memory.recent.emptyTitle")}
          />
        ) : filteredProjects.length === 0 ? (
          <EmptyState
            actions={
              hasActiveFilters ? (
                <Button
                  onClick={clearFilters}
                  size="sm"
                  type="button"
                  variant="outline"
                >
                  <span>{t("memory.recent.searchClear")}</span>
                </Button>
              ) : undefined
            }
            description={t("memory.recent.filteredEmptyDescription")}
            icon={<Filter size={20} />}
            title={t("memory.recent.filteredEmptyTitle")}
          />
        ) : (
          <ResizableColumns
            className="h-full min-h-0 flex-1"
            columns={[
              { defaultWeight: 0.24, maxSize: 440, minSize: 200 },
              { defaultWeight: 0.76, minSize: 360 },
            ]}
            handleClassName="max-lg:hidden"
            responsiveClassName="max-lg:!grid max-lg:!w-full max-lg:grid-cols-1 max-lg:gap-3.5"
            scrollBarMode="auto"
            separatorVariant="gap"
            storageKey="assetiweave.memoryRecentColumns.v1"
          >
            {/* Left Navigation Pane */}
            <MemoryRecentSidebar
              dateGroups={dateGroups}
              expandedHistorySlugs={expandedHistorySlugs}
              loadingProjectSlugs={loadingProjectSlugs}
              onSelectDateKey={setSelectedDateKey}
              onSelectTopicKey={setSelectedTopicKey}
              onToggleProjectHistory={handleToggleProjectHistory}
              selectedDateKey={selectedDateKey}
              selectedTopicKey={selectedTopicKey}
              sidebarProjects={sidebarProjects}
              t={t}
              totalVisibleNodes={totalVisibleNodes}
              view={view}
            />

            {/* Right Main List Stage */}
            <Panel
              className="flex h-full min-h-0 flex-col overflow-hidden"
              padding="none"
              variant="default"
            >
              <header className="flex flex-wrap items-center justify-between gap-2 border-b border-theme-card-border/70 bg-theme-card-header/45 px-5 py-3">
                <div className="flex min-w-0 items-center gap-2">
                  <TruncatedText
                    as="h2"
                    className="text-body-sm font-semibold text-on-surface"
                  >
                    {rightHeaderMeta.title}
                  </TruncatedText>
                  <Badge tone="neutral">
                    {t("memory.recent.nodeStreamCount", {
                      count: rightHeaderMeta.count,
                    })}
                  </Badge>
                </div>

                {rightHeaderMeta.hasSelection && (
                  <Button
                    className="h-7 rounded-full px-3 text-caption"
                    onClick={() => {
                      setSelectedTopicKey("all");
                      setSelectedDateKey("all");
                    }}
                    size="sm"
                    type="button"
                    variant="outline"
                  >
                    <span>{t("memory.recent.showAllSelection")}</span>
                  </Button>
                )}
              </header>

              <div
                className="min-h-0 flex-1 overflow-y-auto p-4 sm:p-5"
                data-collapsible-scroll="primary"
                onScroll={handlePrimaryScroll}
                ref={scrollContainerRef}
              >
                {view === "project" ? (
                  <RecentTopicTree
                    appShortcuts={appShortcuts}
                    expandedHistorySlugs={expandedHistorySlugs}
                    fullProjectStates={fullProjectStates}
                    lastSyncMap={lastSyncMap}
                    loadingProjectSlugs={loadingProjectSlugs}
                    nodeLookup={globalNodeLookup}
                    onNavigateSession={onNavigateSession}
                    onStatusChange={(targetNode, nextStatus, projectKey) =>
                      void handleStatusChange(
                        targetNode,
                        nextStatus,
                        projectKey,
                      )
                    }
                    onToggleProjectHistory={handleToggleProjectHistory}
                    projects={filteredProjects}
                    searchQuery={searchQuery}
                    selectedTopicKey={selectedTopicKey}
                    showProjectHistoryAction={false}
                    statusFilter={statusFilter}
                    t={t}
                    updatingNodeId={updatingNodeId}
                  />
                ) : (
                  <MemoryDateRailView
                    appShortcuts={appShortcuts}
                    lastSyncMap={lastSyncMap}
                    nodeLookup={globalNodeLookup}
                    onNavigateSession={onNavigateSession}
                    onStatusChange={(targetNode, nextStatus, projectKey) =>
                      void handleStatusChange(
                        targetNode,
                        nextStatus,
                        projectKey,
                      )
                    }
                    projects={filteredProjects}
                    selectedDateKey={selectedDateKey}
                    t={t}
                    updatingNodeId={updatingNodeId}
                  />
                )}
              </div>
            </Panel>
          </ResizableColumns>
        )}
      </div>
    </div>
  );
}

function errorMessageOf(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}
