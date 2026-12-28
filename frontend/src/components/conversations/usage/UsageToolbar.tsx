import React, { useMemo } from "react";
import { Clock3, FolderOpen, Layers, RefreshCw } from "lucide-react";
import type {
  UsageProjectBreakdown,
  UsageSourceBreakdown,
} from "../../../types/usage";
import { cn } from "../../../lib/utils";
import {
  ResponsiveDataToolbar,
  ToolbarSingleSelectDropdown,
  type ResponsiveToolbarActionItem,
  type ResponsiveToolbarControlItem,
  type ToolbarSelectOption,
} from "../../common/DataToolbar";
import { DateRangePicker } from "./DateRangePicker";
import type { UsageTimeRangeValue } from "../../../store/ui/usageUiStore";

/** 时间范围口径的唯一事实源在 `usageUiStore`，这里仅做同名再导出以保持既有引用。 */
export type TimeRangeValue = UsageTimeRangeValue;

interface UsageToolbarProps {
  timeRange: TimeRangeValue;
  onTimeRangeChange: (range: TimeRangeValue) => void;
  startDate?: string | null;
  endDate?: string | null;
  onDateRangeChange?: (start: string | null, end: string | null) => void;
  selectedInstance: string;
  onInstanceChange: (instance: string) => void;
  selectedProject?: string;
  onProjectChange?: (project: string) => void;
  projects?: UsageProjectBreakdown[];
  sources: UsageSourceBreakdown[];
  /** 重新拉取看板数据。 */
  onRefresh: () => void;
  /** 正在加载看板数据（首屏或手动刷新）。 */
  refreshing: boolean;
  /** 触发一次本地会话同步（可选）。 */
  onSync?: () => void;
  /** 对话同步任务是否正在运行。 */
  syncing?: boolean;
  /** 当前筛选区间内的请求数（随筛选变化）。 */
  totalRequests: number;
  /** 当前筛选区间内命中的模型数量。 */
  modelCount: number;
  /** 最近一次成功加载看板的时间。 */
  lastRefreshedAt?: Date | null;
  className?: string;
}

