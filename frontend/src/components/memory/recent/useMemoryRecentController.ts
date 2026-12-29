import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useQueries, useQuery, useQueryClient } from "@tanstack/react-query";
import { useMemoryTasks } from "../../../app/backgroundTasks/MemoryTaskProvider";
import {
  memoryBacklogQueryOptions,
  memoryKeys,
  memoryProjectStateQueryOptions,
  memoryRecentSnapshotQueryOptions,
} from "../../../app/query/memoryQueries";
import {
  orchestrationKeys,
  orchestrationRunsQueryOptions,
} from "../../../app/query/orchestrationQueries";
import type { Translator } from "../../../i18n/I18nProvider";
import {
  emptyMemoryScope,
  rebuildMemoryScope,
  refreshMemoryRecentState,
  subscribeMemoryTasks,
  updateMemoryNodeStatus,
} from "../../../services/memory";
import { notify } from "../../../store/notifications/notificationStore";
import { useMemoryUiStore } from "../../../store/ui/memoryUiStore";
import type {
  MemoryNodeStatus,
  MemoryProjectStateView,
  RecentTreeNodeView,
} from "../../../types/memory";
import { formatErrorMessage } from "../../../utils/error";
import {
  projectDateRailStreamRows,
  projectRecentTopicStreamRows,
  resolveExpandedRecentProject,
} from "./memoryStreamProjection";
import {
  buildLastSyncNodeMap,
  buildNodeLookupMap,
  buildRecentQueryParams,
  computeRecentMetrics,
  filterRecentProjects,
  groupProjectsByDateRail,
  type RecentMetricsSummary,
  type RecentStatusFilter,
} from "./recentModel";

export interface UseMemoryRecentControllerParams {
  controlledStatusFilter?: RecentStatusFilter;
  onMetricsChange?: (metrics: RecentMetricsSummary) => void;
  onStatusFilterChange?: (status: RecentStatusFilter) => void;
  t: Translator;
}

const notifiedPresyncRunIds = new Set<string>();

