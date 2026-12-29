import clsx from "clsx";
import {
  ArrowUpRight,
  Check,
  ChevronDown,
  ChevronRight,
  Copy,
  CornerDownRight,
  ExternalLink,
  EyeOff,
  GitBranch,
  RotateCcw,
  Sparkles,
} from "lucide-react";
import type { Translator } from "../../../i18n/I18nProvider";
import { notify } from "../../../store/notifications/notificationStore";
import { useMemoryUiStore } from "../../../store/ui/memoryUiStore";
import type {
  LastSyncNodeAction,
  MemoryNavigationTarget,
  MemoryNodeStatus,
  RecentTreeNodeView,
} from "../../../types/memory";
import { resolveAppDisplayName } from "../../../config/appIdentity";
import { AppBrandBadge } from "../../apps/AppBrandBadge";
import { APP_SHORTCUT_ICON_FRAME_CLASS } from "../../apps/AppShortcutIcon";
import { SessionShortIdChip } from "../../conversations/SessionShortIdChip";
import { Badge } from "../../foundation/Badge";
import { TruncatedText } from "../../foundation/TruncatedText";
import { Button } from "../../ui/button";
import { LazyTooltip } from "../../ui/tooltip";
import {
  buildNodeNavigationTarget,
  buildParentNavigationTarget,
  formatClockTime,
  formatParentAnchorLabel,
  formatShortTime,
  getKindBadgeTone,
  getStatusBadgeTone,
  parseNodeAnchor,
  resolveNodeParentSummary,
} from "./recentModel";
import { buildNodeResumePrompt } from "./resumePrompt";

export interface MemoryNodeCardProps {
  compactTime?: boolean;
  contextLabel?: string | null;
  highlightUnexplored?: boolean;
  lastSyncAction?: LastSyncNodeAction | null;
  node: RecentTreeNodeView;
  nodeLookup?: Map<string, RecentTreeNodeView>;
  onNavigateSession?: (target: MemoryNavigationTarget) => void;
  onStatusChange?: (
    node: RecentTreeNodeView,
    nextStatus: MemoryNodeStatus,
  ) => void;
  projectPath?: string | null;
  projectTitle?: string | null;
  showParentContext?: boolean;
  t: Translator;
  topicName?: string | null;
  updating?: boolean;
}

function statusDotClass(status: MemoryNodeStatus): string {
  switch (status) {
    case "unexplored":
      return "bg-status-conflict";
    case "completed":
      return "bg-status-create";
    case "continued":
      return "bg-status-update";
    case "dismissed":
      return "bg-outline/60";
  }
}

