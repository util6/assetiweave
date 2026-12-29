import { useEffect } from "react";
import {
  Activity,
  AlertCircle,
  Check,
  Copy,
  Minus,
  Sparkles,
  X,
} from "lucide-react";
import clsx from "clsx";
import { TruncatedText } from "../foundation/TruncatedText";
import { Badge } from "../foundation/Badge";
import { Button } from "../ui/button";
import { useI18n } from "../../i18n/I18nProvider";
import { abbreviateHomePath } from "../../utils/path";
import type { AgentSessionRef } from "../../types/agentSession";
import type { TaskFailureView, TaskStageView } from "../../types/taskCenter";
import {
  StageStatusBadge,
  calculateProgressPercent,
  formatDuration,
} from "./taskPresentation";
import { StageSteps, hasRenderableSteps } from "./TaskCenterStageSteps";
import { useCopyToClipboard } from "./useCopyToClipboard";

export interface TaskCenterInspectorProps {
  /** 分支内阶段（保持声明顺序）。 */
  stages: TaskStageView[];
  /** 检查器标题。 */
  laneLabel: string;
  /** 是否处于异常汇总视图（允许展示任务级异常与全部失败项）。 */
  isFailuresView?: boolean;
  onClose: () => void;
  /** 「查看执行现场」联动；无 sessionRef 的阶段不显示按钮。 */
  onViewSession: (sessionRef: AgentSessionRef) => void;
  taskErrorSummary?: string | null;
  taskFailures?: TaskFailureView[];
}

function InspectorSection({
  children,
  title,
}: {
  children: React.ReactNode;
  title: string;
}) {
  return (
    <section className="flex flex-col gap-2">
      <h3 className="text-caption font-semibold text-on-surface-variant">
        {title}
      </h3>
      {children}
    </section>
  );
}

interface CombinedFailureEntry {
  failure: TaskFailureView;
  sourceId: string;
}

function dedupeFailures(
  stages: TaskStageView[],
  taskFailures: TaskFailureView[],
): CombinedFailureEntry[] {
  const seen = new Set<string>();
  const result: CombinedFailureEntry[] = [];
  const push = (failure: TaskFailureView, sourceId: string) => {
    const key = [
      failure.code,
      failure.stage,
      failure.identity ?? "",
      failure.path ?? "",
      failure.message,
      failure.timestamp,
    ].join("\0");
    if (seen.has(key)) return;
    seen.add(key);
    result.push({ failure, sourceId });
  };
  for (const failure of taskFailures) {
    push(failure, failure.stage || "task");
  }
  for (const stage of stages) {
    for (const failure of stage.failures ?? []) {
      push(failure, stage.id);
    }
  }
  return result;
}

/**
 * 覆盖式检查器：自建面板（不使用 DialogFrame），捕获阶段 Esc 关闭（避免误关外层 Radix Dialog），
 * 不锁定背景滚动，覆盖在详情区之上因此不推移兄弟泳道。
 *
 * 分区顺序：状态与动作 → 异常明细 → 活跃 Workers → 阶段指标 → 跳过项分组 → 步骤历史。
 */