export function useMemoryRecentController({
  controlledStatusFilter,
  onMetricsChange,
  onStatusFilterChange,
  t,
}: UseMemoryRecentControllerParams) {
  const queryClient = useQueryClient();

  const view = useMemoryUiStore((state) => state.view);
  const setView = useMemoryUiStore((state) => state.setView);
  const storedStatusFilter = useMemoryUiStore((state) => state.statusFilter);
  const setStoredStatusFilter = useMemoryUiStore(
    (state) => state.setStatusFilter,
  );
  const kindFilter = useMemoryUiStore((state) => state.kindFilter);
  const setKindFilter = useMemoryUiStore((state) => state.setKindFilter);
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
  const collapsedTopicKeyList = useMemoryUiStore(
    (state) => state.collapsedTopicKeys,
  );
  const toggleCollapsedTopicKey = useMemoryUiStore(
    (state) => state.toggleCollapsedTopicKey,
  );
  const getRecentScrollTop = useCallback(
    () => useMemoryUiStore.getState().recentScrollTop,
    [],
  );
  const setRecentScrollTop = useCallback(
    (top: number) => useMemoryUiStore.getState().setRecentScrollTop(top),
    [],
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

  const [reslicing, setReslicing] = useState(false);
  const [generating, setGenerating] = useState(false);
  const [updatingNodeId, setUpdatingNodeId] = useState<string | null>(null);

  const { tasks, cancelTask, refresh: refreshMemoryTasks } = useMemoryTasks();
  const activeMemoryTask = useMemo(
    () =>
      tasks.find(
        (item) =>
          item.status === "pending" ||
          item.status === "running" ||
          item.status === "cancelling",
      ) ?? null,
    [tasks],
  );
  const isMemoryTaskRunning = generating || Boolean(activeMemoryTask);

  const backlogQuery = useQuery(memoryBacklogQueryOptions(null));
  const latestRunQuery = useQuery(
    orchestrationRunsQueryOptions({
      capabilityId: "memory.cognition",
      limit: 1,
    }),
  );
  const pendingSessionCount = backlogQuery.data?.totalPendingSessions ?? 0;
  const latestRun = latestRunQuery.data?.[0] ?? null;
  const hasRecentRunFailure = latestRun?.status === "failed";

  const lastActiveTaskRef = useRef<string | null>(null);
  const lastProgressCurrentRef = useRef<number | null>(null);
  const initializedPresyncBaselineRef = useRef(false);

  useEffect(() => {
    const activeId = activeMemoryTask?.id ?? null;
    const currentProgress = activeMemoryTask?.progress?.current ?? null;
    const finishedPrevious = lastActiveTaskRef.current !== null && activeId === null;
    const advancedProgress =
      activeId !== null &&
      currentProgress !== null &&
      currentProgress !== lastProgressCurrentRef.current;

    if (finishedPrevious || advancedProgress) {
      void queryClient.invalidateQueries({
        queryKey: memoryKeys.recentPrefix(),
      });
      void queryClient.invalidateQueries({
        queryKey: memoryKeys.projectStatePrefix(),
      });
      void queryClient.invalidateQueries({
        queryKey: memoryKeys.backlogPrefix(),
      });
      void queryClient.invalidateQueries({
        queryKey: orchestrationKeys.root(),
      });
    }

    lastActiveTaskRef.current = activeId;
    lastProgressCurrentRef.current = currentProgress;
  }, [activeMemoryTask, queryClient]);

  useEffect(() => {
    if (!latestRun) return;
    if (!initializedPresyncBaselineRef.current) {
      initializedPresyncBaselineRef.current = true;
      // Record historical run present on mount without emitting a repeat toast.
      notifiedPresyncRunIds.add(latestRun.id);
      return;
    }
    if (notifiedPresyncRunIds.has(latestRun.id)) return;
    const presync = latestRun.summaryJson?.presync as
      | Record<string, unknown>
      | undefined;
    const warning =
      typeof presync?.warning === "string" && presync.warning.trim()
        ? presync.warning.trim()
        : null;
    if (warning) {
      notifiedPresyncRunIds.add(latestRun.id);
      notify.info({
        messageKey: "memory.recent.presyncWarningNotice",
        messageParams: { message: warning },
        dedupeKey: `memory.presync-warning:${latestRun.id}`,
      });
    }
  }, [latestRun]);

  const queryParams = useMemo(
    () => buildRecentQueryParams(timeRange),
    [timeRange],
  );

  const recentQuery = useQuery(memoryRecentSnapshotQueryOptions(queryParams));
  const stateView = recentQuery.data ?? null;
  const loading = recentQuery.isLoading;
  const loadError = recentQuery.error
    ? formatErrorMessage(recentQuery.error)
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
        void queryClient.invalidateQueries({
          queryKey: memoryKeys.recentPrefix(),
        });
        void queryClient.invalidateQueries({
          queryKey: memoryKeys.projectStatePrefix(),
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
  }, [queryClient]);

  const refreshRecentSnapshot = useCallback(
    async () =>
      await queryClient.fetchQuery({
        ...memoryRecentSnapshotQueryOptions(queryParams),
        staleTime: 0,
      }),
    [queryClient, queryParams],
  );

  const handleReslice = useCallback(async () => {
    setReslicing(true);
    try {
      const nextSnapshot = await refreshMemoryRecentState(queryParams);
      queryClient.setQueryData(
        memoryKeys.recent(queryParams),
        nextSnapshot,
      );
    } catch (error) {
      notify.error({
        messageKey: "memory.recent.actionError",
        messageParams: { message: formatErrorMessage(error) },
        dedupeKey: "memory.recent.reslice-error",
      });
    } finally {
      setReslicing(false);
    }
  }, [queryClient, queryParams]);

  const handleGenerateNow = useCallback(
    async (options?: { projectSlug?: string | null; noSync?: boolean }) => {
      setGenerating(true);
      try {
        await rebuildMemoryScope(emptyMemoryScope(), {
          target: "recent",
          reason: "manual",
          projectSlug: options?.projectSlug ?? null,
          noSync: options?.noSync,
        });
        await Promise.all([
          queryClient.invalidateQueries({
            queryKey: memoryKeys.backlogPrefix(),
          }),
          queryClient.invalidateQueries({
            queryKey: orchestrationKeys.root(),
          }),
        ]);
        await refreshMemoryTasks();
        await refreshRecentSnapshot();
      } catch (error) {
        notify.error({
          messageKey: "memory.recent.actionError",
          messageParams: { message: formatErrorMessage(error) },
          dedupeKey: "memory.recent.generate-error",
        });
      } finally {
        setGenerating(false);
      }
    },
    [queryClient, refreshMemoryTasks, refreshRecentSnapshot],
  );

  const handleCancelMemoryTask = useCallback(async () => {
    if (!activeMemoryTask) return;
    try {
      await cancelTask(activeMemoryTask.id);
      notify.info({
        messageKey: "memory.recent.cancelledNotice",
        dedupeKey: "memory.recent.cancelled",
      });
    } catch (error) {
      notify.error({
        messageKey: "memory.recent.actionError",
        messageParams: { message: formatErrorMessage(error) },
        dedupeKey: "memory.recent.cancel-error",
      });
    }
  }, [activeMemoryTask, cancelTask]);

  const handleToggleProjectHistory = useCallback(
    (projectKey: string) => {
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
      memoryProjectStateQueryOptions(slug),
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
        queryKey: memoryKeys.projectState(projectKey),
      });
    },
    [queryClient],
  );

  const restoreDismissedNode = useCallback(
    async ({
      nodeId,
      previousStatus,
      projectKey,
    }: {
      nodeId: string;
      previousStatus: MemoryNodeStatus;
      projectKey: string;
    }) => {
      setUpdatingNodeId(nodeId);
      try {
        await updateMemoryNodeStatus({
          nodeId,
          status: previousStatus,
          projectSlug: projectKey,
        });
        await refreshRecentSnapshot();
        if (
          useMemoryUiStore.getState().expandedHistorySlugs.includes(projectKey)
        ) {
          invalidateProjectState(projectKey);
        }
      } catch (error) {
        notify.error({
          messageKey: "memory.recent.actionError",
          messageParams: { message: formatErrorMessage(error) },
          dedupeKey: "memory.recent.status-error",
        });
      } finally {
        setUpdatingNodeId(null);
      }
    },
    [invalidateProjectState, refreshRecentSnapshot],
  );

  const handleStatusChange = useCallback(
    async (
      node: RecentTreeNodeView,
      nextStatus: MemoryNodeStatus,
      projectKey: string,
    ) => {
      setUpdatingNodeId(node.id);
      try {
        await updateMemoryNodeStatus({
          nodeId: node.id,
          status: nextStatus,
          projectSlug: projectKey,
        });

        if (nextStatus === "dismissed") {
          notify.info({
            messageKey: "memory.recent.dismissedNotice",
            messageParams: { summary: node.summary },
            dedupeKey: `memory.recent.dismissed:${node.id}`,
            action: {
              labelKey: "memory.recent.action.restoreQuick",
              onClick: () =>
                void restoreDismissedNode({
                  nodeId: node.id,
                  previousStatus: node.status,
                  projectKey,
                }),
            },
          });
        } else {
          notify.dismissByDedupeKey(`memory.recent.dismissed:${node.id}`);
        }

        await refreshRecentSnapshot();
        if (expandedHistorySlugs.has(projectKey)) {
          invalidateProjectState(projectKey);
        }
      } catch (error) {
        notify.error({
          messageKey: "memory.recent.actionError",
          messageParams: { message: formatErrorMessage(error) },
          dedupeKey: "memory.recent.status-error",
        });
      } finally {
        setUpdatingNodeId(null);
      }
    },
    [
      expandedHistorySlugs,
      invalidateProjectState,
      refreshRecentSnapshot,
      restoreDismissedNode,
    ],
  );

  const rawProjects = useMemo(
    () => stateView?.snapshot?.projects ?? [],
    [stateView],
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
        kindFilter,
        lastSyncNodeIds,
        onlyLastSync: effectiveOnlyLastSync,
        projectKey: selectedProjectKey,
        query: searchQuery,
        statusFilter,
      }),
    [
      effectiveOnlyLastSync,
      kindFilter,
      lastSyncNodeIds,
      rawProjects,
      searchQuery,
      selectedProjectKey,
      statusFilter,
    ],
  );

  const sidebarProjects = useMemo(
    () =>
      filteredProjects.map((project) =>
        resolveExpandedRecentProject(project, {
          expandedHistory: expandedHistorySlugs.has(project.projectKey),
          fullState: fullProjectStates[project.projectKey],
          kindFilter,
          searchQuery,
          statusFilter,
          onlyLastSync: effectiveOnlyLastSync,
          lastSyncNodeIds,
        }),
      ),
    [
      effectiveOnlyLastSync,
      expandedHistorySlugs,
      filteredProjects,
      fullProjectStates,
      kindFilter,
      lastSyncNodeIds,
      searchQuery,
      statusFilter,
    ],
  );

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

  const collapsedTopicKeys = useMemo(
    () => new Set(collapsedTopicKeyList),
    [collapsedTopicKeyList],
  );

  const streamRows = useMemo(
    () =>
      view === "project"
        ? projectRecentTopicStreamRows({
            projects: filteredProjects,
            selectedTopicKey,
            expandedHistorySlugs,
            fullProjectStates,
            loadingProjectSlugs,
            collapsedTopicKeys,
            searchQuery,
            statusFilter,
            kindFilter,
            nodeLookup: globalNodeLookup,
            lastSyncMap,
            onlyLastSync: effectiveOnlyLastSync,
            lastSyncNodeIds,
          })
        : projectDateRailStreamRows({
            projects: filteredProjects,
            selectedDateKey,
            nodeLookup: globalNodeLookup,
            lastSyncMap,
            t,
          }),
    [
      collapsedTopicKeys,
      effectiveOnlyLastSync,
      expandedHistorySlugs,
      filteredProjects,
      fullProjectStates,
      globalNodeLookup,
      kindFilter,
      lastSyncMap,
      lastSyncNodeIds,
      loadingProjectSlugs,
      searchQuery,
      selectedDateKey,
      selectedTopicKey,
      statusFilter,
      t,
      view,
    ],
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
    kindFilter !== "all" ||
    selectedProjectKey !== "all" ||
    searchQuery.trim().length > 0 ||
    effectiveOnlyLastSync;

  return {
    activeMemoryTask,
    backlogQuery,
    dateGroups,
    effectiveOnlyLastSync,
    expandedHistorySlugs,
    filteredProjects,
    handleCancelMemoryTask,
    handleGenerateNow,
    handleReslice,
    handleStatusChange,
    handleToggleProjectHistory,
    hasActiveFilters,
    hasRecentRunFailure,
    isMemoryTaskRunning,
    kindFilter,
    loadError,
    loading,
    loadingProjectSlugs,
    onlyLastSync,
    pendingSessionCount,
    projectOptions,
    rawProjects,
    recentQuery,
    refreshMemoryTasks,
    getRecentScrollTop,
    reslicing,
    rightHeaderMeta,
    searchQuery,
    selectedDateKey,
    selectedProjectKey,
    selectedTopicKey,
    setKindFilter,
    setOnlyLastSync,
    setRecentScrollTop,
    setSearchQuery,
    setSelectedDateKey,
    setSelectedProjectKey,
    setSelectedTopicKey,
    setStatusFilter,
    setTimeRange,
    setView,
    sidebarProjects,
    stateView,
    statusFilter,
    streamRows,
    timeRange,
    toggleCollapsedTopicKey,
    totalVisibleNodes,
    updatingNodeId,
    view,
  };
}
