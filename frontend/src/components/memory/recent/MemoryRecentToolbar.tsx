import clsx from "clsx";
import { Filter, FolderOpen, History, RefreshCw, Sparkles, Tag } from "lucide-react";
import { useMemo, type ComponentProps } from "react";
import type { Translator } from "../../../i18n/I18nProvider";
import type { LastSyncReceipt } from "../../../types/memory";
import {
  ResponsiveDataToolbar,
  ToolbarSingleSelectDropdown,
  ToolbarViewToggle,
  type ResponsiveToolbarActionItem,
  type ResponsiveToolbarControlItem,
  type ToolbarViewOption,
} from "../../common/DataToolbar";
import type { PillTabItem } from "../../common/PillTabs";
import { Button } from "../../ui/button";
import { LazyTooltip } from "../../ui/tooltip";
import { MemoryTimeRangeDropdown } from "./MemoryTimeRangeDropdown";
import {
  formatShortTime,
  type MemoryTimeRangeSelection,
  type RecentKindFilter,
  type RecentStatusFilter,
  type RecentViewMode,
} from "./recentModel";

export interface MemoryRecentToolbarProps {
  effectiveOnlyLastSync: boolean;
  hasRecentRunFailure: boolean;
  isMemoryTaskRunning: boolean;
  kindFilter: RecentKindFilter;
  kindOptions: ComponentProps<
    typeof ToolbarSingleSelectDropdown<RecentKindFilter>
  >["options"];
  lastSync?: LastSyncReceipt | null;
  loading: boolean;
  onGenerateNow: () => void;
  onKindFilterChange: (next: RecentKindFilter) => void;
  onOpenRunsDrawer: () => void;
  onReslice: () => void;
  onSearchChange: (next: string) => void;
  onSelectProjectKey: (nextProj: string) => void;
  onSelectView: (id: RecentViewMode) => void;
  onStatusFilterChange: (next: RecentStatusFilter) => void;
  onTimeRangeChange: (next: MemoryTimeRangeSelection) => void;
  onToggleOnlyLastSync: () => void;
  pendingSessionCount: number;
  projectOptions: ComponentProps<
    typeof ToolbarSingleSelectDropdown<string>
  >["options"];
  reslicing: boolean;
  searchQuery: string;
  selectedProjectKey: string;
  statusFilter: RecentStatusFilter;
  statusOptions: ComponentProps<
    typeof ToolbarSingleSelectDropdown<RecentStatusFilter>
  >["options"];
  t: Translator;
  timeRange: MemoryTimeRangeSelection;
  view: RecentViewMode;
  viewTabs: PillTabItem<RecentViewMode>[];
}

