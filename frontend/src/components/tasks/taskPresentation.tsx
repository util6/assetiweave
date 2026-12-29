import {
  AlertCircle,
  AlertTriangle,
  Archive,
  Ban,
  Brain,
  Check,
  Clock,
  Layers,
  Loader2,
  MessageSquare,
  RefreshCw,
  Sparkles,
} from "lucide-react";
import { Badge } from "../foundation/Badge";
import { useI18n } from "../../i18n/I18nProvider";
import type { TranslationKey } from "../../i18n/types";
import type { StageStatus, TaskState } from "../../types/taskCenter";

function normalizeTaskKindKey(kind?: string): string {
  return (kind ?? "").toLowerCase().replace(/[_-]/g, "");
}

/** 分类友好名 i18n 键映射（历史实现为硬编码中文，现收敛到 i18n）。 */
const TASK_CATEGORY_LABEL_KEYS: Record<string, TranslationKey> = {
  "conversation/session_sync": "tasks.category.sessionSync",
  "conversation/web_sync": "tasks.category.webSync",
  "conversation/sync": "tasks.category.fullSync",
  "conversation/search": "tasks.category.contentSearch",
  "conversation/pricing_sync": "tasks.category.pricingSync",
  "conversation/skill_backfill": "tasks.category.skillBackfill",
};

const TASK_KIND_LABEL_KEYS: Record<string, TranslationKey> = {
  conversationsync: "tasks.kind.conversationSync",
  conversationcontentsearch: "tasks.kind.contentSearch",
  conversationdatamaintenance: "tasks.kind.dataMaintenance",
  searchindexrebuild: "tasks.kind.indexRebuild",
  scriptinstall: "tasks.kind.scriptInstall",
  extensionlifecycle: "tasks.kind.extensionLifecycle",
  aiexecution: "tasks.kind.aiExecution",
  agentmarketrefresh: "tasks.kind.marketRefresh",
  memory: "tasks.kind.memory",
  remoteskillacquire: "tasks.kind.remoteSkillAcquire",
  scan: "tasks.kind.scan",
  backup: "tasks.kind.backup",
  batchmount: "tasks.kind.batchMount",
  gitsourcepull: "tasks.kind.gitSourcePull",
  modelpricingsync: "tasks.kind.modelPricingSync",
  other: "tasks.kind.other",
};

const RESOURCE_POOL_LABEL_KEYS: Record<string, TranslationKey> = {
  sqlite_write: "tasks.pool.sqliteWrite",
  disk_io: "tasks.pool.diskIo",
  network: "tasks.pool.network",
  agent_llm: "tasks.pool.agentLlm",
};

export type TaskLabelTranslator = (key: TranslationKey) => string;

/**
 * 分类友好名。`translate` 缺省时只返回原始值（供无 i18n 上下文使用）。
 */
export function formatTaskCategoryLabel(
  category?: string | null,
  kind?: string,
  translate?: TaskLabelTranslator,
): string {
  if (!category && !kind) return "";
  const cat = (category ?? "").toLowerCase();
  const categoryKey = TASK_CATEGORY_LABEL_KEYS[cat];
  if (categoryKey && translate) return translate(categoryKey);
  if (category) return category;
  const normalizedKind = normalizeTaskKindKey(kind);
  const kindKey = TASK_KIND_LABEL_KEYS[normalizedKind];
  if (kindKey && translate) return translate(kindKey);
  return kind || "";
}

/** 资源域展示名；`unbounded` 与空值返回 null（不展示）。 */
export function formatResourcePoolLabel(
  pool?: string | null,
  translate?: TaskLabelTranslator,
): string | null {
  if (!pool) return null;
  const normalized = pool.toLowerCase();
  if (normalized === "unbounded") return null;
  const key = RESOURCE_POOL_LABEL_KEYS[normalized];
  if (key && translate) return translate(key);
  return pool;
}

export function TaskStateBadge({
  outcome,
  state,
}: {
  state: TaskState;
  outcome?: string | null;
}) {
  const { t } = useI18n();

  if (state === "pending") {
    return (
      <Badge tone="neutral">
        <Clock className="mr-1 size-3" />
        {t("tasks.badge.pending")}
      </Badge>
    );
  }
  if (state === "running" || state === "cancelling") {
    return (
      <Badge tone="primary">
        <Loader2 className="mr-1 size-3 animate-spin" />
        {state === "cancelling"
          ? t("tasks.badge.cancelling")
          : t("tasks.badge.running")}
      </Badge>
    );
  }
  if (outcome === "partial_success") {
    return (
      <Badge tone="conflict">
        <AlertTriangle className="mr-1 size-3" />
        {t("tasks.badge.partialSuccess")}
      </Badge>
    );
  }
  if (state === "succeeded" || outcome === "success") {
    return (
      <Badge tone="create">
        <Check className="mr-1 size-3" />
        {t("tasks.badge.succeeded")}
      </Badge>
    );
  }
  if (state === "canceled" || outcome === "canceled") {
    return (
      <Badge tone="neutral">
        <Ban className="mr-1 size-3" />
        {t("tasks.badge.canceled")}
      </Badge>
    );
  }
  return (
    <Badge tone="remove">
      <AlertCircle className="mr-1 size-3" />
      {t("tasks.badge.failed")}
    </Badge>
  );
}

