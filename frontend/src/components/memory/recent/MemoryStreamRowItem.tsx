import clsx from "clsx";
import {
  Calendar,
  ChevronDown,
  ChevronRight,
  FolderOpen,
  GitBranch,
  History,
  Layers,
  Loader2,
} from "lucide-react";
import { memo } from "react";
import type { Translator } from "../../../i18n/I18nProvider";
import type {
  MemoryNavigationTarget,
  MemoryNodeStatus,
  RecentTreeNodeView,
} from "../../../types/memory";
import { abbreviateHomePath } from "../../../utils/path";
import { Badge } from "../../foundation/Badge";
import { Panel } from "../../foundation/Panel";
import { TruncatedText } from "../../foundation/TruncatedText";
import { Button } from "../../ui/button";
import { MemoryNodeCard } from "./MemoryNodeCard";
import type { MemoryStreamRow } from "./memoryStreamProjection";

export interface MemoryStreamRowItemProps {
  onNavigateSession?: (target: MemoryNavigationTarget) => void;
  onStatusChange?: (
    node: RecentTreeNodeView,
    nextStatus: MemoryNodeStatus,
    projectKey: string,
  ) => void;
  onToggleProjectHistory?: (projectKey: string) => void;
  onToggleTopicCollapse?: (topicKey: string) => void;
  row: MemoryStreamRow;
  showProjectHistoryAction?: boolean;
  t: Translator;
  updatingNodeId?: string | null;
}

export function estimateMemoryStreamRowSize(row: MemoryStreamRow): number {
  switch (row.kind) {
    case "project-header":
      return 68;
    case "project-history-banner":
      return 48;
    case "topic-header":
      return row.topic.description?.trim() ? 66 : 44;
    case "date-header":
      return 44;
    case "date-project-header":
      return 34;
    case "project-node":
    case "date-node": {
      const hasParent = Boolean(row.node.parentId || row.node.parentSummary);
      const longSummaryBonus = row.node.summary.length > 140 ? 24 : 0;
      const isUnexplored = row.node.status === "unexplored";
      let extraBlockHeight = 0;
      if (isUnexplored) {
        if (row.node.context?.trim()) extraBlockHeight += 28;
        if (row.node.todo?.whyPending?.trim()) extraBlockHeight += 28;
        if (row.node.todo?.nextStep?.trim()) extraBlockHeight += 28;
        if (extraBlockHeight > 0) extraBlockHeight += 18;
      } else {
        if (row.node.statusReason?.trim()) extraBlockHeight += 22;
        if (row.node.detail?.trim()) extraBlockHeight += 24;
        if (row.node.resolvedBySessionId?.trim()) extraBlockHeight += 22;
        if (extraBlockHeight > 0) extraBlockHeight += 12;
      }
      return (hasParent ? 168 : 138) + longSummaryBonus + extraBlockHeight;
    }
  }
}

export function MemoryStreamRowSkeleton({ row }: { row?: MemoryStreamRow }) {
  if (
    row &&
    (row.kind === "project-header" ||
      row.kind === "project-history-banner" ||
      row.kind === "topic-header" ||
      row.kind === "date-header" ||
      row.kind === "date-project-header")
  ) {
    const heightClass =
      row.kind === "project-header"
        ? "h-16"
        : row.kind === "date-project-header"
          ? "h-8"
          : "h-11";
    return (
      <div
        aria-hidden="true"
        className={clsx(
          "animate-pulse rounded-2xl border border-theme-card-border/55 bg-theme-card-header/45",
          heightClass,
        )}
      />
    );
  }

  return (
    <div
      aria-hidden="true"
      className={clsx(
        row?.kind === "project-node" &&
          row.depth > 0 &&
          row.depth <= 4 &&
          "ml-3 border-l-2 border-theme-card-border/60 pl-4",
      )}
    >
      <div className="h-[136px] animate-pulse rounded-2xl border border-theme-card-border/60 bg-theme-card/65 p-4" />
    </div>
  );
}

