import React from "react";
import type {
  UsageProjectBreakdown,
  UsageSourceBreakdown,
} from "../../../types/usage";
import { Button } from "../../ui/button";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "../../ui/select";
import { RefreshCw } from "lucide-react";
import { cn } from "../../../lib/utils";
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

  return (
    <div className={cn("flex flex-col gap-3", className)}>
      {/* Top Filter Bar */}
      {/* Top Filter Bar — relative z-30 提升层叠上下文，避免内部 DateRangePicker 弹层被下方 backdrop-blur 卡片（DOM 靠后）遮盖 */}
      <div className="relative z-30 flex flex-wrap items-center justify-between gap-x-3 gap-y-2.5 rounded-2xl border border-theme-card-border/75 bg-[linear-gradient(135deg,rgb(var(--theme-toolbar-bg)/0.82),rgb(var(--theme-card-header)/0.72))] px-4 py-3 shadow-[var(--theme-shadow-toolbar),inset_0_1px_0_rgb(var(--theme-inset-highlight)/0.16)] backdrop-blur-xl">
        <div className="flex flex-wrap items-center gap-x-3 gap-y-2">
          {/* Time range selector */}
          <div className="flex items-center gap-1.5">
            <span className="text-body-sm font-medium text-on-surface-variant shrink-0">
              相对范围
            </span>
            <div className="w-[108px]">
              <Select
                value={timeRange}
                onValueChange={(val) => {
                  const nextVal = val as TimeRangeValue;
                  if (nextVal !== "custom" && onDateRangeChange) {
                    onDateRangeChange(null, null);
                  }
                  onTimeRangeChange(nextVal);
                }}
              >
                <SelectTrigger
                  size="sm"
                  className="h-9 rounded-xl border-theme-control-border/80 bg-theme-control/60 shadow-[var(--theme-shadow-control-inset)] hover:border-theme-nav-active-border/50"
                >
                  <SelectValue placeholder="选择范围" />
                </SelectTrigger>
                <SelectContent className="rounded-xl border-theme-card-border bg-theme-card-header/95 backdrop-blur-xl">
                  {timeRange === "custom" && (
                    <SelectItem value="custom">自定义区间</SelectItem>
                  )}
                  <SelectItem value="today">今天</SelectItem>
                  <SelectItem value="last_7_days">近 7 天</SelectItem>
                  <SelectItem value="last_30_days">近 30 天</SelectItem>
                  <SelectItem value="last_90_days">近 90 天</SelectItem>
                  <SelectItem value="all_time">全部</SelectItem>
                </SelectContent>
              </Select>
            </div>
          </div>

          {/* Date range picker */}
          <div className="flex items-center gap-1.5">
            <span className="text-body-sm font-medium text-on-surface-variant shrink-0">
              日期区间
            </span>
            <DateRangePicker
              startDate={startDate}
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
            />
          </div>

          {/* Instance selector */}
          <div className="flex items-center gap-1.5">
            <span className="text-body-sm font-medium text-on-surface-variant shrink-0">
              实例
            </span>
            <div className="w-[120px]">
              <Select
                value={selectedInstance}
                onValueChange={(val) => onInstanceChange(val)}
              >
                <SelectTrigger
                  size="sm"
                  className="h-9 rounded-xl border-theme-control-border/80 bg-theme-control/60 shadow-[var(--theme-shadow-control-inset)] hover:border-theme-nav-active-border/50"
                >
                  <SelectValue placeholder="选择实例" />
                </SelectTrigger>
                <SelectContent className="rounded-xl border-theme-card-border bg-theme-card-header/95 backdrop-blur-xl">
                  <SelectItem value="all">全部实例</SelectItem>
                  {sources.map((s) => (
                    <SelectItem key={s.sourceId} value={s.sourceId}>
                      {s.sourceName || s.appName}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </div>
          </div>

          {/* Project selector */}
          <div className="flex items-center gap-1.5">
            <span className="text-body-sm font-medium text-on-surface-variant shrink-0">
              项目
            </span>
            <div className="w-[140px]">
              <Select
                value={selectedProject}
                onValueChange={(val) => onProjectChange?.(val)}
              >
                <SelectTrigger
                  size="sm"
                  className="h-9 rounded-xl border-theme-control-border/80 bg-theme-control/60 shadow-[var(--theme-shadow-control-inset)] hover:border-theme-nav-active-border/50"
                >
                  <SelectValue placeholder="选择项目" />
                </SelectTrigger>
                <SelectContent className="rounded-xl border-theme-card-border bg-theme-card-header/95 backdrop-blur-xl max-h-[300px]">
                  <SelectItem value="all">全部项目</SelectItem>
                  {projects.map((p) => (
                    <SelectItem key={p.projectPath} value={p.projectPath}>
                      {p.displayName}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </div>
          </div>
        </div>

        {/* Action buttons: 始终右对齐；桌面宽屏与筛选器保持同一行 */}
        <div className="ml-auto flex shrink-0 items-center gap-2">
          <Button
            variant="outline"
            size="sm"
            onClick={onRefresh}
            disabled={refreshing}
            className="h-9 gap-1.5 rounded-xl px-3.5 text-caption"
          >
            <RefreshCw
              className={cn("size-3.5", refreshing && "animate-spin")}
            />
            <span>{refreshing ? "正在刷新..." : "刷新数据"}</span>
          </Button>
          {onSync ? (
            <Button
              variant="default"
              size="sm"
              onClick={onSync}
              disabled={syncing}
              className="h-9 gap-1.5 rounded-xl px-3.5 text-caption shadow-[var(--theme-glow)]"
            >
              <RefreshCw
                className={cn("size-3.5", syncing && "animate-spin")}
              />
              <span>{syncing ? "正在同步..." : "同步对话"}</span>
            </Button>
          ) : null}
        </div>
      </div>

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
