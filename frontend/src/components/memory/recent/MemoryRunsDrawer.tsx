import { useQuery, useQueryClient } from "@tanstack/react-query";
import clsx from "clsx";
import {
  AlertTriangle,
  History,
  RotateCcw,
  Square,
} from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { memoryKeys } from "../../../app/query/memoryQueries";
import {
  orchestrationKeys,
  orchestrationRunDetailQueryOptions,
  orchestrationRunsQueryOptions,
} from "../../../app/query/orchestrationQueries";
import type { Translator } from "../../../i18n/I18nProvider";
import {
  retryFailedMemoryCognitionRun,
  retryMemoryCognitionSession,
} from "../../../services/memory";
import { cancelOrchestrationRun } from "../../../services/orchestration";
import { notify } from "../../../store/notifications/notificationStore";
import type {
  CapabilityRunAttemptRecord,
  CapabilityRunDetail,
  CapabilityRunTaskRecord,
  OrchestrationRunStatus,
  OrchestrationRunTaskStatus,
} from "../../../types/orchestration";
import { formatErrorMessage } from "../../../utils/error";
import { SessionShortIdChip } from "../../conversations/SessionShortIdChip";
import { Badge } from "../../foundation/Badge";
import { DialogFrame } from "../../foundation/DialogFrame";
import { EmptyState } from "../../foundation/EmptyState";
import { Panel } from "../../foundation/Panel";
import { AppSkeleton } from "../../foundation/skeleton";
import { TruncatedText } from "../../foundation/TruncatedText";
import { Button } from "../../ui/button";
import { formatShortTime } from "./recentModel";

export interface MemoryRunsDrawerProps {
  onClose: () => void;
  onRetryStarted?: () => void;
  t: Translator;
}

interface SkippedSessionAuditItem {
  sessionId: string;
  shortId: string;
  title: string;
  reason: string;
}

function runStatusTone(
  status: OrchestrationRunStatus,
): "create" | "conflict" | "update" | "remove" | "neutral" {
  switch (status) {
    case "succeeded":
      return "create";
    case "failed":
      return "remove";
    case "running":
    case "queued":
      return "update";
    case "awaiting_gate":
      return "conflict";
    case "cancelled":
      return "neutral";
  }
}

function taskStatusTone(
  status: OrchestrationRunTaskStatus,
): "create" | "conflict" | "update" | "remove" | "neutral" {
  switch (status) {
    case "succeeded":
      return "create";
    case "failed":
      return "remove";
    case "running":
      return "update";
    case "skipped":
      return "conflict";
    case "pending":
    case "cancelled":
      return "neutral";
  }
}

function readNumber(
  obj: Record<string, unknown> | null | undefined,
  keys: string[],
): number {
  if (!obj) return 0;
  for (const key of keys) {
    const val = obj[key];
    if (typeof val === "number" && Number.isFinite(val)) {
      return val;
    }
  }
  return 0;
}

function readString(
  obj: Record<string, unknown> | null | undefined,
  key: string,
): string | null {
  const val = obj?.[key];
  return typeof val === "string" && val.trim() ? val.trim() : null;
}

function extractSkippedSessions(
  tasks: CapabilityRunTaskRecord[],
): SkippedSessionAuditItem[] {
  const items: SkippedSessionAuditItem[] = [];
  const seen = new Set<string>();
  for (const task of tasks) {
    const rawList =
      (Array.isArray(task.cursorJson?.skippedSessions)
        ? task.cursorJson?.skippedSessions
        : null) ??
      (Array.isArray(task.payloadJson?.skippedSessions)
        ? task.payloadJson?.skippedSessions
        : null) ??
      [];
    for (const raw of rawList) {
      if (!raw || typeof raw !== "object") continue;
      const rec = raw as Record<string, unknown>;
      const sessionId = readString(rec, "sessionId");
      if (!sessionId || seen.has(sessionId)) continue;
      seen.add(sessionId);
      items.push({
        sessionId,
        shortId: readString(rec, "shortId") ?? sessionId.slice(0, 8),
        title: readString(rec, "title") ?? sessionId,
        reason: readString(rec, "reason") ?? "",
      });
    }
  }
  return items;
}