/** 阶段 / 泳道状态徽章：完整映射全部 7 种 StageStatus，供泳道卡与检查器共用。 */
export function StageStatusBadge({ status }: { status: StageStatus }) {
  const { t } = useI18n();

  switch (status) {
    case "running":
      return <Badge tone="primary">{t("tasks.badge.running")}</Badge>;
    case "succeeded":
      return <Badge tone="create">{t("tasks.badge.stageSucceeded")}</Badge>;
    case "failed":
      return <Badge tone="remove">{t("tasks.badge.failed")}</Badge>;
    case "partial_success":
      return <Badge tone="conflict">{t("tasks.badge.partialSuccess")}</Badge>;
    case "canceled":
      return <Badge tone="neutral">{t("tasks.badge.canceled")}</Badge>;
    case "skipped":
      return <Badge tone="neutral">{t("tasks.badge.skipped")}</Badge>;
    case "pending":
    default:
      return <Badge tone="neutral">{t("tasks.badge.stageWaiting")}</Badge>;
  }
}

export type ProgressFillTone = "primary" | "create" | "conflict" | "remove";

const PROGRESS_FILL_TONE_CLASS: Record<ProgressFillTone, string> = {
  primary: "bg-primary",
  create: "bg-status-create",
  conflict: "bg-status-conflict",
  remove: "bg-status-remove",
};

/** 进度条填充：null 为不确定态动画，数值夹紧到 [0, 100]。 */
export function ProgressFill({
  percent,
  tone = "primary",
}: {
  percent: number | null;
  tone?: ProgressFillTone;
}) {
  if (percent === null) {
    return (
      <div
        className="ui-indeterminate-bar h-full w-2/5 rounded-full bg-primary/80"
        data-indeterminate="true"
      />
    );
  }
  return (
    <div
      className={`h-full rounded-full transition-all duration-300 ${PROGRESS_FILL_TONE_CLASS[tone]}`}
      style={{ width: `${Math.min(100, Math.max(0, percent))}%` }}
    />
  );
}

export function TaskKindIcon({
  kind,
  className = "size-3.5",
}: {
  kind: string;
  className?: string;
}) {
  switch (normalizeTaskKindKey(kind)) {
    case "conversationsync":
    case "conversationdatamaintenance":
      return <MessageSquare className={className} />;
    case "memory":
      return <Brain className={className} />;
    case "backup":
      return <Archive className={className} />;
    case "scan":
    case "searchindexrebuild":
    case "gitsourcepull":
    case "modelpricingsync":
    case "agentmarketrefresh":
      return <RefreshCw className={className} />;
    case "aiexecution":
    case "remoteskillacquire":
      return <Sparkles className={className} />;
    default:
      return <Layers className={className} />;
  }
}

export function formatDuration(ms: number): string {
  if (ms < 1000) return `${ms}ms`;
  const secs = (ms / 1000).toFixed(1);
  return `${secs}s`;
}

export function formatTimeShort(dateStr?: string | null): string {
  if (!dateStr) return "-";
  try {
    const d = new Date(dateStr);
    return `${d.getHours().toString().padStart(2, "0")}:${d.getMinutes().toString().padStart(2, "0")}:${d.getSeconds().toString().padStart(2, "0")}`;
  } catch {
    return dateStr;
  }
}

/** 进度百分比：total 未知返回 null（不确定态），total ≤ 0 返回 0。 */
export function calculateProgressPercent(
  progress?: {
    current?: number | null;
    total?: number | null;
  } | null,
): number | null {
  const total = progress?.total;
  if (total == null) return null;
  if (total <= 0) return 0;
  const current = progress?.current ?? 0;
  return Math.round((current / total) * 100);
}

/** 起止时间区间总耗时；任一缺失或非法返回 null。 */
export function formatTimeRangeDuration(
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

export function formatShortTaskId(id: string): string {
  const trimmed = id.trim();
  return trimmed.length <= 12 ? trimmed : trimmed.slice(0, 8);
}
