import { useState } from "react";
import {
  AlertCircle,
  Ban,
  Check,
  ChevronDown,
  Clock,
  Copy,
  RotateCcw,
} from "lucide-react";
import clsx from "clsx";
import { TruncatedText } from "../foundation/TruncatedText";
import { Badge } from "../foundation/Badge";
import { Button } from "../ui/button";
import { LazyTooltip } from "../ui/tooltip";
import { useI18n } from "../../i18n/I18nProvider";
import { isActiveTaskState, type TaskView } from "../../types/taskCenter";
import {
  ProgressFill,
  TaskKindIcon,
  TaskStateBadge,
  calculateProgressPercent,
  formatResourcePoolLabel,
  formatShortTaskId,
  formatTaskCategoryLabel,
  formatTimeRangeDuration,
  formatTimeShort,
} from "./taskPresentation";
import type { TaskTopology } from "./taskTopology";
import { useCopyToClipboard } from "./useCopyToClipboard";
import { useElementWidth } from "./useElementWidth";

export interface TaskCenterSummaryProps {
  actionBusy: boolean;
  onCancel: (task: TaskView) => void;
  onOpenFailures: () => void;
  onRetry: (task: TaskView) => void;
  task: TaskView;
  topology: TaskTopology;
}

/** 窄宽隐藏阈值（px）：低于该宽度时按优先级逐级隐藏次要信息。 */
const HIDE_METRICS_BELOW = 520;
const HIDE_SHORT_ID_BELOW = 420;
const HIDE_POOL_BELOW = 340;
const HIDE_STARTED_BELOW = 260;

/**
 * 紧凑摘要条：取代旧 `TaskDetailSummaryHeader`，压缩顶部固定区高度。
 *
 * - 进度用任务级 progress + 分支完成数，不再用「完成阶段数 / 总阶段数」；
 * - 元数据行可折叠，窄宽按 指标 → 短 ID → 资源域 → 开始时间 优先级隐藏；
 * - 任务级异常显示内联诊断条并提供异常汇总入口；
 * - 取消 / 重试在右侧，actionBusy 时互斥。
 */