function extractPresyncWarning(
  summaryJson: Record<string, unknown> | null | undefined,
): string | null {
  const presync = summaryJson?.presync;
  if (!presync || typeof presync !== "object") return null;
  return readString(presync as Record<string, unknown>, "warning");
}

function aggregateAttempts(attempts: CapabilityRunAttemptRecord[]) {
  let elapsedMs = 0;
  let totalTokens = 0;
  let inputTokens = 0;
  let outputTokens = 0;
  const models = new Set<string>();
  for (const attempt of attempts) {
    if (typeof attempt.elapsedMs === "number") {
      elapsedMs += attempt.elapsedMs;
    }
    if (attempt.modelId?.trim()) {
      models.add(attempt.modelId.trim());
    }
    const usage = attempt.usageJson;
    if (usage && typeof usage === "object") {
      const attIn = readNumber(usage, ["inputTokens", "input_tokens"]);
      const attOut = readNumber(usage, ["outputTokens", "output_tokens"]);
      const directTotal = readNumber(usage, ["totalTokens", "total_tokens"]);
      inputTokens += attIn;
      outputTokens += attOut;
      totalTokens += directTotal > 0 ? directTotal : attIn + attOut;
    }
  }
  return {
    elapsedMs,
    inputTokens,
    models: Array.from(models),
    outputTokens,
    totalTokens,
  };
}

function formatChannelLabel(raw: string | null, t: Translator): string {
  if (!raw) return "-";
  if (raw === "acp_cli" || raw === "channel_a" || raw === "controlled_acp") {
    return t("memory.recent.runs.channelAcp");
  }
  if (raw === "in_process" || raw === "channel_b" || raw === "in_process_cli") {
    return t("memory.recent.runs.channelInProcess");
  }
  return raw;
}

function formatElapsed(ms: number): string {
  if (ms <= 0) return "-";
  if (ms < 1000) return `${ms}ms`;
  return `${(ms / 1000).toFixed(1)}s`;
}

