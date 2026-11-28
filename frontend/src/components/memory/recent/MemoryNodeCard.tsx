import clsx from "clsx";
import {
  ArrowUpRight,
  Check,
  CornerDownRight,
  ExternalLink,
  EyeOff,
  GitBranch,
  RotateCcw,
  Sparkles,
} from "lucide-react";
import type { Translator } from "../../../i18n/I18nProvider";
import type { AppShortcut } from "../../../types";
import type {
  LastSyncNodeAction,
  MemoryNavigationTarget,
  MemoryNodeStatus,
  RecentTreeNodeView,
} from "../../../types/memory";
import {
  APP_SHORTCUT_ICON_FRAME_CLASS,
  AppShortcutIcon,
  AppShortcutIconForShortcut,
  appShortcutIconFrameStyle,
  resolveAppIconKey,
  resolveAppShortcutAccentColor,
} from "../../apps/AppShortcutIcon";
import { SessionShortIdChip } from "../../conversations/SessionShortIdChip";
import { Badge } from "../../foundation/Badge";
import { TruncatedText } from "../../foundation/TruncatedText";
import { Button } from "../../ui/button";
import { Tooltip, TooltipContent, TooltipTrigger } from "../../ui/tooltip";
import {
  buildNodeNavigationTarget,
  buildParentNavigationTarget,
  formatAgentDisplayName,
  formatClockTime,
  formatParentAnchorLabel,
  formatShortTime,
  getStatusBadgeTone,
  parseNodeAnchor,
  resolveNodeParentSummary,
} from "./recentModel";

export interface MemoryNodeCardProps {
  appShortcuts?: AppShortcut[];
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
  showParentContext?: boolean;
  t: Translator;
  updating?: boolean;
}

function normalizeAgentKey(sourceAgent: string | null | undefined): string {
  const raw = sourceAgent?.trim().toLowerCase() ?? "";
  if (!raw) return "";
  if (raw === "claude-code") return "claude";
  return raw;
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
  appShortcuts = [],
  compactTime = false,
  contextLabel,
  highlightUnexplored = false,
  lastSyncAction = null,
  node,
  nodeLookup,
  onNavigateSession,
  onStatusChange,
  showParentContext = true,
  t,
  updating = false,
}: MemoryNodeCardProps) {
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

  const normalizedAgent = normalizeAgentKey(node.sourceAgent);
  const iconKey = resolveAppIconKey(normalizedAgent);
  const matchedShortcut =
    appShortcuts.find(
      (shortcut) =>
        (iconKey && resolveAppIconKey(shortcut) === iconKey) ||
        shortcut.appKind.toLowerCase() === normalizedAgent ||
        shortcut.profileId.toLowerCase() ===
          (node.sourceAgent?.trim().toLowerCase() ?? ""),
    ) ?? null;
  const accentColor =
    matchedShortcut?.accentColor ??
    resolveAppShortcutAccentColor(iconKey ?? normalizedAgent, appShortcuts);
  const agentDisplayName = formatAgentDisplayName(node.sourceAgent);

  const showParentPill =
    Boolean(node.parentId) ||
    (showParentContext && Boolean(resolvedParentSummary));

  const jumpButtonLabel = t("memory.recent.jumpToTurn", {
    turn: navTarget?.turn_id ?? "?",
  });
  const jumpButtonTooltip = isUnavailable
    ? t("memory.recent.sessionUnavailableHint")
    : (node.sessionTitle ?? navTarget?.session_id ?? jumpButtonLabel);

  return (
    <article
      className={clsx(
        "group relative flex items-start gap-3.5 rounded-2xl border p-3.5 sm:p-4 transition-[transform,border-color,background-color,box-shadow] duration-200",
        highlightUnexplored && isUnexplored
          ? "border-status-conflict/40 bg-[linear-gradient(145deg,rgb(var(--theme-card-bg)/0.92),rgb(var(--theme-card-header)/0.8))] shadow-[0_8px_24px_rgb(var(--theme-glow)/0.08)]"
          : "border-theme-card-border/75 bg-theme-card/82 hover:border-theme-nav-active-border/55 hover:bg-theme-card/95",
        "hover:-translate-y-px active:translate-y-0",
        isDismissed && "opacity-70",
      )}
      data-node-id={node.id}
      data-node-status={node.status}
    >
      {/* Left Anchor Column: Real AssetIWeave Agent Squircle Icon + Status Indicator Dot */}
      <Tooltip>
        <TooltipTrigger asChild>
          <div
            aria-label={
              agentDisplayName || t(`memory.recent.status.${node.status}`)
            }
            className="relative mt-0.5 shrink-0"
          >
            <span
              className={clsx(
                APP_SHORTCUT_ICON_FRAME_CLASS,
                "size-10 text-body-sm font-bold shadow-[var(--theme-shadow-control-inset)]",
                !accentColor &&
                  "border-theme-control-border/75 bg-theme-control/75 text-on-surface-variant",
              )}
              style={appShortcutIconFrameStyle(accentColor)}
            >
              {matchedShortcut ? (
                <AppShortcutIconForShortcut
                  className="size-5"
                  shortcut={matchedShortcut}
                />
              ) : iconKey || normalizedAgent ? (
                <AppShortcutIcon
                  appKind={iconKey ?? normalizedAgent}
                  className="size-5"
                  displayIcon={
                    iconKey ? `app:${iconKey}` : normalizedAgent.slice(0, 2)
                  }
                />
              ) : (
                <GitBranch size={17} />
              )}
            </span>
            <span
              aria-hidden="true"
              className={clsx(
                "absolute -bottom-0.5 -right-0.5 size-3 rounded-full border-2 border-theme-card",
                statusDotClass(node.status),
              )}
            />
          </div>
        </TooltipTrigger>
        <TooltipContent>
          {agentDisplayName || t(`memory.recent.status.${node.status}`)}
        </TooltipContent>
      </Tooltip>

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
                <Tooltip>
                  <TooltipTrigger asChild>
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
                  </TooltipTrigger>
                  <TooltipContent>
                    {isCompleted
                      ? t("memory.recent.action.markUnexplored")
                      : t("memory.recent.action.markCompleted")}
                  </TooltipContent>
                </Tooltip>

                <Tooltip>
                  <TooltipTrigger asChild>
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
                  </TooltipTrigger>
                  <TooltipContent>
                    {t("memory.recent.action.dismiss")}
                  </TooltipContent>
                </Tooltip>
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

            {onNavigateSession && navTarget && (
              <Tooltip>
                <TooltipTrigger asChild>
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
                </TooltipTrigger>
                <TooltipContent>{jumpButtonTooltip}</TooltipContent>
              </Tooltip>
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
                <Tooltip>
                  <TooltipTrigger asChild>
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
                  </TooltipTrigger>
                  <TooltipContent>
                    {t("memory.recent.parentJumpAria", {
                      anchor: parentAnchorLabel ?? node.parentId ?? "",
                    })}
                  </TooltipContent>
                </Tooltip>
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