export function TaskCenterInspector({
  isFailuresView = false,
  laneLabel,
  onClose,
  onViewSession,
  stages,
  taskErrorSummary,
  taskFailures = [],
}: TaskCenterInspectorProps) {
  const { t } = useI18n();
  const { copied, copy } = useCopyToClipboard();

  useEffect(() => {
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        event.stopImmediatePropagation();
        onClose();
      }
    };
    window.addEventListener("keydown", handleKeyDown, { capture: true });
    return () =>
      window.removeEventListener("keydown", handleKeyDown, { capture: true });
  }, [onClose]);

  const combinedFailures = dedupeFailures(stages, taskFailures);
  const hasFailedStage = stages.some((stage) => stage.status === "failed");
  const hasRunningStage = stages.some((stage) => stage.status === "running");

  const allActivities = stages.flatMap(
    (stage) => stage.currentActivities ?? stage.current_activities ?? [],
  );
  const allMetrics = stages.flatMap((stage) => stage.metrics ?? []);
  const allSkipped = stages.flatMap((stage) => stage.skipped ?? []);

  const seenSessionStageIds = new Set<string>();
  const sessionEntries: {
    stage: TaskStageView;
    sessionRef: AgentSessionRef;
  }[] = [];
  for (const stage of stages) {
    const ref = stage.agentSessionRef ?? stage.agent_session_ref;
    if (!ref?.value || seenSessionStageIds.has(stage.id)) continue;
    seenSessionStageIds.add(stage.id);
    sessionEntries.push({ stage, sessionRef: ref });
  }

  const showFailuresSection =
    combinedFailures.length > 0 ||
    hasFailedStage ||
    Boolean(taskErrorSummary && isFailuresView);
  const showWorkersSection = allActivities.length > 0 || hasRunningStage;
  const showStepsSection = stages.some(hasRenderableSteps);
  const showStageHeadings = stages.length > 1;

  return (
    <div
      aria-label={t("tasks.inspector.title")}
      className="absolute inset-y-0 right-0 z-10 flex w-full max-w-md flex-col overflow-hidden rounded-2xl border border-theme-control-border bg-theme-card shadow-xl backdrop-blur-xl"
      data-testid="task-inspector"
      role="dialog"
    >
      <div className="flex shrink-0 items-center justify-between gap-2 border-b border-theme-control-border px-4 py-3">
        <TruncatedText className="text-body-sm font-semibold text-on-surface">
          {laneLabel}
        </TruncatedText>
        <Button
          aria-label={t("tasks.inspector.close")}
          className="size-7 shrink-0 p-0"
          data-testid="task-inspector-close"
          onClick={onClose}
          size="icon-sm"
          type="button"
          variant="ghost"
        >
          <X className="size-4" />
        </Button>
      </div>

      <div className="flex min-h-0 flex-1 flex-col gap-4 overflow-y-auto p-4">
        {/* 1. 状态与动作 */}
        {stages.length > 0 || sessionEntries.length > 0 ? (
          <InspectorSection title={t("tasks.inspector.statusAndActions")}>
            <div className="flex flex-col gap-2">
              {stages.map((stage) => {
                const percent = calculateProgressPercent(stage.progress);
                const durationMs = stage.durationMs ?? stage.duration_ms;
                const showProgress =
                  stage.progress != null || stage.status === "running";
                return (
                  <div
                    className="flex flex-col gap-1 rounded-xl border border-theme-control-border/60 bg-theme-control/15 px-2.5 py-2"
                    key={stage.id}
                  >
                    <div className="flex min-w-0 items-center justify-between gap-2">
                      <TruncatedText className="text-body-sm font-medium text-on-surface">
                        {stage.name}
                      </TruncatedText>
                      <StageStatusBadge status={stage.status} />
                    </div>
                    {showProgress || durationMs ? (
                      <div className="flex items-center justify-between gap-2 font-mono text-code-xs tabular-nums text-on-surface-variant">
                        {showProgress ? (
                          <span>
                            {percent === null
                              ? t("tasks.detail.indeterminate")
                              : `${stage.progress?.current ?? 0} / ${stage.progress?.total}`}
                          </span>
                        ) : (
                          <span />
                        )}
                        {durationMs ? (
                          <span>{formatDuration(durationMs)}</span>
                        ) : null}
                      </div>
                    ) : null}
                    {stage.progress?.note ? (
                      <TruncatedText
                        className="text-code-xs text-on-surface-variant"
                        data-testid={`stage-note-${stage.id}`}
                      >
                        {stage.progress.note}
                      </TruncatedText>
                    ) : null}
                  </div>
                );
              })}

              {sessionEntries.length > 0 ? (
                <div className="flex flex-wrap gap-2">
                  {sessionEntries.map(({ stage, sessionRef }) => (
                    <Button
                      className="h-7 w-fit gap-1 px-2.5 text-caption font-medium"
                      data-testid={`task-stage-view-session-${stage.id}`}
                      key={stage.id}
                      onClick={() => onViewSession(sessionRef)}
                      size="sm"
                      type="button"
                      variant="secondary"
                    >
                      <Sparkles className="size-3 text-primary" />
                      {sessionEntries.length > 1
                        ? `${t("tasks.inspector.viewSession")} · ${stage.name}`
                        : t("tasks.inspector.viewSession")}
                    </Button>
                  ))}
                </div>
              ) : null}
            </div>
          </InspectorSection>
        ) : null}

        {/* 2. 异常明细 */}
        {showFailuresSection ? (
          <InspectorSection title={t("tasks.inspector.failures")}>
            <div className="flex flex-col gap-2">
              {combinedFailures.map(({ failure, sourceId }, idx) => {
                const target = failure.path ?? failure.identity ?? "";
                const tone = failure.retryable ? "conflict" : "remove";
                return (
                  <div
                    className={clsx(
                      "flex flex-col gap-1.5 rounded-xl border p-2.5",
                      failure.retryable
                        ? "border-status-conflict/30 bg-status-conflict/10"
                        : "border-status-remove/30 bg-status-remove/10",
                    )}
                    key={`${failure.code}-${sourceId}-${idx}`}
                  >
                    <div className="flex flex-wrap items-center justify-between gap-2">
                      <div className="flex items-center gap-1.5">
                        <Badge className="font-mono text-code-xs" tone={tone}>
                          {failure.code}
                        </Badge>
                        <Badge tone={tone}>
                          {failure.retryable
                            ? t("tasks.inspector.retryable")
                            : t("tasks.inspector.fatal")}
                        </Badge>
                      </div>
                      {failure.timestamp ? (
                        <span className="font-mono text-code-xs tabular-nums text-on-surface-variant">
                          {new Date(failure.timestamp).toLocaleTimeString()}
                        </span>
                      ) : null}
                    </div>

                    <p className="whitespace-pre-wrap break-all font-mono text-body-sm leading-relaxed text-on-surface-variant">
                      {failure.message}
                    </p>

                    {target ? (
                      <div className="flex items-center justify-between gap-2 rounded-xl bg-theme-control/20 px-2.5 py-1">
                        <TruncatedText className="min-w-0 flex-1 font-mono text-code-xs text-on-surface-variant">
                          {failure.path
                            ? abbreviateHomePath(failure.path)
                            : failure.identity}
                        </TruncatedText>
                        <Button
                          aria-label={t("tasks.inspector.copyIdentity")}
                          className="size-6 shrink-0 p-0"
                          onClick={() => copy(target)}
                          size="icon-sm"
                          type="button"
                          variant="ghost"
                        >
                          {copied === target ? (
                            <Check className="size-3 text-status-create" />
                          ) : (
                            <Copy className="size-3" />
                          )}
                        </Button>
                      </div>
                    ) : null}
                  </div>
                );
              })}

              {combinedFailures.length === 0 ? (
                <div className="flex flex-col gap-1.5 rounded-xl border border-status-remove/30 bg-status-remove/10 p-2.5">
                  <div className="flex items-center gap-2 font-medium text-status-remove">
                    <AlertCircle className="size-4 shrink-0" />
                    <span>{t("tasks.inspector.stageFailed")}</span>
                  </div>
                  {taskErrorSummary ? (
                    <p className="whitespace-pre-wrap break-all font-mono text-caption leading-relaxed text-on-surface-variant">
                      {taskErrorSummary}
                    </p>
                  ) : null}
                </div>
              ) : null}
            </div>
          </InspectorSection>
        ) : null}

        {/* 3. 活跃 Workers */}
        {showWorkersSection ? (
          <InspectorSection title={t("tasks.inspector.workers")}>
            <div className="flex flex-col gap-2">
              <span className="flex items-center gap-1.5 text-code-xs text-on-surface-variant">
                <Activity className="size-3.5 animate-pulse text-primary" />
                {t("tasks.inspector.dagActive")}
              </span>
              {allActivities.length === 0 ? (
                <p
                  className="rounded-xl border border-theme-control-border/40 bg-surface-low/40 p-3 text-center text-caption text-on-surface-variant"
                  data-testid="task-inspector-workers-empty"
                >
                  {t("tasks.inspector.workersEmpty")}
                </p>
              ) : (
                <div className="grid grid-cols-1 gap-2">
                  {allActivities.map((act, idx) => {
                    const workerId =
                      act.workerId ?? act.worker_id ?? `worker-${idx}`;
                    const path =
                      act.path ?? act.displayPath ?? act.display_path ?? null;
                    return (
                      <div
                        className="flex flex-col gap-1 rounded-xl border border-primary/25 bg-surface-low/80 p-2.5 text-caption"
                        key={workerId}
                      >
                        <div className="flex items-center justify-between gap-1.5">
                          <TruncatedText className="font-mono text-code-xs font-semibold text-primary">
                            [{workerId}]
                          </TruncatedText>
                          {act.current != null && act.total != null ? (
                            <span className="shrink-0 font-mono text-code-xs tabular-nums text-on-surface-variant">
                              {act.current} / {act.total}
                            </span>
                          ) : null}
                        </div>
                        <TruncatedText className="text-body-xs font-medium text-on-surface">
                          {act.operation}
                        </TruncatedText>
                        {path ? (
                          <div
                            className="flex items-center justify-between gap-1 rounded-xl bg-theme-control/25 px-2"
                            data-testid={`stage-activity-path-slot-${workerId}`}
                          >
                            <TruncatedText className="min-w-0 flex-1 font-mono text-code-xs text-on-surface-variant">
                              {abbreviateHomePath(path)}
                            </TruncatedText>
                            <Button
                              aria-label={t("tasks.inspector.copyPath")}
                              className="size-5 shrink-0 p-0"
                              onClick={() => copy(path)}
                              size="icon-sm"
                              type="button"
                              variant="ghost"
                            >
                              {copied === path ? (
                                <Check className="size-2.5 text-status-create" />
                              ) : (
                                <Copy className="size-2.5" />
                              )}
                            </Button>
                          </div>
                        ) : null}
                      </div>
                    );
                  })}
                </div>
              )}
            </div>
          </InspectorSection>
        ) : null}

        {/* 4. 阶段指标 */}
        {allMetrics.length > 0 ? (
          <InspectorSection title={t("tasks.inspector.metrics")}>
            <div className="flex flex-wrap gap-2">
              {allMetrics.map((metric, idx) => (
                <Badge key={`${metric.code}-${idx}`} tone="neutral">
                  <span>{metric.code}:</span>
                  <strong className="ml-1 tabular-nums text-on-surface">
                    {metric.value}
                  </strong>
                </Badge>
              ))}
            </div>
          </InspectorSection>
        ) : null}

        {/* 5. 跳过项分组 */}
        {allSkipped.length > 0 ? (
          <InspectorSection title={t("tasks.inspector.skipped")}>
            <div className="flex flex-col gap-1.5">
              {allSkipped.map((group, idx) => {
                const reasonCode =
                  group.reasonCode ?? group.reason_code ?? "skipped";
                const samples = group.samples ?? [];
                return (
                  <div
                    className="flex flex-col gap-1 rounded-xl border border-theme-control-border/40 bg-theme-control/15 px-2.5 py-2"
                    key={`${reasonCode}-${idx}`}
                  >
                    <div className="flex items-center justify-between gap-2">
                      <Badge className="font-mono text-code-xs" tone="neutral">
                        <Minus className="mr-1 size-3" />
                        {reasonCode}
                      </Badge>
                      <Badge className="font-mono tabular-nums" tone="neutral">
                        {t("tasks.inspector.skippedCount", {
                          count: group.count,
                        })}
                      </Badge>
                    </div>
                    {samples.length > 0 ? (
                      <p className="break-all font-mono text-code-xs text-on-surface-variant">
                        {t("tasks.inspector.skippedSamples", {
                          samples: samples.join(", "),
                        })}
                      </p>
                    ) : null}
                  </div>
                );
              })}
            </div>
          </InspectorSection>
        ) : null}

        {/* 6. 步骤历史 */}
        {showStepsSection ? (
          <InspectorSection title={t("tasks.inspector.steps")}>
            <div className="flex flex-col gap-3">
              {stages.map((stage) => (
                <StageSteps
                  key={stage.id}
                  showStageHeading={showStageHeadings}
                  stage={stage}
                />
              ))}
            </div>
          </InspectorSection>
        ) : null}
      </div>
    </div>
  );
}