export function MemoryRunsDrawer({
  onClose,
  onRetryStarted,
  t,
}: MemoryRunsDrawerProps) {
  const queryClient = useQueryClient();
  const [selectedRunId, setSelectedRunId] = useState<string | null>(null);
  const [retryingRunId, setRetryingRunId] = useState<string | null>(null);
  const [rescuingSessionId, setRescuingSessionId] = useState<string | null>(
    null,
  );
  const [cancellingRunId, setCancellingRunId] = useState<string | null>(null);

  const runsQuery = useQuery(
    orchestrationRunsQueryOptions({
      capabilityId: "memory.cognition",
      limit: 20,
    }),
  );
  const runs = useMemo(() => runsQuery.data ?? [], [runsQuery.data]);

  useEffect(() => {
    if (!selectedRunId && runs.length > 0) {
      setSelectedRunId(runs[0].id);
    }
  }, [runs, selectedRunId]);

  const effectiveRunId = selectedRunId ?? runs[0]?.id ?? null;
  const detailQuery = useQuery({
    ...orchestrationRunDetailQueryOptions(effectiveRunId ?? ""),
    enabled: Boolean(effectiveRunId),
  });
  const detail: CapabilityRunDetail | null = detailQuery.data ?? null;

  const skippedSessions = useMemo(
    () => (detail ? extractSkippedSessions(detail.tasks) : []),
    [detail],
  );
  const attemptStats = useMemo(
    () => (detail ? aggregateAttempts(detail.attempts) : null),
    [detail],
  );
  const presyncWarning = useMemo(
    () => (detail ? extractPresyncWarning(detail.run.summaryJson) : null),
    [detail],
  );
  const fallbackReasons = useMemo(() => {
    if (!detail) return [];
    const reasons = new Set<string>();
    for (const task of detail.tasks) {
      const reason =
        readString(task.cursorJson, "channelFallbackReason") ??
        readString(task.payloadJson, "channelFallbackReason");
      if (reason) reasons.add(reason);
    }
    return Array.from(reasons);
  }, [detail]);
  const channelsUsed = useMemo(() => {
    if (!detail) return [];
    const set = new Set<string>();
    const summaryChannels = detail.run.summaryJson?.channelsUsed;
    if (Array.isArray(summaryChannels)) {
      for (const ch of summaryChannels) {
        if (typeof ch === "string" && ch.trim()) set.add(ch.trim());
      }
    }
    for (const task of detail.tasks) {
      const ch = readString(task.cursorJson, "actualChannel");
      if (ch) set.add(ch);
    }
    return Array.from(set);
  }, [detail]);

  const hasFailedBatches = Boolean(
    detail?.tasks.some((task) => task.status === "failed"),
  );
  const isSelectedRunActive =
    detail?.run.status === "running" || detail?.run.status === "queued";

  async function invalidateAfterAction() {
    await Promise.all([
      queryClient.invalidateQueries({ queryKey: orchestrationKeys.root() }),
      queryClient.invalidateQueries({ queryKey: memoryKeys.backlogPrefix() }),
      queryClient.invalidateQueries({ queryKey: memoryKeys.recentPrefix() }),
    ]);
    onRetryStarted?.();
  }

  async function handleRetryFailed(runId: string) {
    setRetryingRunId(runId);
    try {
      await retryFailedMemoryCognitionRun(runId);
      notify.success({
        messageKey: "memory.recent.runs.retryFailedSuccess",
        dedupeKey: `memory.runs.retry:${runId}`,
      });
      await invalidateAfterAction();
    } catch (error) {
      notify.error({
        messageKey: "memory.recent.actionError",
        messageParams: { message: formatErrorMessage(error) },
        dedupeKey: "memory.runs.retry-error",
      });
    } finally {
      setRetryingRunId(null);
    }
  }

  async function handleRescueSession(item: SkippedSessionAuditItem) {
    setRescuingSessionId(item.sessionId);
    try {
      await retryMemoryCognitionSession(item.sessionId);
      notify.success({
        messageKey: "memory.recent.runs.rescueSuccess",
        messageParams: { shortId: item.shortId },
        dedupeKey: `memory.runs.rescue:${item.sessionId}`,
      });
      await invalidateAfterAction();
    } catch (error) {
      notify.error({
        messageKey: "memory.recent.actionError",
        messageParams: { message: formatErrorMessage(error) },
        dedupeKey: "memory.runs.rescue-error",
      });
    } finally {
      setRescuingSessionId(null);
    }
  }

  async function handleCancelRun(runId: string) {
    setCancellingRunId(runId);
    try {
      await cancelOrchestrationRun(runId);
      notify.info({
        messageKey: "memory.recent.runs.cancelRunSuccess",
        dedupeKey: `memory.runs.cancel:${runId}`,
      });
      await invalidateAfterAction();
    } catch (error) {
      notify.error({
        messageKey: "memory.recent.actionError",
        messageParams: { message: formatErrorMessage(error) },
        dedupeKey: "memory.runs.cancel-error",
      });
    } finally {
      setCancellingRunId(null);
    }
  }

  return (
    <DialogFrame
      className="h-full max-h-[96vh] max-w-4xl"
      closeLabel={t("memory.recent.runs.close")}
      containerClassName="place-items-stretch justify-items-end p-0 sm:p-3"
      description={t("memory.recent.runs.description")}
      icon={<History size={18} />}
      onClose={onClose}
      size="2xl"
      title={t("memory.recent.runs.title")}
    >
      {runsQuery.isLoading ? (
        <AppSkeleton label={t("memory.recent.runs.loading")} layout="list" />
      ) : runs.length === 0 ? (
        <EmptyState
          description={t("memory.recent.runs.emptyDescription")}
          icon={<History size={20} />}
          title={t("memory.recent.runs.emptyTitle")}
        />
      ) : (
        <div
          className="grid min-h-[24rem] grid-cols-1 gap-4 md:grid-cols-[17rem_minmax(0,1fr)]"
          data-testid="memory-runs-drawer-body"
        >
          {/* Runs list */}
          <ul className="flex flex-col gap-2 border-theme-card-border/60 md:border-r md:pr-3">
            {runs.map((run) => {
              const selected = run.id === effectiveRunId;
              const batchesCount = readNumber(run.summaryJson, [
                "batchesPlanned",
                "batches",
              ]);
              const commitsCount = readNumber(run.summaryJson, [
                "commitsApplied",
              ]);
              return (
                <li key={run.id}>
                  <button
                    aria-pressed={selected}
                    className={clsx(
                      "flex w-full flex-col gap-1 rounded-xl border p-3 text-left transition-colors",
                      selected
                        ? "border-theme-nav-active-border/60 bg-theme-control-hover/80"
                        : "border-theme-card-border/60 bg-theme-card/60 hover:bg-theme-control/60",
                    )}
                    onClick={() => setSelectedRunId(run.id)}
                    type="button"
                  >
                    <div className="flex items-center justify-between gap-2">
                      <Badge tone={runStatusTone(run.status)}>
                        {t(`memory.recent.runs.status.${run.status}`)}
                      </Badge>
                      <span className="font-mono text-caption text-outline">
                        {t(`memory.recent.runs.trigger.${run.triggerKind}`)}
                      </span>
                    </div>
                    <div className="flex items-center justify-between gap-2 text-caption text-on-surface-muted">
                      <span>{formatShortTime(run.createdAt)}</span>
                      <span>
                        {batchesCount > 0 ? `${batchesCount} · ` : ""}
                        {t("memory.recent.runs.commitsCount", {
                          count: commitsCount,
                        })}
                      </span>
                    </div>
                  </button>
                </li>
              );
            })}
          </ul>

          {/* Selected run detail */}
          <div className="flex min-w-0 flex-col gap-4">
            {detailQuery.isLoading ? (
              <AppSkeleton
                label={t("memory.recent.runs.loading")}
                layout="list"
              />
            ) : !detail ? (
              <p className="text-body-sm text-on-surface-muted">
                {t("memory.recent.runs.noDetailSelected")}
              </p>
            ) : (
              <>
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div className="flex flex-wrap items-center gap-2">
                    <Badge tone={runStatusTone(detail.run.status)}>
                      {t(`memory.recent.runs.status.${detail.run.status}`)}
                    </Badge>
                    <span className="font-mono text-caption text-outline">
                      {detail.run.id}
                    </span>
                  </div>
                  <div className="flex flex-wrap items-center gap-2">
                    {isSelectedRunActive && (
                      <Button
                        disabled={cancellingRunId === detail.run.id}
                        onClick={() => void handleCancelRun(detail.run.id)}
                        size="sm"
                        type="button"
                        variant="outline"
                      >
                        <Square size={12} />
                        <span>{t("memory.recent.runs.cancelRun")}</span>
                      </Button>
                    )}
                    {hasFailedBatches && (
                      <Button
                        data-testid="retry-failed-run-btn"
                        disabled={retryingRunId === detail.run.id}
                        onClick={() => void handleRetryFailed(detail.run.id)}
                        size="sm"
                        type="button"
                        variant="outline"
                      >
                        <RotateCcw size={13} />
                        <span>
                          {t("memory.recent.runs.retryFailedBatches")}
                        </span>
                      </Button>
                    )}
                  </div>
                </div>

                {presyncWarning && (
                  <div className="flex items-start gap-2 rounded-xl border border-status-conflict/40 bg-status-conflict/10 px-3 py-2 text-caption text-on-surface">
                    <AlertTriangle
                      className="mt-0.5 shrink-0 text-status-conflict"
                      size={14}
                    />
                    <span>
                      <strong className="mr-1.5 font-semibold">
                        {t("memory.recent.runs.presyncWarning")}:
                      </strong>
                      {presyncWarning}
                    </span>
                  </div>
                )}

                <Panel
                  className="grid grid-cols-2 gap-3 sm:grid-cols-4"
                  padding="sm"
                  variant="inset"
                >
                  <div>
                    <p className="text-caption text-on-surface-muted">
                      {t("memory.recent.runs.model")}
                    </p>
                    <TruncatedText className="mt-0.5 font-mono text-caption font-medium text-on-surface">
                      {attemptStats?.models.join(", ") ||
                        detail.run.modelId ||
                        "-"}
                    </TruncatedText>
                  </div>
                  <div>
                    <p className="text-caption text-on-surface-muted">
                      {t("memory.recent.runs.channel")}
                    </p>
                    <p className="mt-0.5 text-caption font-medium text-on-surface">
                      {channelsUsed.length > 0
                        ? channelsUsed
                            .map((ch) => formatChannelLabel(ch, t))
                            .join(" / ")
                        : "-"}
                    </p>
                  </div>
                  <div>
                    <p className="text-caption text-on-surface-muted">
                      {t("memory.recent.runs.elapsed")}
                    </p>
                    <p className="mt-0.5 font-mono text-caption font-medium text-on-surface">
                      {formatElapsed(attemptStats?.elapsedMs ?? 0)}
                    </p>
                  </div>
                  <div>
                    <p className="text-caption text-on-surface-muted">
                      {t("memory.recent.runs.tokens")}
                    </p>
                    <p className="mt-0.5 font-mono text-caption font-medium text-on-surface">
                      {attemptStats && attemptStats.totalTokens > 0
                        ? `${attemptStats.totalTokens}`
                        : "-"}
                    </p>
                  </div>
                </Panel>

                {fallbackReasons.length > 0 && (
                  <p className="text-caption text-status-conflict">
                    {t("memory.recent.runs.channelFallback", {
                      reason: fallbackReasons.join("; "),
                    })}
                  </p>
                )}

                <section className="space-y-2">
                  <h3 className="text-body-sm font-semibold text-on-surface">
                    {t("memory.recent.runs.batchesTitle", {
                      count: detail.tasks.length,
                    })}
                  </h3>
                  <ul className="space-y-2">
                    {detail.tasks.map((task) => {
                      const slug =
                        readString(task.payloadJson, "projectSlug") ??
                        task.taskKey;
                      const steps = readNumber(task.cursorJson, ["stepsTaken"]);
                      const commits = readNumber(task.cursorJson, [
                        "commitsApplied",
                      ]);
                      return (
                        <li
                          className="rounded-xl border border-theme-card-border/60 bg-theme-card/70 px-3 py-2 text-caption"
                          key={task.id}
                        >
                          <div className="flex flex-wrap items-center justify-between gap-2">
                            <div className="flex items-center gap-2">
                              <Badge tone={taskStatusTone(task.status)}>
                                {t(
                                  `memory.recent.runs.taskStatus.${task.status}`,
                                )}
                              </Badge>
                              <span className="font-medium text-on-surface">
                                {slug}
                              </span>
                            </div>
                            <span className="font-mono text-outline">
                              {steps > 0
                                ? `${t("memory.recent.runs.stepsCount", { count: steps })} · `
                                : ""}
                              {t("memory.recent.runs.commitsCount", {
                                count: commits,
                              })}
                            </span>
                          </div>
                          {task.errorMessage && (
                            <p className="mt-1.5 text-status-remove">
                              {t("memory.recent.runs.errorLabel")}:{" "}
                              {task.errorMessage}
                            </p>
                          )}
                        </li>
                      );
                    })}
                  </ul>
                </section>

                <section className="space-y-2">
                  <h3 className="text-body-sm font-semibold text-on-surface">
                    {t("memory.recent.runs.skippedTitle", {
                      count: skippedSessions.length,
                    })}
                  </h3>
                  {skippedSessions.length === 0 ? (
                    <p className="text-caption text-on-surface-muted">
                      {t("memory.recent.runs.skippedEmpty")}
                    </p>
                  ) : (
                    <ul className="space-y-2">
                      {skippedSessions.map((item) => (
                        <li
                          className="flex flex-wrap items-center justify-between gap-2 rounded-xl border border-theme-card-border/60 bg-theme-card/70 px-3 py-2 text-caption"
                          key={item.sessionId}
                        >
                          <div className="min-w-0 flex-1 space-y-0.5">
                            <div className="flex items-center gap-2">
                              <SessionShortIdChip
                                sessionId={item.shortId}
                                size="sm"
                                t={t}
                              />
                              <TruncatedText className="min-w-0 flex-1 font-medium text-on-surface">
                                {item.title}
                              </TruncatedText>
                            </div>
                            {item.reason && (
                              <p className="text-on-surface-muted">
                                {item.reason}
                              </p>
                            )}
                          </div>
                          <Button
                            data-testid="rescue-skipped-session-btn"
                            disabled={rescuingSessionId === item.sessionId}
                            onClick={() => void handleRescueSession(item)}
                            size="sm"
                            type="button"
                            variant="outline"
                          >
                            <RotateCcw size={12} />
                            <span>{t("memory.recent.runs.rescueSession")}</span>
                          </Button>
                        </li>
                      ))}
                    </ul>
                  )}
                </section>
              </>
            )}
          </div>
        </div>
      )}
    </DialogFrame>
  );
}