export const MemoryStreamRowItem = memo(function MemoryStreamRowItem({
  onNavigateSession,
  onStatusChange,
  onToggleProjectHistory,
  onToggleTopicCollapse,
  row,
  showProjectHistoryAction = false,
  t,
  updatingNodeId,
}: MemoryStreamRowItemProps) {
  switch (row.kind) {
    case "project-header":
      return (
        <header
          className="flex flex-wrap items-center justify-between gap-3 rounded-2xl border border-theme-card-border/65 bg-theme-card-header/45 px-4 py-3"
          data-project-slug={row.project.projectKey}
        >
          <div className="flex min-w-0 flex-1 items-center gap-2.5">
            <span className="grid size-8 shrink-0 place-items-center rounded-xl border border-theme-control-border/70 bg-theme-control/75 text-primary">
              <FolderOpen size={15} />
            </span>
            <div className="min-w-0">
              <div className="flex flex-wrap items-center gap-2">
                <TruncatedText
                  as="h3"
                  className="text-title-sm font-semibold text-on-surface"
                >
                  {row.project.projectTitle}
                </TruncatedText>
                <Badge tone="neutral">
                  {row.topicCount} {t("memory.recent.topics")}
                </Badge>
                <Badge tone="neutral">
                  {t("memory.recent.nodeCountBadge", { count: row.totalNodes })}
                </Badge>
                {row.unexploredCount > 0 && (
                  <Badge tone="conflict">
                    {t("memory.recent.unexploredCountBadge", {
                      count: row.unexploredCount,
                    })}
                  </Badge>
                )}
                {row.watermarkCount != null && (
                  <span className="rounded-full border border-theme-control-border/70 bg-theme-control/60 px-2.5 py-0.5 font-mono text-caption text-on-surface-muted">
                    {t("memory.recent.watermarkSessions", {
                      count: row.watermarkCount,
                    })}
                  </span>
                )}
              </div>
              {row.project.projectPath && (
                <TruncatedText
                  as="p"
                  className="mt-0.5 font-mono text-caption text-outline"
                >
                  {abbreviateHomePath(row.project.projectPath)}
                </TruncatedText>
              )}
            </div>
          </div>

          {showProjectHistoryAction && onToggleProjectHistory && (
            <Button
              aria-expanded={row.expandedHistory}
              disabled={row.loadingHistory}
              onClick={() => onToggleProjectHistory(row.project.projectKey)}
              size="sm"
              type="button"
              variant={row.expandedHistory ? "secondary" : "outline"}
            >
              {row.loadingHistory ? (
                <Loader2 className="animate-spin" size={14} />
              ) : (
                <History size={14} />
              )}
              <span>
                {row.loadingHistory
                  ? t("memory.recent.projectHistoryLoading")
                  : row.expandedHistory
                    ? t("memory.recent.projectHistoryHide")
                    : t("memory.recent.projectHistoryShow")}
              </span>
            </Button>
          )}
        </header>
      );

    case "project-history-banner":
      return (
        <Panel padding="sm" variant="inset">
          <p className="text-caption text-on-surface-variant">
            {row.loadingHistory
              ? t("memory.recent.projectHistoryLoading")
              : row.hasFullState
                ? t("memory.recent.projectHistoryBanner", {
                    watermark: row.watermarkCount ?? 0,
                  })
                : t("memory.recent.projectHistoryEmpty")}
          </p>
        </Panel>
      );

    case "topic-header": {
      const topicDescription = row.topic.description?.trim();
      return (
        <div
          className="flex flex-col gap-1 border-b border-dashed border-theme-card-border/55 pb-2"
          data-topic-id={row.topic.topicId}
        >
          <div className="flex flex-wrap items-center justify-between gap-2">
            <Button
              aria-expanded={!row.collapsed}
              className="h-auto min-w-0 justify-start gap-2 rounded-xl px-2 py-1 text-left"
              onClick={() => onToggleTopicCollapse?.(row.topicKey)}
              size="sm"
              type="button"
              variant="ghost"
            >
              <span className="text-outline">
                {row.collapsed ? (
                  <ChevronRight size={15} />
                ) : (
                  <ChevronDown size={15} />
                )}
              </span>
              <Layers className="shrink-0 text-primary" size={14} />
              <TruncatedText
                as="h4"
                className="text-body-sm font-semibold text-on-surface"
              >
                {row.topic.topic}
              </TruncatedText>
            </Button>

            <div className="flex items-center gap-1.5">
              {row.unexploredCount > 0 && (
                <Badge tone="conflict">
                  <GitBranch className="mr-1" size={11} />
                  {t("memory.recent.unexploredCountBadge", {
                    count: row.unexploredCount,
                  })}
                </Badge>
              )}
              <span className="font-mono text-caption text-outline">
                {t("memory.recent.nodeCountBadge", {
                  count: row.topic.nodes.length,
                })}
              </span>
            </div>
          </div>
          {topicDescription && (
            <TruncatedText
              as="p"
              className="pl-7 text-caption text-on-surface-muted"
            >
              {topicDescription}
            </TruncatedText>
          )}
        </div>
      );
    }

    case "project-node":
      return (
        <div
          className={clsx(
            row.depth > 0 &&
              row.depth <= 4 &&
              "ml-3 border-l-2 border-theme-card-border/60 pl-4",
          )}
          data-depth={row.depth}
        >
          <MemoryNodeCard
            highlightUnexplored
            lastSyncAction={row.lastSyncAction}
            node={row.node}
            nodeLookup={row.nodeLookup}
            onNavigateSession={onNavigateSession}
            onStatusChange={
              onStatusChange
                ? (targetNode, nextStatus) =>
                    onStatusChange(targetNode, nextStatus, row.projectKey)
                : undefined
            }
            projectPath={row.projectPath}
            projectTitle={row.projectTitle}
            showParentContext
            t={t}
            topicName={row.topicName}
            updating={updatingNodeId === row.node.id}
          />
        </div>
      );

    case "date-header":
      return (
        <header
          className="flex flex-wrap items-center justify-between gap-2 border-b border-dashed border-theme-card-border/60 pb-2 pt-1"
          data-date-key={row.dateKey}
        >
          <div className="flex items-center gap-2">
            <span className="grid size-7 shrink-0 place-items-center rounded-xl border border-theme-control-border/70 bg-theme-control/70 text-primary">
              <Calendar size={14} />
            </span>
            <div className="flex items-baseline gap-2">
              {row.relativeLabel && (
                <span className="text-caption font-semibold uppercase tracking-wide text-primary">
                  {row.relativeLabel}
                </span>
              )}
              <h3 className="text-title-sm font-semibold text-on-surface">
                {row.dateTitle}
              </h3>
            </div>
          </div>
          <Badge tone="neutral">
            {t("memory.recent.nodeCountBadge", { count: row.totalNodes })}
          </Badge>
        </header>
      );

    case "date-project-header":
      return (
        <div className="flex items-center justify-between gap-2 px-1">
          <div className="flex min-w-0 items-center gap-2">
            <FolderOpen className="shrink-0 text-primary" size={14} />
            <TruncatedText
              as="h4"
              className="text-body-sm font-semibold text-on-surface-variant"
            >
              {row.projectTitle}
            </TruncatedText>
          </div>
          <span className="font-mono text-caption text-outline">
            {t("memory.recent.nodeCountBadge", { count: row.entryCount })}
          </span>
        </div>
      );

    case "date-node":
      return (
        <MemoryNodeCard
          compactTime
          contextLabel={row.topicName}
          highlightUnexplored
          lastSyncAction={row.lastSyncAction}
          node={row.node}
          nodeLookup={row.nodeLookup}
          onNavigateSession={onNavigateSession}
          onStatusChange={
            onStatusChange
              ? (targetNode, nextStatus) =>
                  onStatusChange(targetNode, nextStatus, row.projectKey)
              : undefined
          }
          projectPath={row.projectPath}
          projectTitle={row.projectTitle}
          showParentContext
          t={t}
          topicName={row.topicName}
          updating={updatingNodeId === row.node.id}
        />
      );
  }
});
