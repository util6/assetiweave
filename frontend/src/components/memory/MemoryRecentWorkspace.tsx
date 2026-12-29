import {
  AlertCircle,
  Clock3,
  Filter,
  GitBranch,
  Layers,
  Loader2,
  RefreshCw,
  Sparkles,
  Square,
} from "lucide-react";
import {
  useCallback,
  useContext,
  useMemo,
  useRef,
  useState,
  type UIEvent,
} from "react";
import { WorkspaceContext } from "../../router/WorkspaceContext";
import { useRafScrollReporter } from "../../hooks/useRafScrollReporter";
import type { Translator } from "../../i18n/I18nProvider";
import { repairMessage } from "../../store/settings/aiBindings";
import { useAppUiStore } from "../../store/ui/appUiStore";
import { formatErrorMessage } from "../../utils/error";
import type {
  MemoryNavigationTarget,
  MemoryNodeStatus,
  RecentMemoryEvent,
  RecentTreeNodeView,
} from "../../types/memory";
import { useAiBusinessBindings } from "../runtime/bindings/useAiBusinessBindings";
import { useCollapsibleHeader } from "../common/CollapsibleHeader";
import type { PillTabItem } from "../common/PillTabs";
import { WorkspaceToolbarSlot } from "../common/WorkspacePageShell";
import {
  RenderActivityProvider,
  RenderSafeScrollSurface,
  useRestoredScrollTop,
  VirtualizedCollection,
  VIRTUALIZATION_MIN_ITEMS,
  renderingFlags,
} from "../common/rendering";
import { Badge } from "../foundation/Badge";
import { EmptyState } from "../foundation/EmptyState";
import { Panel } from "../foundation/Panel";
import { AppSkeleton } from "../foundation/skeleton";
import { TruncatedText } from "../foundation/TruncatedText";
import { ResizableColumns } from "../layout/ResizableColumns";
import { Button } from "../ui/button";
import { MemoryGeneratePreviewDialog } from "./recent/MemoryGeneratePreviewDialog";
import { MemoryRecentSidebar } from "./recent/MemoryRecentSidebar";
import { MemoryRecentToolbar } from "./recent/MemoryRecentToolbar";
import { MemoryRunsDrawer } from "./recent/MemoryRunsDrawer";
import {
  estimateMemoryStreamRowSize,
  MemoryStreamRowItem,
  MemoryStreamRowSkeleton,
} from "./recent/MemoryStreamRowItem";
import {
  parseNodeAnchor,
  type RecentMetricsSummary,
  type RecentStatusFilter,
  type RecentViewMode,
} from "./recent/recentModel";
import { useMemoryRecentController } from "./recent/useMemoryRecentController";

export { parseNodeAnchor };

function extractProjectKeyFromTopicKey(topicKey: string): string | null {
  if (!topicKey || topicKey === "all") return null;
  if (topicKey.startsWith("project:")) {
    const slug = topicKey.slice("project:".length).trim();
    return slug || null;
  }
  const sep = topicKey.indexOf("::");
  if (sep > 0) {
    const slug = topicKey.slice(0, sep).trim();
    return slug || null;
  }
  return null;
}

export interface MemoryRecentWorkspaceProps {
  onEventOpen?: (event: RecentMemoryEvent) => void;
  onMetricsChange?: (metrics: RecentMetricsSummary) => void;
  onNavigateSession?: (target: MemoryNavigationTarget) => void;
  onStatusFilterChange?: (status: RecentStatusFilter) => void;
  statusFilter?: RecentStatusFilter;
  t: Translator;
}