export function MemoryNodeCard({
  compactTime = false,
  contextLabel,
  highlightUnexplored = false,
  lastSyncAction = null,
  node,
  nodeLookup,
  onNavigateSession,
  onStatusChange,
  projectPath = null,
  projectTitle = null,
  showParentContext = true,
  t,
  topicName = null,
  updating = false,
}: MemoryNodeCardProps) {
  const detailExpanded = useMemoryUiStore((state) =>
    state.expandedDetailNodeIds.includes(node.id),
  );
  const toggleExpandedDetailNodeId = useMemoryUiStore(
    (state) => state.toggleExpandedDetailNodeId,
  );
  const parsedAnchor = parseNodeAnchor(node.id);
  const parsedParentAnchor = node.parentId
    ? parseNodeAnchor(node.parentId)
    : null;
  const parentNodeFromLookup =
    node.parentId && nodeLookup ? nodeLookup.get(node.parentId) : undefined;
  const navTarget = buildNodeNavigationTarget(node);
  const parentNavTarget = buildParentNavigationTarget(node, nodeLookup);
  const parentAnchorLabel = formatParentAnchorLabel(node.parentId);
  const parentSessionIdForChip =
    parentNodeFromLookup?.sourceSessionId?.trim() ||
    parsedParentAnchor?.shortId ||
    "";
  const parentTurnLabel =
    parentNodeFromLookup?.turnIndex != null
      ? `T${parentNodeFromLookup.turnIndex}`
      : parsedParentAnchor
        ? parsedParentAnchor.subIndex !== undefined
          ? `T${parsedParentAnchor.turnNumber}.${parsedParentAnchor.subIndex}`
          : `T${parsedParentAnchor.turnNumber}`
        : null;
  const resolvedParentSummary = resolveNodeParentSummary(node, nodeLookup);

  const sessionIdForChip =
    node.sourceSessionId?.trim() || parsedAnchor?.shortId || "";
  const timeText = compactTime
    ? formatClockTime(node.recordedAt)
    : formatShortTime(node.recordedAt);
  const isUnavailable = node.sessionAvailable === false;
  const isUnexplored = node.status === "unexplored";
  const isCompleted = node.status === "completed";
  const isDismissed = node.status === "dismissed";
  const isResolved = isCompleted || isDismissed;
  const locale = t("memory.recent.today") === "今天" ? "zh" : "en";

  const trimmedContext = node.context?.trim() || null;
  const trimmedWhyPending = node.todo?.whyPending?.trim() || null;
  const trimmedNextStep = node.todo?.nextStep?.trim() || null;
  const showResumeBlock =
    isUnexplored &&
    Boolean(trimmedContext || trimmedWhyPending || trimmedNextStep);

  const trimmedDetail = node.detail?.trim() || null;
  const trimmedStatusReason = node.statusReason?.trim() || null;
  const trimmedResolvedBySessionId = node.resolvedBySessionId?.trim() || null;
  const showResolvedMeta =
    isResolved &&
    Boolean(
      trimmedStatusReason || trimmedDetail || trimmedResolvedBySessionId,
    );
  const isDetailCollapsible = Boolean(
    trimmedDetail && trimmedDetail.length > 220,
  );

  async function handleCopyResumePrompt() {
    const prompt = buildNodeResumePrompt({
      locale,
      node,
      projectPath,
      projectTitle,
      topicName,
    });
    try {
      if (!navigator.clipboard?.writeText) {
        throw new Error("Clipboard unavailable");
      }
      await navigator.clipboard.writeText(prompt);
      notify.success({
        messageKey: "memory.recent.resumePromptCopied",
        dedupeKey: `memory.recent.resume-copied:${node.id}`,
      });
    } catch {
      notify.error({
        messageKey: "memory.recent.resumePromptCopyFailed",
        dedupeKey: `memory.recent.resume-copy-error:${node.id}`,
      });
    }
  }

  const agentDisplayName = resolveAppDisplayName(node.sourceAgent);
  const hasAgent = Boolean(node.sourceAgent?.trim());

  const showParentPill =
    Boolean(node.parentId) ||
    (showParentContext && Boolean(resolvedParentSummary));

  const jumpButtonLabel = t("memory.recent.jumpToTurn", {
    turn: navTarget?.turn_index ?? navTarget?.turn_id ?? "?",
  });
  const jumpButtonTooltip = isUnavailable
    ? t("memory.recent.sessionUnavailableHint")
    : (node.sessionTitle ?? navTarget?.session_id ?? jumpButtonLabel);

  return (
    <article
      className={clsx(
        "group relative flex items-start gap-3.5 rounded-2xl border p-3.5 sm:p-4 transition-[transform,border-color,background-color,box-shadow] duration-200",
        highlightUnexplored && isUnexplored
          ? "border-status-conflict/40 bg-[linear-gradient(145deg,rgb(var(--theme-card-bg)/0.92),rgb(var(--theme-card-header)/0.8))]"
          : "border-theme-card-border/75 bg-theme-card/82 hover:border-theme-nav-active-border/55 hover:bg-theme-card/95",
        "hover:-translate-y-px active:translate-y-0",
        isDismissed && "opacity-70",
      )}
      data-node-id={node.id}
      data-node-status={node.status}
    >
      {/* Left Anchor Column: Real AssetIWeave Agent Squircle Icon + Status Indicator Dot */}
      <LazyTooltip
        content={agentDisplayName || t(`memory.recent.status.${node.status}`)}
      >
        <div
          aria-label={
            agentDisplayName || t(`memory.recent.status.${node.status}`)
          }
          className="relative mt-0.5 shrink-0"
        >
          {hasAgent ? (
            <AppBrandBadge
              appKind={node.sourceAgent}
              className="size-10 text-body-sm font-bold shadow-[var(--theme-shadow-control-inset)]"
              displayName={agentDisplayName}
              iconClassName="size-5"
            />
          ) : (
            <span
              className={clsx(
                APP_SHORTCUT_ICON_FRAME_CLASS,
                "size-10 border-theme-control-border/75 bg-theme-control/75 text-on-surface-variant",
              )}
            >
              <GitBranch size={17} />
            </span>
          )}
          <span
            aria-hidden="true"
            className={clsx(
              "absolute -bottom-0.5 -right-0.5 size-3 rounded-full border-2 border-theme-card",
              statusDotClass(node.status),
            )}
          />
        </div>
      </LazyTooltip>

      {/* Right Content Stage (A+B): Top Metadata & Actions -> Dominant Content Stage -> Slim Parent Row */}
      <div className="flex min-w-0 flex-1 flex-col gap-2.5">
        {/* Top Row: Status + Agent + Source Session + Short ID (Left, never wrap chips) | Time + Compact Actions (Right) */}
        <div className="flex min-w-0 flex-nowrap items-center justify-between gap-2 text-caption text-outline">
          <div className="flex min-w-0 flex-1 flex-nowrap items-center gap-1.5 overflow-hidden">
            <Badge
              className="shrink-0 whitespace-nowrap"
              tone={getStatusBadgeTone(node.status)}
            >
              {t(`memory.recent.status.${node.status}`)}
            </Badge>

            {node.kind && (
              <Badge
                className="shrink-0 whitespace-nowrap"
                data-testid="node-kind-badge"
                emphasis="subtle"
                tone={getKindBadgeTone(node.kind)}
              >
                {t(`memory.recent.kind.${node.kind}`)}
              </Badge>
            )}

            {lastSyncAction && (
              <Badge
                className="shrink-0 whitespace-nowrap"
                data-testid="last-sync-badge"
                tone={lastSyncAction === "created" ? "create" : "update"}
              >
                <Sparkles className="mr-1" size={11} />
                {lastSyncAction === "updated"
                  ? t("memory.recent.lastSync.badgeUpdated")
                  : t("memory.recent.lastSync.badgeCreated")}
              </Badge>
            )}

            {agentDisplayName && (
              <span className="shrink-0 whitespace-nowrap font-medium text-on-surface-variant">
                {agentDisplayName}
              </span>
            )}

            {contextLabel && (
              <TruncatedText className="min-w-0 max-w-[14rem] shrink text-on-surface-muted">
                {contextLabel}
              </TruncatedText>
            )}

            {node.sessionTitle && (
              <TruncatedText className="min-w-0 max-w-[18rem] shrink text-on-surface-muted">
                {node.sessionTitle}
              </TruncatedText>
            )}

            {sessionIdForChip && (
              <SessionShortIdChip
                sessionId={sessionIdForChip}
                size="sm"
                t={t}
              />
            )}

            {isUnavailable && (
              <TruncatedText className="min-w-0 shrink text-caption text-outline">
                {t("memory.recent.sessionUnavailableHint")}
              </TruncatedText>
            )}
          </div>

          <div className="flex shrink-0 flex-nowrap items-center gap-1">
            {timeText && (
              <time
                className="mr-1 shrink-0 font-mono text-caption text-outline"
                dateTime={node.recordedAt ?? undefined}
              >
                {timeText}
              </time>
            )}

            {onStatusChange && !isDismissed && (
              <>
                <LazyTooltip
                  content={
                    isCompleted
                      ? t("memory.recent.action.markUnexplored")
                      : t("memory.recent.action.markCompleted")
                  }
                >
                  <Button
                    aria-checked={isCompleted}
                    aria-label={
                      isCompleted
                        ? `${t("memory.recent.action.markUnexplored")}: ${node.id}`
                        : `${t("memory.recent.action.markCompleted")}: ${node.id}`
                    }
                    className={clsx(
                      "group/checkbox size-7 rounded-xl border transition-[transform,border-color,background-color,color] duration-200 hover:-translate-y-px active:translate-y-0",
                      isCompleted
                        ? "border-status-create/60 bg-status-create text-theme-button-primary-fg hover:bg-status-create/90 hover:text-theme-button-primary-fg"
                        : "border-theme-control-border/85 bg-theme-control/75 text-transparent hover:border-status-create/60 hover:bg-status-create/10",
                    )}
                    disabled={updating}
                    onClick={() =>
                      onStatusChange(
                        node,
                        isCompleted ? "unexplored" : "completed",
                      )
                    }
                    role="checkbox"
                    size="icon-sm"
                    type="button"
                    variant="ghost"
                  >
                    <Check
                      className={clsx(
                        "transition-opacity duration-150",
                        isCompleted
                          ? "opacity-100"
                          : "text-status-create opacity-0 group-hover/checkbox:opacity-50",
                      )}
                      size={13}
                      strokeWidth={2.75}
                    />
                  </Button>
                </LazyTooltip>

                <LazyTooltip content={t("memory.recent.action.dismiss")}>
                  <Button
                    aria-label={`${t("memory.recent.action.dismiss")}: ${node.id}`}
                    className="size-7 rounded-full"
                    disabled={updating}
                    onClick={() => onStatusChange(node, "dismissed")}
                    size="icon-sm"
                    type="button"
                    variant="ghost"
                  >
                    <EyeOff size={14} />
                  </Button>
                </LazyTooltip>
              </>
            )}

            {onStatusChange && isDismissed && (
              <Button
                aria-label={`${t("memory.recent.action.restore")}: ${node.id}`}
                className="h-7 rounded-full px-2.5 text-caption"
                disabled={updating}
                onClick={() => onStatusChange(node, "unexplored")}
                size="sm"
                type="button"
                variant="outline"
              >
                <RotateCcw size={12} />
                <span>{t("memory.recent.action.restore")}</span>
              </Button>
            )}

            {isUnexplored && (
              <LazyTooltip
                content={t("memory.recent.action.copyResumePromptHint")}
              >
                <Button
                  aria-label={`${t("memory.recent.action.copyResumePrompt")}: ${node.id}`}
                  className="h-7 shrink-0 rounded-full px-2.5 text-caption"
                  data-testid="copy-resume-prompt-btn"
                  onClick={() => void handleCopyResumePrompt()}
                  size="sm"
                  type="button"
                  variant="outline"
                >
                  <Copy size={11} />
                  <span>{t("memory.recent.action.copyResumePrompt")}</span>
                </Button>
              </LazyTooltip>
            )}

            {onNavigateSession && navTarget && (
              <LazyTooltip content={jumpButtonTooltip}>
                <Button
                  aria-label={`${jumpButtonLabel}: ${node.id}`}
                  className="h-7 rounded-full px-2.5 font-mono text-caption"
                  disabled={isUnavailable}
                  onClick={() => onNavigateSession(navTarget)}
                  size="sm"
                  type="button"
                  variant="outline"
                >
                  <span>{jumpButtonLabel}</span>
                  <ExternalLink size={11} />
                </Button>
              </LazyTooltip>
            )}
          </div>
        </div>

        {/* Dominant Content Stage: Generous Padding + Soft Surface Elevation */}
        <div
          className={clsx(
            "rounded-xl border px-3.5 py-2.5",
            isUnexplored && highlightUnexplored
              ? "border-status-conflict/25 bg-status-conflict/[0.04]"
              : "border-theme-card-border/45 bg-theme-control/35",
          )}
        >
          <p className="text-[15px] font-medium leading-relaxed text-on-surface">
            {node.summary}
          </p>

          {showResumeBlock && (
            <dl
              className="mt-2.5 space-y-1.5 border-t border-theme-card-border/45 pt-2.5 text-body-sm"
              data-testid="node-resume-block"
            >
              {trimmedContext && (
                <div className="flex items-start gap-2">
                  <dt className="shrink-0 text-caption font-medium text-on-surface-muted">
                    {t("memory.recent.resume.context")}
                  </dt>
                  <dd className="min-w-0 flex-1 text-caption leading-relaxed text-on-surface-variant">
                    {trimmedContext}
                  </dd>
                </div>
              )}
              {trimmedWhyPending && (
                <div className="flex items-start gap-2">
                  <dt className="shrink-0 text-caption font-medium text-on-surface-muted">
                    {t("memory.recent.resume.whyPending")}
                  </dt>
                  <dd className="min-w-0 flex-1 text-caption leading-relaxed text-on-surface-variant">
                    {trimmedWhyPending}
                  </dd>
                </div>
              )}
              {trimmedNextStep && (
                <div className="flex items-start gap-2">
                  <dt className="shrink-0 text-caption font-medium text-on-surface-muted">
                    {t("memory.recent.resume.nextStep")}
                  </dt>
                  <dd className="min-w-0 flex-1 text-caption leading-relaxed text-on-surface">
                    {trimmedNextStep}
                  </dd>
                </div>
              )}
            </dl>
          )}

          {showResolvedMeta && (
            <div
              className="mt-2 space-y-1.5 border-t border-theme-card-border/45 pt-2 text-caption text-on-surface-muted"
              data-testid="node-resolved-meta"
            >
              {(trimmedStatusReason || trimmedResolvedBySessionId) && (
                <div className="flex flex-wrap items-center gap-2">
                  {trimmedStatusReason && (
                    <span className="min-w-0 leading-relaxed text-on-surface-variant">
                      <span className="mr-1.5 font-medium text-on-surface-muted">
                        {t("memory.recent.resolved.reason")}
                      </span>
                      {trimmedStatusReason}
                    </span>
                  )}
                  {trimmedResolvedBySessionId && (
                    <span className="inline-flex shrink-0 items-center gap-1">
                      <span>{t("memory.recent.resolved.bySession")}</span>
                      <SessionShortIdChip
                        sessionId={trimmedResolvedBySessionId}
                        size="sm"
                        t={t}
                      />
                    </span>
                  )}
                </div>
              )}

              {trimmedDetail &&
                (isDetailCollapsible ? (
                  <div className="space-y-1">
                    <Button
                      aria-expanded={detailExpanded}
                      className="h-6 rounded-full px-2 text-caption text-on-surface-muted"
                      onClick={() => toggleExpandedDetailNodeId(node.id)}
                      size="sm"
                      type="button"
                      variant="ghost"
                    >
                      {detailExpanded ? (
                        <ChevronDown size={12} />
                      ) : (
                        <ChevronRight size={12} />
                      )}
                      <span>{t("memory.recent.resolved.detail")}</span>
                    </Button>
                    {detailExpanded && (
                      <p className="whitespace-pre-wrap pl-1 leading-relaxed text-on-surface-variant">
                        {trimmedDetail}
                      </p>
                    )}
                  </div>
                ) : (
                  <p className="leading-relaxed text-on-surface-muted">
                    <span className="mr-1.5 font-medium">
                      {t("memory.recent.resolved.detail")}
                    </span>
                    {trimmedDetail}
                  </p>
                ))}
            </div>
          )}
        </div>

        {/* Slim Bottom Zone: Only rendered when parent context exists (0 lines otherwise) */}
        {showParentPill && (
          <div className="flex min-w-0 flex-nowrap items-center gap-1.5 overflow-hidden text-caption text-on-surface-muted">
            <span className="inline-flex shrink-0 items-center gap-1 whitespace-nowrap">
              <CornerDownRight className="shrink-0 text-outline" size={12} />
              <span>{t("memory.recent.parentContextPrefix")}</span>
            </span>

            {parentSessionIdForChip && (
              <SessionShortIdChip
                sessionId={parentSessionIdForChip}
                size="sm"
                t={t}
              />
            )}

            {parentTurnLabel &&
              (onNavigateSession && parentNavTarget ? (
                <LazyTooltip
                  content={t("memory.recent.parentJumpAria", {
                    anchor: parentAnchorLabel ?? node.parentId ?? "",
                  })}
                >
                  <Button
                    aria-label={t("memory.recent.parentJumpAria", {
                      anchor: parentAnchorLabel ?? node.parentId ?? "",
                    })}
                    className="h-6 shrink-0 rounded-full px-2 font-mono text-caption"
                    onClick={() => onNavigateSession(parentNavTarget)}
                    size="sm"
                    type="button"
                    variant="outline"
                  >
                    <span>{parentTurnLabel}</span>
                    <ArrowUpRight className="text-primary/80" size={11} />
                  </Button>
                </LazyTooltip>
              ) : (
                <span className="inline-flex h-6 shrink-0 items-center rounded-full border border-theme-control-border/75 bg-theme-control/65 px-2 font-mono text-caption text-on-surface-variant">
                  {parentTurnLabel}
                </span>
              ))}

            {!parentSessionIdForChip &&
              !parentTurnLabel &&
              parentAnchorLabel && (
                <span className="shrink-0 font-mono font-semibold text-on-surface-variant">
                  {parentAnchorLabel}
                </span>
              )}

            {resolvedParentSummary && (
              <TruncatedText className="min-w-0 flex-1 text-on-surface-muted">
                {resolvedParentSummary}
              </TruncatedText>
            )}
          </div>
        )}
      </div>
    </article>
  );
}
