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
import { useCallback, useEffect, useMemo, useState } from "react";
import { useMemoryTasks } from "../../app/backgroundTasks/MemoryTaskProvider";
import type { Translator } from "../../i18n/I18nProvider";
import {
  emptyMemoryScope,
  getMemoryProjectState,
  getRecentMemorySnapshot,
  rebuildMemoryScope,
  refreshMemoryRecentState,
  subscribeMemoryTasks,
  updateMemoryNodeStatus,
} from "../../services/memory";
import type { AppShortcut } from "../../types";
import type {
  MemoryNavigationTarget,
  MemoryNodeStatus,
  MemoryProjectStateView,
  RecentMemoryEvent,
  RecentMemoryStateView,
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
  type MemoryTimeRangeSelection,
  type RecentMetricsSummary,
  type RecentStatusFilter,
  type RecentViewMode,
} from "./recent/recentModel";

export { parseNodeAnchor };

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
  const [view, setView] = useState<RecentViewMode>("project");
  const [stateView, setStateView] = useState<RecentMemoryStateView | null>(
    null,
  );
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [actionError, setActionError] = useState<string | null>(null);
  const [reslicing, setReslicing] = useState(false);
  const [generating, setGenerating] = useState(false);
  const [internalStatusFilter, setInternalStatusFilter] =
    useState<RecentStatusFilter>("all");
  const statusFilter = controlledStatusFilter ?? internalStatusFilter;
  const setStatusFilter = useCallback(
    (next: RecentStatusFilter) => {
      if (controlledStatusFilter === undefined) {
        setInternalStatusFilter(next);
      }
      onStatusFilterChange?.(next);
    },
    [controlledStatusFilter, onStatusFilterChange],
  );

  const [selectedProjectKey, setSelectedProjectKey] = useState<string>("all");
  const [selectedTopicKey, setSelectedTopicKey] = useState<string>("all");
  const [selectedDateKey, setSelectedDateKey] = useState<string>("all");
  const [searchQuery, setSearchQuery] = useState("");
  const [timeRange, setTimeRange] = useState<MemoryTimeRangeSelection>({
    preset: "48h",
    startDate: null,
    endDate: null,
  });
  const [onlyLastSync, setOnlyLastSync] = useState(false);
  const [updatingNodeId, setUpdatingNodeId] = useState<string | null>(null);
  const [dismissedUndo, setDismissedUndo] =
    useState<DismissedUndoRecord | null>(null);
  const [expandedHistorySlugs, setExpandedHistorySlugs] = useState<Set<string>>(
    () => new Set(),
  );
  const [fullProjectStates, setFullProjectStates] = useState<
    Record<string, MemoryProjectStateView | null>
  >({});
  const [loadingProjectSlugs, setLoadingProjectSlugs] = useState<Set<string>>(
    () => new Set(),
  );

  const { task } = useMemoryTasks();
  const isMemoryTaskRunning =
    generating || task?.status === "pending" || task?.status === "running";

  const queryParams = useMemo(
    () => buildRecentQueryParams(timeRange),
    [timeRange],
  );

  const applySnapshot = useCallback(
    (nextState: RecentMemoryStateView) => {
      setStateView(nextState);
      onMetricsChange?.(computeRecentMetrics(nextState));
    },
    [onMetricsChange],
  );

  const loadSnapshot = useCallback(
    async ({ silent = false }: { silent?: boolean } = {}) => {
      if (!silent) {
        setLoading(true);
      }
      setLoadError(null);
      try {
        const snapshot = await getRecentMemorySnapshot(queryParams);
        applySnapshot(snapshot);
      } catch (error) {
        setLoadError(error instanceof Error ? error.message : String(error));
      } finally {
        if (!silent) {
          setLoading(false);
        }
      }
    },
    [applySnapshot, queryParams],
  );

  useEffect(() => {
    void loadSnapshot();
  }, [loadSnapshot]);

  useEffect(() => {
    let active = true;
    let cleanup: (() => void) | undefined;

    Promise.resolve(
      subscribeMemoryTasks?.(() => {
        if (active) {
          void loadSnapshot({ silent: true });
        }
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
  }, [loadSnapshot]);

  const handleReslice = useCallback(async () => {
    setReslicing(true);
    setActionError(null);
    try {
      const nextSnapshot = await refreshMemoryRecentState(queryParams);
      applySnapshot(nextSnapshot);
    } catch (error) {
      setActionError(
        t("memory.recent.actionError", {
          message: error instanceof Error ? error.message : String(error),
        }),
      );
    } finally {
      setReslicing(false);
    }
  }, [applySnapshot, queryParams, t]);

  const handleGenerateNow = useCallback(async () => {
    setGenerating(true);
    setActionError(null);
    try {
      await rebuildMemoryScope(emptyMemoryScope(), {
        target: "recent",
        reason: "manual",
      });
      const snapshot = await getRecentMemorySnapshot(queryParams);
      applySnapshot(snapshot);
    } catch (error) {
      setActionError(
        t("memory.recent.actionError", {
          message: error instanceof Error ? error.message : String(error),
        }),
      );
    } finally {
      setGenerating(false);
    }
  }, [applySnapshot, queryParams, t]);

  const handleToggleProjectHistory = useCallback(
    async (projectKey: string) => {
      const isCurrentlyExpanded = expandedHistorySlugs.has(projectKey);
      setExpandedHistorySlugs((prev) => {
        const next = new Set(prev);
        if (isCurrentlyExpanded) {
          next.delete(projectKey);
        } else {
          next.add(projectKey);
        }
        return next;
      });

      if (!isCurrentlyExpanded && fullProjectStates[projectKey] === undefined) {
        setLoadingProjectSlugs((prev) => {
          const next = new Set(prev);
          next.add(projectKey);
          return next;
        });
        try {
          const projectState = await getMemoryProjectState(projectKey);
          setFullProjectStates((prev) => ({
            ...prev,
            [projectKey]: projectState,
          }));
        } catch (error) {
          setActionError(
            t("memory.recent.actionError", {
              message: error instanceof Error ? error.message : String(error),
            }),
          );
        } finally {
          setLoadingProjectSlugs((prev) => {
            const next = new Set(prev);
            next.delete(projectKey);
            return next;
          });
        }
      }
    },
    [expandedHistorySlugs, fullProjectStates, t],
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

        const refreshed = await getRecentMemorySnapshot(queryParams);
        applySnapshot(refreshed);

        if (expandedHistorySlugs.has(projectKey)) {
          const fullState = await getMemoryProjectState(projectKey);
          setFullProjectStates((prev) => ({
            ...prev,
            [projectKey]: fullState,
          }));
        }
      } catch (error) {
        setActionError(
          t("memory.recent.actionError", {
            message: error instanceof Error ? error.message : String(error),
          }),
        );
      } finally {
        setUpdatingNodeId(null);
      }
    },
    [
      applySnapshot,
      dismissedUndo?.nodeId,
      expandedHistorySlugs,
      queryParams,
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
      const refreshed = await getRecentMemorySnapshot(queryParams);
      applySnapshot(refreshed);
      if (expandedHistorySlugs.has(target.projectKey)) {
        const fullState = await getMemoryProjectState(target.projectKey);
        setFullProjectStates((prev) => ({
          ...prev,
          [target.projectKey]: fullState,
        }));
      }
    } catch (error) {
      setActionError(
        t("memory.recent.actionError", {
          message: error instanceof Error ? error.message : String(error),
        }),
      );
    } finally {
      setUpdatingNodeId(null);
    }
  }, [applySnapshot, dismissedUndo, expandedHistorySlugs, queryParams, t]);

  const rawProjects = useMemo(
    () => stateView?.snapshot?.projects ?? [],
    [stateView],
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
        <MemoryTimeRangeBar
          onChange={setTimeRange}
          t={t}
          value={timeRange}
        />
      </div>

      {stateView?.lastSync && stateView.lastSync.nodes.length > 0 && (
        <MemoryLastSyncBar
          lastSync={stateView.lastSync}
          onToggleOnlyLastSync={() => setOnlyLastSync((prev) => !prev)}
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
                onClick={() => void loadSnapshot()}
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
          <div className="grid h-full min-h-0 grid-cols-1 gap-3.5 lg:grid-cols-[17.5rem_minmax(0,1fr)]">
            {/* Left Navigation Pane */}
            <MemoryRecentSidebar
              dateGroups={dateGroups}
              expandedHistorySlugs={expandedHistorySlugs}
              loadingProjectSlugs={loadingProjectSlugs}
              onSelectDateKey={setSelectedDateKey}
              onSelectTopicKey={setSelectedTopicKey}
              onToggleProjectHistory={(projectKey) =>
                void handleToggleProjectHistory(projectKey)
              }
              selectedDateKey={selectedDateKey}
              selectedTopicKey={selectedTopicKey}
              sidebarProjects={sidebarProjects}
              t={t}
              totalVisibleNodes={totalVisibleNodes}
              view={view}
            />

            {/* Right Main List Stage */}
            <Panel
              className="flex min-h-0 flex-col overflow-hidden"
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
                    onToggleProjectHistory={(projectKey) =>
                      void handleToggleProjectHistory(projectKey)
                    }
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
          </div>
        )}
      </div>
    </div>
  );
}