export function MemoryRecentWorkspace({
  onEventOpen: _legacyOnEventOpen,
  onMetricsChange,
  onNavigateSession,
  onStatusFilterChange,
  statusFilter: controlledStatusFilter,
  t,
}: MemoryRecentWorkspaceProps) {
  const {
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
  } = useMemoryRecentController({
    controlledStatusFilter,
    onMetricsChange,
    onStatusFilterChange,
    t,
  });

  const collapsible = useCollapsibleHeader();
  const workspace = useContext(WorkspaceContext);
  const bindingsQuery = useAiBusinessBindings();
  const scrollContainerRef = useRef<HTMLDivElement | null>(null);
  const [initialRecentScrollTop] = useState(() => getRecentScrollTop());
  const [previewDialogOpen, setPreviewDialogOpen] = useState(false);
  const [runsDrawerOpen, setRunsDrawerOpen] = useState(false);
  const streamVirtualized = streamRows.length >= VIRTUALIZATION_MIN_ITEMS;

  const cognitionBindingIssue = useMemo(() => {
    const slot = bindingsQuery.data?.slots.find(
      (item) => item.slot === "memory.cognition",
    );
    if (!slot) return null;
    if (slot.repairReason != null || !slot.providerInstanceId) {
      return repairMessage(slot) || t("memory.recent.preview.bindingIssueTitle");
    }
    return null;
  }, [bindingsQuery.data?.slots, t]);

  const effectiveActiveProjectKey = useMemo(() => {
    if (selectedProjectKey !== "all") return selectedProjectKey;
    return extractProjectKeyFromTopicKey(selectedTopicKey) ?? "all";
  }, [selectedProjectKey, selectedTopicKey]);

  const activeProjectTitle = useMemo(() => {
    if (effectiveActiveProjectKey === "all") return null;
    return (
      rawProjects.find((item) => item.projectKey === effectiveActiveProjectKey)
        ?.projectTitle ?? effectiveActiveProjectKey
    );
  }, [effectiveActiveProjectKey, rawProjects]);

  const handleOpenPreview = useCallback(() => {
    setPreviewDialogOpen(true);
    void backlogQuery.refetch();
  }, [backlogQuery]);

  const handleOpenBindings = useCallback(() => {
    setPreviewDialogOpen(false);
    useAppUiStore.getState().requestAiCapabilitiesTab("bindings", "memory.cognition");
    workspace?.navigateToWorkspaceRoute({
      headerTabId: "ai-capabilities",
      subNavId: "bindings",
    });
  }, [workspace]);

  const activeProgressCurrent = activeMemoryTask?.progress?.current ?? 0;
  const activeProgressTotal = activeMemoryTask?.progress?.total ?? 0;
  const activeProgressPercent =
    activeProgressTotal > 0
      ? Math.min(100, Math.round((activeProgressCurrent / activeProgressTotal) * 100))
      : null;

  useRestoredScrollTop({
    collapsible,
    ready: Boolean(stateView) && streamRows.length > 0,
    resetKey: "memory-recent",
    scrollElementRef: scrollContainerRef,
    targetScrollTop: initialRecentScrollTop,
    virtualized: streamVirtualized,
  });

  const resetPrimaryScrollToTop = useCallback(() => {
    setRecentScrollTop(0);
    const element = scrollContainerRef.current;
    if (!element) {
      return;
    }
    element.scrollTop = 0;
    collapsible?.syncScrollSource(element);
  }, [collapsible, setRecentScrollTop]);

  const reportPrimaryScrollTop = useRafScrollReporter(setRecentScrollTop);

  const handlePrimaryScroll = useCallback(
    (event: UIEvent<HTMLDivElement>) => {
      reportPrimaryScrollTop(event.currentTarget.scrollTop);
    },
    [reportPrimaryScrollTop],
  );

  const handleRowStatusChange = useCallback(
    (
      targetNode: RecentTreeNodeView,
      nextStatus: MemoryNodeStatus,
      projectKey: string,
    ) => {
      void handleStatusChange(targetNode, nextStatus, projectKey);
    },
    [handleStatusChange],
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

  const kindOptions = useMemo(
    () => [
      { value: "all" as const, label: t("memory.recent.filterKindAll") },
      { value: "task" as const, label: t("memory.recent.kind.task") },
      { value: "decision" as const, label: t("memory.recent.kind.decision") },
      { value: "pitfall" as const, label: t("memory.recent.kind.pitfall") },
    ],
    [t],
  );

  function clearFilters() {
    setStatusFilter("all");
    setKindFilter("all");
    setSelectedProjectKey("all");
    setSelectedTopicKey("all");
    setSelectedDateKey("all");
    setSearchQuery("");
    setOnlyLastSync(false);
    resetPrimaryScrollToTop();
  }

  const activeProgressStrip = activeMemoryTask ? (
    <div
      className="flex min-w-0 max-w-full items-center gap-2 rounded-full border border-theme-nav-active-border/45 bg-theme-control/60 py-1 pl-2.5 pr-1.5"
      data-testid="memory-cognition-progress-bar"
      role="status"
    >
      <Loader2 className="shrink-0 animate-spin text-primary" size={13} />
      <TruncatedText className="max-w-[16rem] text-caption font-medium text-on-surface">
        {activeMemoryTask.progress?.note || t("memory.recent.generating")}
      </TruncatedText>
      {activeProgressPercent !== null && (
        <div className="h-1.5 w-14 shrink-0 overflow-hidden rounded-full bg-theme-control-border/50">
          <div
            className="h-full rounded-full bg-primary transition-[width] duration-200"
            style={{ width: `${activeProgressPercent}%` }}
          />
        </div>
      )}
      <Button
        className="h-6 rounded-full px-2 text-caption"
        onClick={() => void handleCancelMemoryTask()}
        size="sm"
        type="button"
        variant="outline"
      >
        <Square size={10} />
        <span>{t("memory.recent.progressCancel")}</span>
      </Button>
    </div>
  ) : null;

  return (
    <div
      className="flex min-h-0 flex-1 flex-col gap-3"
      data-testid="memory-recent-workspace"
    >
      <WorkspaceToolbarSlot>
        <MemoryRecentToolbar
          effectiveOnlyLastSync={effectiveOnlyLastSync}
          hasRecentRunFailure={hasRecentRunFailure}
          isMemoryTaskRunning={isMemoryTaskRunning}
          kindFilter={kindFilter}
          kindOptions={kindOptions}
          lastSync={stateView?.lastSync}
          loading={loading}
          onGenerateNow={handleOpenPreview}
          onKindFilterChange={(nextKind) => {
            setKindFilter(nextKind);
            resetPrimaryScrollToTop();
          }}
          onOpenRunsDrawer={() => setRunsDrawerOpen(true)}
          onReslice={() => void handleReslice()}
          onSearchChange={setSearchQuery}
          onSelectProjectKey={(nextProj) => {
            setSelectedProjectKey(nextProj);
            setSelectedTopicKey("all");
            resetPrimaryScrollToTop();
          }}
          onSelectView={(id) => {
            setView(id);
            setSelectedTopicKey("all");
            setSelectedDateKey("all");
            resetPrimaryScrollToTop();
          }}
          onStatusFilterChange={(nextStatus) => {
            setStatusFilter(nextStatus);
            resetPrimaryScrollToTop();
          }}
          onTimeRangeChange={(nextTimeRange) => {
            setTimeRange(nextTimeRange);
            resetPrimaryScrollToTop();
          }}
          onToggleOnlyLastSync={() => {
            setOnlyLastSync(!onlyLastSync);
            resetPrimaryScrollToTop();
          }}
          pendingSessionCount={pendingSessionCount}
          projectOptions={projectOptions}
          reslicing={reslicing}
          searchQuery={searchQuery}
          selectedProjectKey={selectedProjectKey}
          statusFilter={statusFilter}
          statusOptions={statusOptions}
          t={t}
          timeRange={timeRange}
          view={view}
          viewTabs={viewTabs}
        />
      </WorkspaceToolbarSlot>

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
              <div className="flex flex-col items-center gap-3">
                {activeProgressStrip}
                <div className="flex flex-wrap items-center justify-center gap-2.5">
                  <Button
                    disabled={isMemoryTaskRunning}
                    onClick={handleOpenPreview}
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
              onSelectDateKey={(nextDateKey) => {
                setSelectedDateKey(nextDateKey);
                resetPrimaryScrollToTop();
              }}
              onSelectTopicKey={(nextTopicKey) => {
                setSelectedTopicKey(nextTopicKey);
                resetPrimaryScrollToTop();
              }}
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

                <div className="flex flex-wrap items-center gap-2">
                  {activeProgressStrip}
                  {rightHeaderMeta.hasSelection && (
                    <Button
                      className="h-7 rounded-full px-3 text-caption"
                      onClick={() => {
                        setSelectedTopicKey("all");
                        setSelectedDateKey("all");
                        resetPrimaryScrollToTop();
                      }}
                      size="sm"
                      type="button"
                      variant="outline"
                    >
                      <span>{t("memory.recent.showAllSelection")}</span>
                    </Button>
                  )}
                </div>
              </header>

              <RenderSafeScrollSurface
                className="min-h-0 flex-1 p-4 sm:p-5"
                onScroll={handlePrimaryScroll}
                ref={scrollContainerRef}
                scrollRole="primary"
                tabIndex={0}
              >
                <RenderActivityProvider scrollElementRef={scrollContainerRef}>
                  <div
                    className="render-safe-scroll-content"
                    data-testid={
                      view === "project"
                        ? "recent-topic-tree"
                        : "memory-date-rail-view"
                    }
                  >
                    <VirtualizedCollection
                      className={streamVirtualized ? undefined : "grid gap-3"}
                      contentVisibilityContainmentEnabled={
                        renderingFlags.sessionCardContentVisibilityContainment
                      }
                      deferredRenderingEnabled={
                        renderingFlags.deferredSkeletonRendering &&
                        streamVirtualized
                      }
                      estimateSize={estimateMemoryStreamRowSize}
                      fallback={(item) => (
                        <MemoryStreamRowSkeleton row={item} />
                      )}
                      gap={12}
                      getItemKey={(row) => row.key}
                      items={streamRows}
                      minItems={VIRTUALIZATION_MIN_ITEMS}
                      renderItem={(row) => (
                        <MemoryStreamRowItem
                          onNavigateSession={onNavigateSession}
                          onStatusChange={handleRowStatusChange}
                          onToggleProjectHistory={handleToggleProjectHistory}
                          onToggleTopicCollapse={toggleCollapsedTopicKey}
                          row={row}
                          t={t}
                          updatingNodeId={updatingNodeId}
                        />
                      )}
                      scrollElementRef={scrollContainerRef}
                      size="regular"
                    />
                  </div>
                </RenderActivityProvider>
              </RenderSafeScrollSurface>
            </Panel>
          </ResizableColumns>
        )}
      </div>

      {previewDialogOpen && (
        <MemoryGeneratePreviewDialog
          activeProjectKey={effectiveActiveProjectKey}
          activeProjectTitle={activeProjectTitle}
          backlog={backlogQuery.data ?? null}
          backlogError={
            backlogQuery.error ? formatErrorMessage(backlogQuery.error) : null
          }
          backlogLoading={backlogQuery.isLoading}
          bindingIssueMessage={cognitionBindingIssue}
          isRunning={isMemoryTaskRunning}
          onClose={() => setPreviewDialogOpen(false)}
          onConfirm={(options) => {
            setPreviewDialogOpen(false);
            void handleGenerateNow(options);
          }}
          onOpenBindings={handleOpenBindings}
          t={t}
        />
      )}

      {runsDrawerOpen && (
        <MemoryRunsDrawer
          activeMemoryTask={activeMemoryTask}
          onCancelActiveTask={handleCancelMemoryTask}
          onClose={() => setRunsDrawerOpen(false)}
          onRetryStarted={() => void refreshMemoryTasks()}
          t={t}
        />
      )}
    </div>
  );
}