export const UsageToolbar: React.FC<UsageToolbarProps> = ({
  timeRange,
  onTimeRangeChange,
  startDate,
  endDate,
  onDateRangeChange,
  selectedInstance,
  onInstanceChange,
  selectedProject = "all",
  onProjectChange,
  projects = [],
  sources,
  onRefresh,
  refreshing,
  onSync,
  syncing = false,
  totalRequests,
  modelCount,
  lastRefreshedAt,
  className,
}) => {
  const lastRefreshedText = lastRefreshedAt
    ? lastRefreshedAt.toLocaleTimeString([], {
        hour: "2-digit",
        minute: "2-digit",
      })
    : null;

  const timeRangeOptions = useMemo<
    ToolbarSelectOption<TimeRangeValue>[]
  >(() => {
    const items: ToolbarSelectOption<TimeRangeValue>[] = [];
    if (timeRange === "custom") {
      items.push({ value: "custom", label: "自定义区间" });
    }
    items.push(
      { value: "today", label: "今天" },
      { value: "last_7_days", label: "近 7 天" },
      { value: "last_30_days", label: "近 30 天" },
      { value: "last_90_days", label: "近 90 天" },
      { value: "all_time", label: "全部" },
    );
    return items;
  }, [timeRange]);

  const instanceOptions = useMemo<ToolbarSelectOption<string>[]>(
    () => [
      { value: "all", label: "全部实例" },
      ...sources.map((s) => ({
        value: s.sourceId,
        label: s.sourceName || s.appName,
      })),
    ],
    [sources],
  );

  const projectOptions = useMemo<ToolbarSelectOption<string>[]>(
    () => [
      { value: "all", label: "全部项目" },
      ...projects.map((p) => ({
        value: p.projectPath,
        label: p.displayName,
      })),
    ],
    [projects],
  );

  const controls = useMemo<ResponsiveToolbarControlItem[]>(
    () => [
      {
        id: "time-range",
        activeCount: timeRange !== "last_7_days" ? 1 : 0,
        estimatedWidth: 124,
        overflowPriority: 10,
        render: () => (
          <ToolbarSingleSelectDropdown<TimeRangeValue>
            active={timeRange !== "last_7_days"}
            ariaLabel="相对范围"
            icon={<Clock3 aria-hidden className="size-3.5" />}
            onChange={(nextVal) => {
              if (nextVal !== "custom" && onDateRangeChange) {
                onDateRangeChange(null, null);
              }
              onTimeRangeChange(nextVal);
            }}
            options={timeRangeOptions}
            value={timeRange}
          />
        ),
      },
      {
        id: "date-range",
        activeCount: startDate && endDate ? 1 : 0,
        estimatedWidth: 168,
        overflowPriority: 25,
        render: () => (
          <DateRangePicker
            endDate={endDate}
            onChange={(start, end) => {
              if (onDateRangeChange) {
                onDateRangeChange(start, end);
              }
              if (start && end) {
                onTimeRangeChange("custom");
              } else if (!start && !end) {
                onTimeRangeChange("last_7_days");
              }
            }}
            startDate={startDate}
          />
        ),
      },
      {
        id: "instance",
        activeCount: selectedInstance !== "all" ? 1 : 0,
        estimatedWidth: 132,
        overflowPriority: 15,
        render: () => (
          <ToolbarSingleSelectDropdown<string>
            active={selectedInstance !== "all"}
            ariaLabel="实例"
            icon={<Layers aria-hidden className="size-3.5" />}
            onChange={onInstanceChange}
            options={instanceOptions}
            value={selectedInstance}
          />
        ),
      },
      {
        id: "project",
        activeCount: selectedProject !== "all" ? 1 : 0,
        estimatedWidth: 140,
        overflowPriority: 20,
        render: () => (
          <ToolbarSingleSelectDropdown<string>
            active={selectedProject !== "all"}
            ariaLabel="项目"
            icon={<FolderOpen aria-hidden className="size-3.5" />}
            onChange={(val) => onProjectChange?.(val)}
            options={projectOptions}
            value={selectedProject}
          />
        ),
      },
    ],
    [
      endDate,
      instanceOptions,
      onDateRangeChange,
      onInstanceChange,
      onProjectChange,
      onTimeRangeChange,
      projectOptions,
      selectedInstance,
      selectedProject,
      startDate,
      timeRange,
      timeRangeOptions,
    ],
  );

  const actions = useMemo<ResponsiveToolbarActionItem[]>(() => {
    const items: ResponsiveToolbarActionItem[] = [
      {
        id: "refresh",
        disabled: refreshing,
        icon: (
          <RefreshCw className={cn("size-3.5", refreshing && "animate-spin")} />
        ),
        label: refreshing ? "正在刷新..." : "刷新数据",
        onClick: onRefresh,
        role: "direct",
        text: refreshing ? "正在刷新..." : "刷新数据",
      },
    ];
    if (onSync) {
      items.push({
        id: "sync",
        disabled: syncing,
        icon: (
          <RefreshCw className={cn("size-3.5", syncing && "animate-spin")} />
        ),
        label: syncing ? "正在同步..." : "同步对话",
        onClick: onSync,
        primary: true,
        role: "primary",
        text: syncing ? "正在同步..." : "同步对话",
      });
    }
    return items;
  }, [onRefresh, onSync, refreshing, syncing]);

  return (
    <div className={cn("flex flex-col gap-3", className)}>
      {/* Top Filter Bar — relative z-30 提升层叠上下文，避免内部 DateRangePicker 弹层被下方卡片遮盖 */}
      <ResponsiveDataToolbar
        actions={actions}
        ariaLabel="用量统计筛选工具栏"
        className="relative z-30 rounded-2xl border border-theme-card-border/75 bg-[linear-gradient(135deg,rgb(var(--theme-toolbar-bg)/0.82),rgb(var(--theme-card-header)/0.72))] px-4 py-3 shadow-[var(--theme-shadow-toolbar),inset_0_1px_0_rgb(var(--theme-inset-highlight)/0.16)] backdrop-blur-xl"
        controls={controls}
        search={null}
      />

      {/* Metadata summary line — 请求数/模型数来自 UsageDashboardDto；刷新时间为本地加载时刻 */}
      <div
        className="flex flex-wrap items-center gap-x-1.5 gap-y-1 px-1 text-caption text-on-surface-variant"
        data-testid="usage-meta-line"
      >
        <span>区间</span>
        <span className="font-medium tabular-nums text-on-surface">
          {totalRequests.toLocaleString()}
        </span>
        <span>次请求</span>
        <span aria-hidden="true">·</span>
        <span className="font-medium tabular-nums text-on-surface">
          {modelCount}
        </span>
        <span>个模型</span>
        {lastRefreshedText ? (
          <>
            <span aria-hidden="true">·</span>
            <span>最近刷新</span>
            <span className="font-medium tabular-nums text-on-surface">
              {lastRefreshedText}
            </span>
          </>
        ) : null}
      </div>
    </div>
  );
};