export function MemoryRecentToolbar({
  effectiveOnlyLastSync,
  hasRecentRunFailure,
  isMemoryTaskRunning,
  kindFilter,
  kindOptions,
  lastSync,
  loading,
  onGenerateNow,
  onKindFilterChange,
  onOpenRunsDrawer,
  onReslice,
  onSearchChange,
  onSelectProjectKey,
  onSelectView,
  onStatusFilterChange,
  onTimeRangeChange,
  onToggleOnlyLastSync,
  pendingSessionCount,
  projectOptions,
  reslicing,
  searchQuery,
  selectedProjectKey,
  statusFilter,
  statusOptions,
  t,
  timeRange,
  view,
  viewTabs,
}: MemoryRecentToolbarProps) {
  const lastSyncCount = lastSync?.nodes.length ?? 0;
  const lastSyncTooltipContent = useMemo(() => {
    if (!lastSync || lastSync.nodes.length === 0) {
      return null;
    }
    const syncTimeLabel = formatShortTime(lastSync.syncedAt);
    return (
      <div className="flex flex-col gap-0.5 text-caption">
        <span className="font-medium text-on-surface">
          {t("memory.recent.lastSync.summary", {
            count: lastSync.nodes.length,
          })}
        </span>
        {syncTimeLabel && (
          <span className="font-mono text-on-surface-variant">
            {t("memory.recent.lastSync.syncedAt", { time: syncTimeLabel })}
          </span>
        )}
      </div>
    );
  }, [lastSync, t]);

  const viewOptions = useMemo<ToolbarViewOption<RecentViewMode>[]>(
    () =>
      viewTabs.map((tab) => ({
        value: tab.id,
        label: tab.label,
        icon: tab.icon,
      })),
    [viewTabs],
  );

  const controls = useMemo<ResponsiveToolbarControlItem[]>(() => {
    const items: ResponsiveToolbarControlItem[] = [
      {
        id: "view-mode",
        estimatedWidth: Math.max(76, viewOptions.length * 34 + 8),
        overflowPriority: 5,
        render: () => (
          <ToolbarViewToggle<RecentViewMode>
            ariaLabel={t("memory.recent.viewToggleLabel")}
            onChange={onSelectView}
            options={viewOptions}
            value={view}
          />
        ),
      },
      {
        id: "time-range",
        activeCount: timeRange.preset === "custom" ? 1 : 0,
        estimatedWidth: 112,
        overflowPriority: 10,
        render: () => (
          <MemoryTimeRangeDropdown
            onChange={onTimeRangeChange}
            t={t}
            value={timeRange}
          />
        ),
      },
      {
        id: "status",
        activeCount: statusFilter !== "all" ? 1 : 0,
        overflowPriority: 15,
        render: () => (
          <ToolbarSingleSelectDropdown
            active={statusFilter !== "all"}
            ariaLabel={t("memory.recent.filterStatusAll")}
            icon={<Filter size={14} />}
            onChange={onStatusFilterChange}
            options={statusOptions}
            value={statusFilter}
          />
        ),
      },
      {
        id: "kind",
        activeCount: kindFilter !== "all" ? 1 : 0,
        overflowPriority: 17,
        render: () => (
          <ToolbarSingleSelectDropdown
            active={kindFilter !== "all"}
            ariaLabel={t("memory.recent.filterKindAria")}
            icon={<Tag size={14} />}
            onChange={onKindFilterChange}
            options={kindOptions}
            value={kindFilter}
          />
        ),
      },
      {
        id: "project",
        activeCount: selectedProjectKey !== "all" ? 1 : 0,
        overflowPriority: 20,
        render: () => (
          <ToolbarSingleSelectDropdown
            active={selectedProjectKey !== "all"}
            ariaLabel={t("memory.recent.filterProjectAria")}
            icon={<FolderOpen size={14} />}
            onChange={onSelectProjectKey}
            options={projectOptions}
            value={selectedProjectKey}
          />
        ),
      },
    ];

    if (lastSyncCount > 0 && lastSyncTooltipContent) {
      items.push({
        id: "only-last-sync",
        activeCount: effectiveOnlyLastSync ? 1 : 0,
        overflowPriority: 25,
        render: () => (
          <LazyTooltip content={lastSyncTooltipContent} side="bottom">
            <Button
              aria-pressed={effectiveOnlyLastSync}
              className={clsx(
                "h-10 gap-1.5 rounded-full px-3 text-caption",
                effectiveOnlyLastSync
                  ? "border-status-create/50 bg-status-create/15 font-semibold text-status-create shadow-[inset_0_1px_0_rgb(var(--theme-inset-highlight)/0.16)] hover:bg-status-create/20 hover:text-status-create"
                  : "border-theme-control-border/80 bg-theme-control/70 text-theme-control-fg hover:border-status-create/45 hover:text-on-surface",
              )}
              data-testid="memory-only-last-sync-toggle"
              onClick={onToggleOnlyLastSync}
              size="sm"
              type="button"
              variant="outline"
            >
              <Sparkles
                className={clsx(
                  "size-3.5 shrink-0",
                  !effectiveOnlyLastSync && "text-status-create",
                )}
              />
              <span>
                {t("memory.recent.lastSync.onlyFilter")} ({lastSyncCount})
              </span>
            </Button>
          </LazyTooltip>
        ),
      });
    }

    return items;
  }, [
    effectiveOnlyLastSync,
    kindFilter,
    kindOptions,
    lastSyncCount,
    lastSyncTooltipContent,
    onKindFilterChange,
    onSelectProjectKey,
    onSelectView,
    onStatusFilterChange,
    onTimeRangeChange,
    onToggleOnlyLastSync,
    projectOptions,
    selectedProjectKey,
    statusFilter,
    statusOptions,
    t,
    timeRange,
    view,
    viewOptions,
  ]);

  const actions = useMemo<ResponsiveToolbarActionItem[]>(() => {
    const generateLabel = isMemoryTaskRunning
      ? t("memory.recent.generating")
      : pendingSessionCount > 0
        ? t("memory.recent.triggerGenerateWithCount", {
            count: pendingSessionCount,
          })
        : t("memory.recent.triggerGenerate");
    return [
      {
        id: "runs-history",
        icon: (
          <span className="relative inline-flex">
            <History size={15} />
            {hasRecentRunFailure && (
              <span
                aria-hidden="true"
                className="absolute -right-0.5 -top-0.5 size-2 rounded-full bg-status-conflict"
                data-testid="runs-history-failure-dot"
              />
            )}
          </span>
        ),
        label: hasRecentRunFailure
          ? t("memory.recent.runsHistoryFailedHint")
          : t("memory.recent.runsHistory"),
        onClick: onOpenRunsDrawer,
        role: "direct",
        text: t("memory.recent.runsHistory"),
      },
      {
        id: "reslice",
        disabled: reslicing || loading,
        icon: (
          <RefreshCw
            className={reslicing ? "animate-spin" : undefined}
            size={15}
          />
        ),
        label: t("memory.recent.resliceTitle"),
        onClick: onReslice,
        role: "direct",
        text: t("memory.recent.reslice"),
      },
      {
        id: "generate",
        disabled: isMemoryTaskRunning,
        icon: (
          <Sparkles
            className={isMemoryTaskRunning ? "animate-pulse" : undefined}
            size={15}
          />
        ),
        label: generateLabel,
        onClick: onGenerateNow,
        primary: true,
        role: "primary",
        text: generateLabel,
      },
    ];
  }, [
    hasRecentRunFailure,
    isMemoryTaskRunning,
    loading,
    onGenerateNow,
    onOpenRunsDrawer,
    onReslice,
    pendingSessionCount,
    reslicing,
    t,
  ]);

  return (
    <ResponsiveDataToolbar
      actions={actions}
      ariaLabel={t("memory.recent.toolbarLabel")}
      className="relative z-30"
      controls={controls}
      overflowLabels={{
        actionsSection: t("toolbar.overflow.actionsSection"),
        controlsSection: t("toolbar.overflow.controlsSection"),
        more: t("toolbar.overflow.more"),
        moreWithActiveFilters: (count) =>
          t("toolbar.overflow.moreWithActiveFilters", { count }),
      }}
      search={{
        commitDelayMs: 150,
        commitImmediatelyWhen: (next) => next.trim().length === 0,
        labels: {
          activeTooltip: (label, activeQuery) =>
            t("toolbar.search.activeTooltip", { label, query: activeQuery }),
          clear: t("toolbar.search.clear"),
          popoverHint: t("toolbar.search.popoverHint"),
        },
        onChange: onSearchChange,
        placeholder: t("memory.recent.searchPlaceholder"),
        value: searchQuery,
      }}
    />
  );
}
