import {
  AlertCircle,
  Clock3,
  Filter,
  GitBranch,
  Layers,
  RefreshCw,
  Sparkles,
} from "lucide-react";
import { useCallback, useMemo, useRef, type UIEvent } from "react";
import { useRafScrollReporter } from "../../hooks/useRafScrollReporter";
import type { Translator } from "../../i18n/I18nProvider";
import type { AppShortcut } from "../../types";
import type {
  MemoryNavigationTarget,
  MemoryNodeStatus,
  RecentMemoryEvent,
  RecentTreeNodeView,
} from "../../types/memory";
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
import { MemoryRecentBanners } from "./recent/MemoryRecentBanners";
import { MemoryRecentSidebar } from "./recent/MemoryRecentSidebar";
import { MemoryRecentToolbar } from "./recent/MemoryRecentToolbar";
import {
  estimateMemoryStreamRowSize,
  MemoryStreamRowItem,
  MemoryStreamRowSkeleton,
} from "./recent/MemoryStreamRowItem";
import { MemoryTimeRangeBar } from "./recent/MemoryTimeRangeBar";
import {
  parseNodeAnchor,
  type RecentMetricsSummary,
  type RecentStatusFilter,
  type RecentViewMode,
} from "./recent/recentModel";
import { useMemoryRecentController } from "./recent/useMemoryRecentController";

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

export function MemoryRecentWorkspace({
  appShortcuts = [],
  onEventOpen: _legacyOnEventOpen,
  onMetricsChange,
  onNavigateSession,
  onStatusFilterChange,
  statusFilter: controlledStatusFilter,
  t,
}: MemoryRecentWorkspaceProps) {
  const {
    activeScope,
    actionError,
    dateGroups,
    dismissedUndo,
    effectiveOnlyLastSync,
    expandedHistorySlugs,
    filteredProjects,
    handleGenerateNow,
    handleReslice,
    handleStatusChange,
    handleToggleProjectHistory,
    handleUndoDismiss,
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
    setActionError,
    setDismissedUndo,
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
  const scrollContainerRef = useRef<HTMLDivElement | null>(null);
  const streamVirtualized = streamRows.length >= VIRTUALIZATION_MIN_ITEMS;

  useRestoredScrollTop({
    collapsible,
    ready: Boolean(stateView) && streamRows.length > 0,
    resetKey: `${activeScope.tenantId}:${activeScope.epoch}`,
    scrollElementRef: scrollContainerRef,
    targetScrollTop: recentScrollTop,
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

  function clearFilters() {
    setStatusFilter("all");
    setSelectedProjectKey("all");
    setSelectedTopicKey("all");
    setSelectedDateKey("all");
    setSearchQuery("");
    setOnlyLastSync(false);
    resetPrimaryScrollToTop();
  }

  return (
    <div
      className="flex min-h-0 flex-1 flex-col gap-3"
      data-testid="memory-recent-workspace"
    >
      <WorkspaceToolbarSlot>
        <MemoryRecentToolbar
          isMemoryTaskRunning={isMemoryTaskRunning}
          loading={loading}
          onGenerateNow={() => void handleGenerateNow()}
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
          projectOptions={projectOptions}
          reslicing={reslicing}
          searchQuery={searchQuery}
          selectedProjectKey={selectedProjectKey}
          statusFilter={statusFilter}
          statusOptions={statusOptions}
          t={t}
          view={view}
          viewTabs={viewTabs}
        />

        <div className="flex flex-wrap items-center justify-between gap-2">
          <MemoryTimeRangeBar onChange={setTimeRange} t={t} value={timeRange} />
        </div>

        <MemoryRecentBanners
          actionError={actionError}
          dismissedSummary={dismissedUndo?.summary ?? null}
          effectiveOnlyLastSync={effectiveOnlyLastSync}
          lastSync={stateView?.lastSync}
          onClearActionError={() => setActionError(null)}
          onClearDismissed={() => setDismissedUndo(null)}
          onToggleOnlyLastSync={() => {
            setOnlyLastSync(!onlyLastSync);
            resetPrimaryScrollToTop();
          }}
          onUndoDismiss={() => void handleUndoDismiss()}
          t={t}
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
                          appShortcuts={appShortcuts}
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
    </div>
  );
}
