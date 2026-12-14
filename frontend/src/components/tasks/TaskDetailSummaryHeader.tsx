import { useEffect, useRef, useState } from "react";
import { Ban, Check, Clock, Copy, RotateCcw } from "lucide-react";
import clsx from "clsx";
import { TruncatedText } from "../foundation/TruncatedText";
import { Button } from "../ui/button";
import { LazyTooltip } from "../ui/tooltip";
import type { TaskView } from "../../types/taskCenter";
import {
  TaskKindIcon,
  TaskStateBadge,
  formatDuration,
  formatTaskCategoryLabel,
  formatTimeShort,
} from "./taskPresentation";

interface TaskDetailSummaryHeaderProps {
  actionBusy: boolean;
  cancelLabel: string;
  onCancel: (task: TaskView) => void;
  onRetry: (task: TaskView) => void;
  retryLabel: string;
  task: TaskView;
}

interface SummaryEntry {
  label: string;
  text: string;
  tone: "error" | "warning" | "success";
}

const RESOURCE_POOL_LABELS: Record<string, string> = {
  sqlite_write: "数据库写入",
  disk_io: "磁盘扫描",
  network: "网络同步",
  agent_llm: "AI 推理",
};

function formatResourcePoolLabel(pool?: string | null): string | null {
  if (!pool) return null;
  const normalized = pool.toLowerCase();
  if (normalized === "unbounded") return null;
  return RESOURCE_POOL_LABELS[normalized] ?? pool;
}

function formatShortTaskId(id: string): string {
  const trimmed = id.trim();
  return trimmed.length <= 12 ? trimmed : trimmed.slice(0, 8);
}

function formatTimeRangeDuration(
  startedAt?: string | null,
  finishedAt?: string | null,
): string | null {
  if (!startedAt || !finishedAt) return null;
  const startMs = new Date(startedAt).getTime();
  const endMs = new Date(finishedAt).getTime();
  if (!Number.isFinite(startMs) || !Number.isFinite(endMs) || endMs < startMs) {
    return null;
  }
  return formatDuration(endMs - startMs);
}

function TaskShortIdChip({
  taskId,
  tenantId,
}: {
  taskId: string;
  tenantId?: string | null;
}) {
  const [copied, setCopied] = useState(false);
  const timerRef = useRef<number | null>(null);

  useEffect(() => {
    return () => {
      if (timerRef.current !== null) {
        window.clearTimeout(timerRef.current);
      }
    };
  }, []);

  const shortId = formatShortTaskId(taskId);

  const handleCopy = () => {
    if (
      typeof navigator === "undefined" ||
      typeof navigator.clipboard?.writeText !== "function"
    ) {
      return;
    }
    const writeResult = navigator.clipboard.writeText(taskId);
    if (writeResult && typeof writeResult.catch === "function") {
      void writeResult.catch(() => undefined);
    }
    setCopied(true);
    if (timerRef.current !== null) {
      window.clearTimeout(timerRef.current);
    }
    timerRef.current = window.setTimeout(() => {
      setCopied(false);
      timerRef.current = null;
    }, 1500);
  };

  const tooltipContent = (
    <div className="flex flex-col gap-0.5 text-caption">
      <span className="font-mono break-all text-on-surface">ID: {taskId}</span>
      {tenantId ? (
        <span className="text-on-surface-variant">租户: {tenantId}</span>
      ) : null}
      <span
        className={clsx(
          "text-code-xs",
          copied ? "text-status-create" : "text-on-surface-muted",
        )}
      >
        {copied ? "已复制完整 ID" : "点击复制完整 ID"}
      </span>
    </div>
  );

  return (
    <LazyTooltip align="start" content={tooltipContent} side="bottom">
      <Button
        aria-label={copied ? "已复制任务 ID" : `复制任务 ID ${taskId}`}
        className="h-5 shrink-0 gap-1 rounded-full border border-theme-control-border/70 bg-theme-control/40 px-2 font-mono text-[11px] font-normal text-on-surface-variant shadow-none transition-all duration-200 hover:-translate-y-px hover:bg-theme-control hover:text-on-surface active:translate-y-0"
        data-testid="task-detail-id-chip"
        onClick={handleCopy}
        size="sm"
        type="button"
        variant="ghost"
      >
        <span>#{shortId}</span>
        {copied ? (
          <Check className="size-2.5 text-status-create" />
        ) : (
          <Copy className="size-2.5 opacity-60" />
        )}
      </Button>
    </LazyTooltip>
  );
}