export function TaskCenterSummary({
  actionBusy,
  onCancel,
  onOpenFailures,
  onRetry,
  task,
  topology,
}: TaskCenterSummaryProps) {
  const { t } = useI18n();
  const { copied, copy } = useCopyToClipboard();
  const { ref, width } = useElementWidth<HTMLDivElement>();
  const [metaExpanded, setMetaExpanded] = useState(true);

  const resourcePool = task.resourcePool ?? task.resource_pool;
  const resourcePoolLabel = formatResourcePoolLabel(resourcePool, (key) =>
    t(key),
  );
  const startedAt = task.startedAt ?? task.started_at;
  const finishedAt = task.finishedAt ?? task.finished_at;
  const errorSummary = task.errorSummary ?? task.error_summary;
  const resultSummary = task.resultSummary ?? task.result_summary;
  const metrics = task.metrics ?? [];
  const failures = task.failures ?? [];
  const capabilities = task.capabilities ?? {
    cancellable: false,
    retryable: false,
    clearable: false,
  };

  const isTaskActive = isActiveTaskState(task.state);
  const isTaskFailed = task.state === "failed" || task.outcome === "failure";
  const isTaskPartialSuccess =
    !isTaskFailed && task.outcome === "partial_success";

  const percent = calculateProgressPercent(task.progress);

  // 失败时屏蔽「执行结果」，避免与异常信息冲突。
  const inlineOutcome = isTaskActive
    ? null
    : isTaskFailed
      ? errorSummary || null
      : isTaskPartialSuccess
        ? resultSummary || errorSummary || null
        : resultSummary || errorSummary || null;

  const categoryLabel = task.category
    ? formatTaskCategoryLabel(task.category, task.kind, (key) => t(key))
    : "";
  const durationLabel = formatTimeRangeDuration(startedAt, finishedAt);
  const timeRangeLabel =
    startedAt && finishedAt
      ? `${formatTimeShort(startedAt)} – ${formatTimeShort(finishedAt)}`
      : formatTimeShort(startedAt ?? finishedAt);

  const measured = width ?? Number.POSITIVE_INFINITY;
  const showMetrics = measured >= HIDE_METRICS_BELOW;
  const showShortId = measured >= HIDE_SHORT_ID_BELOW;
  const showPool = measured >= HIDE_POOL_BELOW;
  const showStarted = measured >= HIDE_STARTED_BELOW;

  const idCopied = copied === task.id;
  const shortId = formatShortTaskId(task.id);

  const timeTooltip =
    startedAt || finishedAt ? (
      <div className="flex flex-col gap-0.5 font-mono text-caption tabular-nums">
        {startedAt ? (
          <span>
            {t("tasks.detail.startedAt", {
              time: new Date(startedAt).toLocaleString(),
            })}
          </span>
        ) : null}
        {finishedAt ? (
          <span>
            {t("tasks.detail.finishedAt", {
              time: new Date(finishedAt).toLocaleString(),
            })}
          </span>
        ) : null}
        {durationLabel ? (
          <span className="text-on-surface-variant">
            {t("tasks.detail.totalDuration", { duration: durationLabel })}
          </span>
        ) : null}
      </div>
    ) : null;

  return (
    <div
      className="flex shrink-0 flex-col gap-2 rounded-2xl border border-theme-control-border bg-theme-card/80 px-4 py-3"
      data-testid="task-detail-summary"
      ref={ref}
    >
      {/* 标题行：图标 + 标题 + 状态徽章 + 动作 */}
      <div className="flex items-start justify-between gap-3">
        <div className="flex min-w-0 flex-1 items-center gap-2">
          <TaskKindIcon
            className="size-4 shrink-0 text-primary"
            kind={task.kind}
          />
          <TruncatedText
            as="h2"
            className="text-body-md font-semibold text-on-surface"
          >
            {task.title}
          </TruncatedText>
          <TaskStateBadge outcome={task.outcome} state={task.state} />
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
              {t("tasks.action.cancel")}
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
              {t("tasks.action.retry")}
            </Button>
          ) : null}
        </div>
      </div>

      {/* 元数据行：可折叠 + 窄宽按优先级隐藏 */}
      <div className="flex items-center gap-2">
        <Button
          aria-expanded={metaExpanded}
          aria-label={t("tasks.detail.toggleMeta")}
          className="size-6 shrink-0 p-0"
          onClick={() => setMetaExpanded((prev) => !prev)}
          size="icon-sm"
          type="button"
          variant="ghost"
        >
          <ChevronDown
            className={clsx(
              "size-3.5 transition-transform duration-200",
              !metaExpanded && "-rotate-90",
            )}
          />
        </Button>

        {metaExpanded ? (
          <div
            className="flex min-w-0 flex-1 items-center gap-2 overflow-hidden whitespace-nowrap text-caption text-on-surface-variant"
            data-testid="task-detail-meta-row"
          >
            {categoryLabel ? (
              <LazyTooltip
                content={t("tasks.detail.category", {
                  category: categoryLabel,
                })}
              >
                <Badge
                  className="shrink-0 font-mono text-code-xs"
                  tone="primary"
                >
                  <TruncatedText tooltip={false}>{categoryLabel}</TruncatedText>
                </Badge>
              </LazyTooltip>
            ) : null}

            {showPool && resourcePoolLabel ? (
              <LazyTooltip
                content={t("tasks.detail.resourcePool", {
                  pool: resourcePoolLabel,
                })}
              >
                <Badge
                  className="shrink-0 font-mono text-code-xs"
                  tone="neutral"
                >
                  {resourcePoolLabel}
                </Badge>
              </LazyTooltip>
            ) : null}

            {showStarted && timeTooltip ? (
              <LazyTooltip content={timeTooltip}>
                <span
                  className="inline-flex shrink-0 cursor-default items-center gap-1 rounded-full font-mono tabular-nums text-on-surface-variant"
                  data-testid="task-detail-time-range"
                  tabIndex={0}
                >
                  <Clock aria-hidden="true" className="size-3 shrink-0" />
                  <span>{timeRangeLabel}</span>
                </span>
              </LazyTooltip>
            ) : null}

            {showShortId ? (
              <LazyTooltip
                align="start"
                content={
                  <div className="flex flex-col gap-0.5 text-caption">
                    <span className="break-all font-mono text-on-surface">
                      ID: {task.id}
                    </span>
                    <span
                      className={clsx(
                        "text-code-xs",
                        idCopied
                          ? "text-status-create"
                          : "text-on-surface-variant",
                      )}
                    >
                      {idCopied
                        ? t("tasks.detail.copiedIdHint")
                        : t("tasks.detail.copyIdHint")}
                    </span>
                  </div>
                }
                side="bottom"
              >
                <Button
                  aria-label={
                    idCopied
                      ? t("tasks.detail.copiedId")
                      : t("tasks.detail.copyId", { id: task.id })
                  }
                  className="h-5 shrink-0 gap-1 rounded-full border border-theme-control-border/70 bg-theme-control/40 px-2 font-mono text-code-xs font-normal text-on-surface-variant shadow-none"
                  data-testid="task-detail-id-chip"
                  onClick={() => copy(task.id)}
                  size="sm"
                  type="button"
                  variant="ghost"
                >
                  <span>#{shortId}</span>
                  {idCopied ? (
                    <Check className="size-2.5 text-status-create" />
                  ) : (
                    <Copy className="size-2.5 opacity-60" />
                  )}
                </Button>
              </LazyTooltip>
            ) : null}
          </div>
        ) : null}
      </div>

      {/* 指标条：窄宽优先隐藏 */}
      {showMetrics && (metrics.length > 0 || isTaskActive) ? (
        <div
          className="ui-scrollbar-none flex h-6 flex-nowrap items-center gap-2 overflow-x-auto"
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
            <span className="text-code-xs italic text-on-surface-variant">
              {t("tasks.detail.metricsPending")}
            </span>
          )}
        </div>
      ) : null}

      {/* 任务级内联诊断条 */}
      {(Boolean(errorSummary) && !isTaskActive) || failures.length > 0 ? (
        <div
          className={clsx(
            "flex items-start gap-2 rounded-xl border px-2.5 py-1.5",
            isTaskFailed
              ? "border-status-remove/40 bg-status-remove/10"
              : "border-status-conflict/40 bg-status-conflict/10",
          )}
          data-testid="task-detail-diagnostics"
        >
          <AlertCircle
            className={clsx(
              "mt-0.5 size-3.5 shrink-0",
              isTaskFailed ? "text-status-remove" : "text-status-conflict",
            )}
          />
          <div className="flex min-w-0 flex-1 flex-col gap-0.5">
            <span
              className={clsx(
                "text-code-xs font-semibold",
                isTaskFailed ? "text-status-remove" : "text-status-conflict",
              )}
            >
              {t("tasks.detail.errorLabel")}
            </span>
            <TruncatedText
              className="font-mono text-caption text-on-surface-variant"
              lines={2}
            >
              {errorSummary || failures[0]?.message || ""}
            </TruncatedText>
          </div>
          {failures.length > 0 ? (
            <Button
              className="h-6 shrink-0 px-2 text-caption"
              data-testid="task-detail-open-failures"
              onClick={onOpenFailures}
              size="sm"
              type="button"
              variant="ghost"
            >
              {t("tasks.detail.openFailures", { count: failures.length })}
            </Button>
          ) : null}
        </div>
      ) : null}

      {/* 进度：任务级 progress + 分支完成数 */}
      <div className="flex flex-col gap-1 border-t border-theme-control-border/40 pt-2">
        <div className="flex h-4 min-w-0 items-center justify-between gap-3 text-caption font-medium text-on-surface-variant">
          <div className="flex min-w-0 flex-1 items-center gap-2">
            <span className="shrink-0">{t("tasks.detail.progress")}</span>
            {inlineOutcome ? (
              <>
                <span aria-hidden="true" className="shrink-0">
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
                >
                  {inlineOutcome}
                </TruncatedText>
              </>
            ) : null}
          </div>
          <div className="flex shrink-0 items-center gap-2 font-mono tabular-nums">
            {topology.branchCount > 0 ? (
              <span data-testid="task-detail-branches">
                {t("tasks.detail.branches", {
                  done: topology.completedBranchCount,
                  total: topology.branchCount,
                })}
              </span>
            ) : null}
            <span>
              {percent === null
                ? t("tasks.detail.indeterminate")
                : `${percent}%`}
            </span>
          </div>
        </div>
        <div
          className="h-1.5 w-full overflow-hidden rounded-full bg-theme-control/60"
          data-testid="task-detail-progress-track"
        >
          <ProgressFill percent={percent} />
        </div>
      </div>
    </div>
  );
}
