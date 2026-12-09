import { useCallback, useEffect, useMemo, useState } from "react";
import { useQueries, useQuery, useQueryClient } from "@tanstack/react-query";
import { useMemoryTasks } from "../../../app/backgroundTasks/MemoryTaskProvider";
import {
  memoryKeys,
  memoryProjectStateQueryOptions,
  memoryRecentSnapshotQueryOptions,
} from "../../../app/query/memoryQueries";
import { useQueryScope } from "../../../app/query/QueryScopeProvider";
import type { QueryScope } from "../../../app/query/catalogQueries";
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

const FALLBACK_SCOPE: QueryScope = { tenantId: "default", epoch: 1 };

export interface UseMemoryRecentControllerParams {
  controlledStatusFilter?: RecentStatusFilter;
  onMetricsChange?: (metrics: RecentMetricsSummary) => void;
  onStatusFilterChange?: (status: RecentStatusFilter) => void;
  t: Translator;
}

export function useMemoryRecentController({
  controlledStatusFilter,
  onMetricsChange,
  onStatusFilterChange,
  t,
}: UseMemoryRecentControllerParams) {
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
  const collapsedTopicKeyList = useMemoryUiStore(
    (state) => state.collapsedTopicKeys,
  );
  const toggleCollapsedTopicKey = useMemoryUiStore(
    (state) => state.toggleCollapsedTopicKey,
  );
  const recentScrollTop = useMemoryUiStore((state) => state.recentScrollTop);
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

  const [reslicing, setReslicing] = useState(false);
  const [generating, setGenerating] = useState(false);
  const [updatingNodeId, setUpdatingNodeId] = useState<string | null>(null);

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
        staleTime: 0,
      }),
    [activeScope, queryClient, queryParams],
  );

  const handleReslice = useCallback(async () => {
    setReslicing(true);
    try {
      const nextSnapshot = await refreshMemoryRecentState(queryParams);
      queryClient.setQueryData(
        memoryKeys.recent(activeScope, queryParams),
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
  }, [activeScope, queryClient, queryParams]);

  const handleGenerateNow = useCallback(async () => {
    setGenerating(true);
    try {
      await rebuildMemoryScope(emptyMemoryScope(), {
        target: "recent",
        reason: "manual",
      });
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
  }, [refreshRecentSnapshot]);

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

  const sidebarProjects = useMemo(
    () =>
      filteredProjects.map((project) =>
        resolveExpandedRecentProject(project, {
          expandedHistory: expandedHistorySlugs.has(project.projectKey),
          fullState: fullProjectStates[project.projectKey],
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
    selectedProjectKey !== "all" ||
    searchQuery.trim().length > 0 ||
    effectiveOnlyLastSync;

  return {
    activeScope,
    dateGroups,
    effectiveOnlyLastSync,
    expandedHistorySlugs,
    filteredProjects,
    handleGenerateNow,
    handleReslice,
    handleStatusChange,
    handleToggleProjectHistory,
    hasActiveFilters,
    isMemoryTaskRunning,
    loadError,
    loading,
    loadingProjectSlugs,
    onlyLastSync,
    projectOptions,
    rawProjects,
    recentQuery,
    recentScrollTop,
    reslicing,
    rightHeaderMeta,
    searchQuery,
    selectedDateKey,
    selectedProjectKey,
    selectedTopicKey,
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