/**
 * 任务中心右栏固定顶部摘要卡：保持高度稳定、无内嵌横幅、无原生滚动条。
 */
export function TaskDetailSummaryHeader({
  actionBusy,
  cancelLabel,
  onCancel,
  onRetry,
  retryLabel,
  task,
}: TaskDetailSummaryHeaderProps) {
  const tenantId = task.tenantId ?? task.tenant_id;
  const resourcePool = task.resourcePool ?? task.resource_pool;
  const resourcePoolLabel = formatResourcePoolLabel(resourcePool);
  const startedAt = task.startedAt ?? task.started_at;
  const finishedAt = task.finishedAt ?? task.finished_at;
  const errorSummary = task.errorSummary ?? task.error_summary;
  const resultSummary = task.resultSummary ?? task.result_summary;
  const metrics = task.metrics ?? [];
  const stages = task.stages ?? [];
  const capabilities = task.capabilities ?? {
    cancellable: false,
    retryable: false,
  };

  const isTaskActive =
    task.state === "running" ||
    task.state === "pending" ||
    task.state === "cancelling";
  const isTaskFailed = task.state === "failed" || task.outcome === "failure";
  const isTaskPartialSuccess =
    !isTaskFailed && task.outcome === "partial_success";
  const isTaskCanceled =
    task.state === "canceled" || task.outcome === "canceled";

  const summaryEntries: SummaryEntry[] = [];
  if (isTaskFailed) {
    if (errorSummary) {
      summaryEntries.push({
        label: "异常信息",
        text: errorSummary,
        tone: "error",
      });
    }
  } else if (isTaskPartialSuccess) {
    if (errorSummary) {
      summaryEntries.push({
        label: "异常信息",
        text: errorSummary,
        tone: "warning",
      });
    }
    if (resultSummary && resultSummary !== errorSummary) {
      summaryEntries.push({
        label: "执行结果",
        text: resultSummary,
        tone: "success",
      });
    }
  } else {
    if (errorSummary) {
      summaryEntries.push({
        label: "异常信息",
        text: errorSummary,
        tone: "warning",
      });
    }
    if (resultSummary) {
      summaryEntries.push({
        label: "执行结果",
        text: resultSummary,
        tone: "success",
      });
    }
  }

  const inlineOutcomeSummary = isTaskActive
    ? null
    : isTaskFailed
      ? errorSummary || null
      : isTaskPartialSuccess
        ? resultSummary || errorSummary || null
        : resultSummary || errorSummary || null;

  const summaryTooltipContent =
    summaryEntries.length > 0 ? (
      <div className="flex flex-col gap-1.5 text-caption">
        {summaryEntries.map((entry) => (
          <div className="flex flex-col gap-0.5" key={entry.label}>
            <span
              className={clsx(
                "font-semibold",
                entry.tone === "error"
                  ? "text-status-remove"
                  : entry.tone === "warning"
                    ? "text-status-conflict"
                    : "text-status-create",
              )}
            >
              {entry.label}
            </span>
            <span className="whitespace-pre-wrap break-words text-on-surface">
              {entry.text}
            </span>
          </div>
        ))}
      </div>
    ) : null;

  const categoryLabel = task.category
    ? formatTaskCategoryLabel(task.category, task.kind)
    : "";
  const categoryTooltip =
    task.category && categoryLabel !== task.category
      ? `分类：${categoryLabel} (${task.category})`
      : `分类：${categoryLabel}`;

  const durationLabel = formatTimeRangeDuration(startedAt, finishedAt);
  const timeRangeLabel =
    startedAt && finishedAt
      ? `${formatTimeShort(startedAt)} – ${formatTimeShort(finishedAt)}`
      : formatTimeShort(startedAt ?? finishedAt);
  const timeTooltipContent =
    startedAt || finishedAt ? (
      <div className="flex flex-col gap-0.5 font-mono text-caption tabular-nums">
        {startedAt ? (
          <span>开始于：{new Date(startedAt).toLocaleString()}</span>
        ) : null}
        {finishedAt ? (
          <span>结束于：{new Date(finishedAt).toLocaleString()}</span>
        ) : null}
        {durationLabel ? (
          <span className="text-on-surface-variant">
            总耗时：{durationLabel}
          </span>
        ) : null}
      </div>
    ) : null;

  const totalStages = stages.length;
  const completedStages = stages.filter((s) => s.status === "succeeded").length;
  const percent =
    totalStages > 0
      ? Math.round((completedStages / totalStages) * 100)
      : task.state === "succeeded"
        ? 100
        : 0;
  const progressFillClass = isTaskPartialSuccess
    ? "bg-status-conflict"
    : task.state === "succeeded"
      ? "bg-status-create"
      : isTaskFailed
        ? "bg-status-remove"
        : isTaskCanceled
          ? "bg-outline/60"
          : "bg-primary";

  return (
    <div
      className="flex shrink-0 flex-col gap-3 rounded-2xl border border-theme-control-border bg-surface-elevated/60 p-5 backdrop-blur"
      data-testid="task-detail-summary-header"
    >
      <div className="flex items-start justify-between gap-4">
        <div className="flex min-w-0 flex-1 flex-col gap-1">
          <div className="flex min-w-0 items-center gap-2">
            <TaskKindIcon
              className="size-5 shrink-0 text-primary"
              kind={task.kind}
            />
            <TruncatedText
              as="h2"
              className="text-title-lg font-semibold text-on-surface"
            >
              {task.title}
            </TruncatedText>
            {summaryTooltipContent ? (
              <LazyTooltip
                align="start"
                content={summaryTooltipContent}
                side="bottom"
              >
                <TaskStateBadge
                  className="cursor-help focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary-strong/55"
                  outcome={task.outcome}
                  state={task.state}
                  tabIndex={0}
                />
              </LazyTooltip>
            ) : (
              <TaskStateBadge outcome={task.outcome} state={task.state} />
            )}
          </div>

          <div
            className="flex min-w-0 items-center gap-2 overflow-hidden whitespace-nowrap text-caption text-on-surface-variant"
            data-testid="task-detail-meta-row"
          >
            {task.category ? (
              <LazyTooltip content={categoryTooltip}>
                <span className="inline-flex h-5 max-w-[140px] shrink-0 items-center rounded-full bg-theme-control/50 px-2 font-mono text-[11px] text-primary">
                  <TruncatedText tooltip={false}>{categoryLabel}</TruncatedText>
                </span>
              </LazyTooltip>
            ) : null}

            {resourcePoolLabel ? (
              <LazyTooltip content={`资源域：${resourcePoolLabel}`}>
                <span className="inline-flex h-5 shrink-0 items-center rounded-full bg-theme-control/50 px-2 font-mono text-[11px] text-on-surface-variant">
                  {resourcePoolLabel}
                </span>
              </LazyTooltip>
            ) : null}

            {tenantId && tenantId !== "default" ? (
              <LazyTooltip content={`租户：${tenantId}`}>
                <span className="inline-flex h-5 shrink-0 items-center rounded-full border border-theme-control-border/60 bg-theme-control/30 px-2 text-[11px] font-medium text-on-surface">
                  {tenantId}
                </span>
              </LazyTooltip>
            ) : null}

            {timeTooltipContent ? (
              <LazyTooltip content={timeTooltipContent}>
                <span
                  className="inline-flex shrink-0 cursor-default items-center gap-1 rounded-full font-mono tabular-nums text-on-surface-variant focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary-strong/55"
                  data-testid="task-detail-time-range"
                  tabIndex={0}
                >
                  <Clock
                    aria-hidden="true"
                    className="size-3 shrink-0 text-on-surface-muted"
                  />
                  <span>{timeRangeLabel}</span>
                </span>
              </LazyTooltip>
            ) : null}

            <TaskShortIdChip taskId={task.id} tenantId={tenantId} />
          </div>
        </div>

        <div className="flex shrink-0 items-center gap-2">
          {capabilities.cancellable &&
          (task.state === "running" || task.state === "pending") ? (
            <Button
              disabled={actionBusy}
              onClick={() => onCancel(task)}
              size="sm"
              type="button"
              variant="destructive"
            >
              <Ban className="mr-1.5 size-3.5" />
              {cancelLabel}
            </Button>
          ) : null}

          {capabilities.retryable &&
          (task.state === "failed" || task.outcome === "failure") ? (
            <Button
              disabled={actionBusy}
              onClick={() => onRetry(task)}
              size="sm"
              type="button"
              variant="outline"
            >
              <RotateCcw className="mr-1.5 size-3.5" />
              {retryLabel}
            </Button>
          ) : null}
        </div>
      </div>

      {metrics.length > 0 || isTaskActive ? (
        <div
          className="ui-scrollbar-none flex h-7 flex-nowrap items-center gap-2 overflow-x-auto"
          data-testid="task-detail-metrics-strip"
        >
          {metrics.length > 0 ? (
            metrics.map((metric) => (
              <div
                className="flex h-full shrink-0 items-center gap-2 rounded-xl border border-theme-control-border/60 bg-theme-control/20 px-2.5"
                key={metric.code}
              >
                <span className="text-caption text-on-surface-variant">
                  {metric.code}
                </span>
                <span className="font-mono text-body-sm font-semibold tabular-nums text-on-surface">
                  {metric.value}
                </span>
              </div>
            ))
          ) : (
            <span className="text-code-xs italic text-on-surface-muted">
              等待阶段指标上报...
            </span>
          )}
        </div>
      ) : null}

      <div className="flex flex-col gap-1.5 border-t border-theme-control-border/40 pt-2">
        <div className="flex h-5 min-w-0 items-center justify-between gap-3 text-caption font-medium text-on-surface-variant">
          <div className="flex min-w-0 flex-1 items-center gap-2">
            <span className="shrink-0">执行进度</span>
            {inlineOutcomeSummary ? (
              <>
                <span
                  aria-hidden="true"
                  className="shrink-0 text-on-surface-muted"
                >
                  ·
                </span>
                <TruncatedText
                  className={clsx(
                    "min-w-0 flex-1 font-normal",
                    isTaskFailed
                      ? "text-status-remove"
                      : isTaskPartialSuccess
                        ? "text-status-conflict"
                        : "text-on-surface-variant",
                  )}
                  data-testid="task-detail-outcome-summary"
                  tooltip={
                    summaryEntries.length > 1
                      ? summaryTooltipContent
                      : undefined
                  }
                >
                  {inlineOutcomeSummary}
                </TruncatedText>
              </>
            ) : null}
          </div>
          <span className="shrink-0 font-mono tabular-nums">{percent}%</span>
        </div>
        <div className="h-2 w-full overflow-hidden rounded-full bg-theme-control/60">
          <div
            className={clsx(
              "h-full rounded-full transition-all duration-500",
              progressFillClass,
            )}
            data-testid="task-detail-progress-fill"
            style={{ width: `${percent}%` }}
          />
        </div>
      </div>
    </div>
  );
}
