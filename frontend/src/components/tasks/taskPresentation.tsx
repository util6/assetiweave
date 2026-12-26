import type { HTMLAttributes, ReactNode } from "react";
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
import clsx from "clsx";
import type { TaskState } from "../../types/taskCenter";

function normalizeTaskKindKey(kind?: string): string {
  return (kind ?? "").toLowerCase().replace(/[_-]/g, "");
}

const TASK_KIND_LABELS: Record<string, string> = {
  conversationsync: "全量会话同步",
  conversationcontentsearch: "搜索对话内容",
  conversationdatamaintenance: "会话数据维护",
  searchindexrebuild: "搜索索引重建",
  scriptinstall: "脚本安装",
  extensionlifecycle: "扩展生命周期",
  aiexecution: "AI 执行",
  agentmarketrefresh: "市场刷新",
  memory: "记忆生成",
  remoteskillacquire: "远程技能获取",
  scan: "数据源扫描",
  backup: "备份维护",
  batchmount: "批量挂载",
  gitsourcepull: "Git 技能源更新",
  modelpricingsync: "模型价格同步与重算",
  other: "后台任务",
};

export function formatTaskCategoryLabel(
  category?: string | null,
  kind?: string,
): string {
  if (!category && !kind) return "";
  const cat = (category ?? "").toLowerCase();
  if (cat === "conversation/session_sync") return "会话同步";
  if (cat === "conversation/web_sync") return "网页记录同步";
  if (cat === "conversation/sync") return "全量会话同步";
  if (cat === "conversation/search") return "搜索对话内容";
  if (cat === "conversation/pricing_sync") return "模型价格同步与重算";
  if (cat === "conversation/skill_backfill") return "回扫历史 Skill 调用";
  if (category) return category;
  const normalizedKind = normalizeTaskKindKey(kind);
  if (normalizedKind && TASK_KIND_LABELS[normalizedKind]) {
    return TASK_KIND_LABELS[normalizedKind];
  }
  return kind || "";
}

export function TaskStateBadge({
  className,
  outcome,
  state,
  ...rest
}: {
  state: TaskState;
  outcome?: string | null;
} & HTMLAttributes<HTMLSpanElement>) {
  let toneClasses: string;
  let content: ReactNode;

  if (state === "pending") {
    toneClasses =
      "border-theme-control-border bg-theme-control/40 font-medium text-on-surface-variant";
    content = (
      <>
        <Clock className="size-3" />
        排队中
      </>
    );
  } else if (state === "running" || state === "cancelling") {
    toneClasses = "border-primary/30 bg-primary/10 font-medium text-primary";
    content = (
      <>
        <Loader2 className="size-3 animate-spin" />
        {state === "cancelling" ? "取消中" : "运行中"}
      </>
    );
  } else if (outcome === "partial_success") {
    toneClasses =
      "border-status-conflict/30 bg-status-conflict/10 font-medium text-status-conflict";
    content = (
      <>
        <AlertTriangle className="size-3" />
        部分成功
      </>
    );
  } else if (state === "succeeded" || outcome === "success") {
    toneClasses =
      "border-status-create/30 bg-status-create/10 font-medium text-status-create";
    content = (
      <>
        <Check className="size-3" />
        成功
      </>
    );
  } else if (state === "canceled" || outcome === "canceled") {
    toneClasses =
      "border-theme-control-border bg-theme-control/40 text-on-surface-variant";
    content = (
      <>
        <Ban className="size-3" />
        已取消
      </>
    );
  } else {
    toneClasses =
      "border-status-remove/30 bg-status-remove/10 font-medium text-status-remove";
    content = (
      <>
        <AlertCircle className="size-3" />
        失败
      </>
    );
  }

  return (
    <span
      className={clsx(
        "inline-flex shrink-0 items-center gap-1 whitespace-nowrap rounded-full border px-2.5 py-0.5 text-caption",
        toneClasses,
        className,
      )}
      {...rest}
    >
      {content}
    </span>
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
