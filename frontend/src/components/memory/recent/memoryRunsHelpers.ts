import type { Translator } from "../../../i18n/I18nProvider";
import type {
  CapabilityRunAttemptRecord,
  CapabilityRunTaskRecord,
  OrchestrationRunStatus,
  OrchestrationRunTaskStatus,
} from "../../../types/orchestration";

export interface SkippedSessionAuditItem {
  sessionId: string;
  shortId: string;
  title: string;
  reason: string;
}

export function runStatusTone(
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

export function taskStatusTone(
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

export function readNumber(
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

export function readString(
  obj: Record<string, unknown> | null | undefined,
  key: string,
): string | null {
  const val = obj?.[key];
  return typeof val === "string" && val.trim() ? val.trim() : null;
}

export function extractSkippedSessions(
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

export function extractPresyncWarning(
  summaryJson: Record<string, unknown> | null | undefined,
): string | null {
  const presync = summaryJson?.presync;
  if (!presync || typeof presync !== "object") return null;
  return readString(presync as Record<string, unknown>, "warning");
}

export function aggregateAttempts(attempts: CapabilityRunAttemptRecord[]) {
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

export function formatChannelLabel(raw: string | null, t: Translator): string {
  if (!raw) return "-";
  if (
    raw === "controlled_acp_sandbox" ||
    raw === "acp_cli" ||
    raw === "channel_a" ||
    raw === "controlled_acp"
  ) {
    return t("memory.recent.runs.channelAcp");
  }
  if (
    raw === "in_process_proxy_fallback" ||
    raw === "in_process" ||
    raw === "channel_b" ||
    raw === "in_process_cli"
  ) {
    return t("memory.recent.runs.channelInProcess");
  }
  return raw;
}

export function formatElapsed(ms: number): string {
  if (ms <= 0) return "-";
  if (ms < 1000) return `${ms}ms`;
  return `${(ms / 1000).toFixed(1)}s`;
}
