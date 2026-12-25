import { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import {
  AlertTriangle,
  Check,
  Copy,
  ExternalLink,
  FolderGit2,
  Wrench,
} from "lucide-react";
import type { Translator } from "../../i18n/I18nProvider";
import type {
  ResolvedSkillCandidate,
  ResolvedSkillInvocation,
} from "../../types";
import { abbreviateHomePath } from "../../utils/path";
import { useAnchoredPopover } from "../common/useAnchoredPopover";
import { Badge } from "../foundation/Badge";
import { TruncatedText } from "../foundation/TruncatedText";
import { Button } from "../ui/button";

function originLabel(
  originType: string | null | undefined,
  t: Translator,
): string {
  switch (originType) {
    case "git_repo":
      return t("conversation.skillPill.origin.git_repo");
    case "system":
      return t("conversation.skillPill.origin.system");
    case "library":
      return t("conversation.skillPill.origin.library");
    case "local_folder":
      return t("conversation.skillPill.origin.local_folder");
    case "app_import":
      return t("conversation.skillPill.origin.app_import");
    default:
      return originType ?? "";
  }
}

export function PromptSkillPill({
  label,
  mention,
  onOpenSkillDetail,
  onRequestRemap,
  t,
}: {
  label: string;
  mention: ResolvedSkillInvocation;
  onOpenSkillDetail?: (skillId: string) => void;
  onRequestRemap?: (mention: ResolvedSkillInvocation) => void;
  t: Translator;
}) {
  const [pinned, setPinned] = useState(false);
  const [copiedPath, setCopiedPath] = useState<string | null>(null);
  const copyTimerRef = useRef<number | null>(null);
  const closeTimerRef = useRef<number | null>(null);
  const popover = useAnchoredPopover({
    width: 320,
    ignoreScrollInsidePopover: true,
    repositionKey: `${mention.status}:${mention.candidates?.length ?? 0}`,
  });
  const { open, setOpen } = popover;

  function clearCloseTimer() {
    if (closeTimerRef.current !== null) {
      window.clearTimeout(closeTimerRef.current);
      closeTimerRef.current = null;
    }
  }

  function closePopover() {
    clearCloseTimer();
    setPinned(false);
    setOpen(false);
  }

  function scheduleHoverClose() {
    if (pinned) return;
    clearCloseTimer();
    closeTimerRef.current = window.setTimeout(() => {
      setOpen(false);
      closeTimerRef.current = null;
    }, 150);
  }

  useEffect(() => {
    if (!open) {
      setPinned(false);
    }
  }, [open]);

  useEffect(
    () => () => {
      if (copyTimerRef.current !== null) {
        window.clearTimeout(copyTimerRef.current);
      }
      if (closeTimerRef.current !== null) {
        window.clearTimeout(closeTimerRef.current);
      }
    },
    [],
  );

  async function copyPath(path: string) {
    try {
      await navigator.clipboard?.writeText(path);
      if (copyTimerRef.current !== null) {
        window.clearTimeout(copyTimerRef.current);
      }
      setCopiedPath(path);
      copyTimerRef.current = window.setTimeout(() => {
        setCopiedPath(null);
        copyTimerRef.current = null;
      }, 1400);
    } catch {
      // Clipboard may be unavailable in restricted contexts.
    }
  }

  const isWarning =
    mention.status === "ambiguous_multi_source" ||
    mention.status === "needs_remapping";
  const displayLabel =
    label.trim() || mention.raw_token.trim() || mention.skill_slug;
  const displayPath = mention.display_path
    ? abbreviateHomePath(mention.display_path)
    : null;
  const rawPath = mention.raw_skill_path
    ? abbreviateHomePath(mention.raw_skill_path)
    : null;
  const dialogLabel = mention.skill_name ?? mention.skill_slug;

  const popoverNode =
    open && typeof document !== "undefined"
      ? createPortal(
          <div
            aria-label={dialogLabel}
            className="fixed z-50 rounded-2xl border border-theme-card-border bg-theme-card/95 p-3 text-left font-sans text-body-sm text-on-surface shadow-[var(--theme-shadow-card)] backdrop-blur-xl"
            onClick={(event) => event.stopPropagation()}
            onMouseEnter={clearCloseTimer}
            onMouseLeave={scheduleHoverClose}
            ref={popover.popoverRef}
            role="dialog"
            style={{
              left: popover.position.left,
              top: popover.position.top,
              width: popover.position.width,
            }}
          >
            {mention.status === "resolved" ? (
              <div className="flex flex-col gap-2">
                <div className="flex items-center justify-between gap-2">
                  <span className="min-w-0 font-semibold text-on-surface">
                    <TruncatedText>{dialogLabel}</TruncatedText>
                  </span>
                  {mention.origin_type ? (
                    <Badge tone="primary">
                      {originLabel(mention.origin_type, t)}
                    </Badge>
                  ) : null}
                </div>
                {mention.source_name ? (
                  <MetaRow
                    label={t("conversation.skillPill.sourceLabel")}
                    value={mention.source_name}
                  />
                ) : null}
                {mention.git_remote_url ? (
                  <MetaRow
                    label={t("conversation.skillPill.repoLabel")}
                    mono
                    value={mention.git_remote_url}
                  />
                ) : null}
                {displayPath ? <PathBox path={displayPath} /> : null}
                <div className="flex items-center justify-end gap-2 pt-0.5">
                  {displayPath ? (
                    <CopyPathButton
                      copied={copiedPath === displayPath}
                      onClick={() => void copyPath(displayPath)}
                      t={t}
                    />
                  ) : null}
                  {mention.raw_skill_path && onRequestRemap ? (
                    <Button
                      onClick={() => {
                        closePopover();
                        onRequestRemap(mention);
                      }}
                      size="sm"
                      type="button"
                      variant="outline"
                    >
                      <Wrench className="mr-1.5 size-3.5" />
                      {t("conversation.skillPill.remapAction")}
                    </Button>
                  ) : null}
                  {mention.skill_id && onOpenSkillDetail ? (
                    <Button
                      onClick={() => {
                        closePopover();
                        onOpenSkillDetail(mention.skill_id!);
                      }}
                      size="sm"
                      variant="default"
                    >
                      <ExternalLink className="mr-1.5 size-3.5" />
                      {t("conversation.skillPill.viewDetail")}
                    </Button>
                  ) : null}
                </div>
              </div>
            ) : mention.status === "ambiguous_multi_source" ? (
              <div className="flex flex-col gap-2">
                <div className="flex items-center justify-between gap-2">
                  <span className="font-semibold text-on-surface">
                    {mention.skill_slug}
                  </span>
                  <Badge tone="conflict">
                    {t("conversation.skillPill.ambiguousBadge")}
                  </Badge>
                </div>
                <p className="text-caption text-on-surface-variant">
                  {t("conversation.skillPill.ambiguousHint")}
                </p>
                <div className="flex flex-col gap-1.5">
                  {(mention.candidates ?? []).map((candidate) => (
                    <CandidateRow
                      candidate={candidate}
                      copiedPath={copiedPath}
                      key={candidate.skill_id}
                      onCopyPath={(path) => void copyPath(path)}
                      onOpenSkillDetail={
                        onOpenSkillDetail
                          ? (skillId) => {
                              closePopover();
                              onOpenSkillDetail(skillId);
                            }
                          : undefined
                      }
                      t={t}
                    />
                  ))}
                </div>
              </div>
            ) : (
              <div className="flex flex-col gap-2">
                <div className="flex items-center justify-between gap-2">
                  <span className="font-semibold text-on-surface">
                    {mention.skill_slug}
                  </span>
                  <Badge tone="conflict">
                    {t("conversation.skillPill.needsRemappingBadge")}
                  </Badge>
                </div>
                <p className="text-caption text-on-surface-variant">
                  {t("conversation.skillPill.needsRemappingHint")}
                </p>
                {rawPath ? <PathBox path={rawPath} /> : null}
                <div className="flex items-center justify-end gap-2 pt-0.5">
                  {rawPath ? (
                    <CopyPathButton
                      copied={copiedPath === rawPath}
                      onClick={() => void copyPath(rawPath)}
                      t={t}
                    />
                  ) : null}
                  {onRequestRemap ? (
                    <Button
                      onClick={() => {
                        closePopover();
                        onRequestRemap(mention);
                      }}
                      size="sm"
                      variant="default"
                    >
                      <Wrench className="mr-1.5 size-3.5" />
                      {t("conversation.skillPill.remapAction")}
                    </Button>
                  ) : null}
                </div>
              </div>
            )}
          </div>,
          document.body,
        )
      : null;

  return (
    <span
      className="relative inline-flex align-baseline"
      data-skill-pill-slug={mention.skill_slug}
      data-skill-pill-status={mention.status}
      onMouseEnter={() => {
        clearCloseTimer();
        setOpen(true);
      }}
      onMouseLeave={scheduleHoverClose}
    >
      <Button
        aria-expanded={open}
        aria-haspopup="dialog"
        className={`inline-flex h-auto min-h-0 items-center gap-1 rounded-full border px-2 py-0.5 font-mono text-caption leading-none shadow-none transition-all duration-200 hover:-translate-y-px active:translate-y-0 ${
          isWarning
            ? "border-status-conflict/35 bg-status-conflict/10 text-status-conflict hover:bg-status-conflict/15 hover:text-status-conflict"
            : "border-primary/30 bg-primary/10 text-primary hover:bg-primary/15 hover:text-primary"
        }`}
        onClick={(event) => {
          event.stopPropagation();
          clearCloseTimer();
          setPinned((wasPinned) => {
            const nextPinned = !wasPinned;
            setOpen(nextPinned);
            return nextPinned;
          });
        }}
        ref={popover.triggerRef}
        size="sm"
        type="button"
        variant="ghost"
      >
        {isWarning ? (
          <AlertTriangle className="size-3 shrink-0" />
        ) : (
          <FolderGit2 className="size-3 shrink-0" />
        )}
        <span>{displayLabel}</span>
      </Button>
      {popoverNode}
    </span>
  );
}

function MetaRow({
  label,
  mono = false,
  value,
}: {
  label: string;
  mono?: boolean;
  value: string;
}) {
  return (
    <div className="flex items-center gap-1.5 text-caption text-on-surface-variant">
      <span className="shrink-0">{label}:</span>
      <span className={`min-w-0 text-on-surface ${mono ? "font-mono" : ""}`}>
        <TruncatedText>{value}</TruncatedText>
      </span>
    </div>
  );
}

function PathBox({ path }: { path: string }) {
  return (
    <div className="rounded-xl border border-theme-control-border/70 bg-theme-control/60 px-2.5 py-1.5 font-mono text-caption text-on-surface-variant">
      <TruncatedText>{path}</TruncatedText>
    </div>
  );
}

function CopyPathButton({
  copied,
  compact = false,
  onClick,
  t,
}: {
  copied: boolean;
  compact?: boolean;
  onClick: () => void;
  t: Translator;
}) {
  return (
    <Button onClick={onClick} size="sm" variant="outline">
      {copied ? (
        <Check
          className={`${compact ? "mr-1 size-3" : "mr-1.5 size-3.5"} text-status-create`}
        />
      ) : (
        <Copy className={compact ? "mr-1 size-3" : "mr-1.5 size-3.5"} />
      )}
      {copied
        ? t("conversation.skillPill.copiedPath")
        : t("conversation.skillPill.copyPath")}
    </Button>
  );
}

function CandidateRow({
  candidate,
  copiedPath,
  onCopyPath,
  onOpenSkillDetail,
  t,
}: {
  candidate: ResolvedSkillCandidate;
  copiedPath: string | null;
  onCopyPath: (path: string) => void;
  onOpenSkillDetail?: (skillId: string) => void;
  t: Translator;
}) {
  const path = abbreviateHomePath(candidate.display_path);
  return (
    <div className="flex flex-col gap-1 rounded-xl border border-theme-control-border/70 bg-theme-control/55 px-2.5 py-2">
      <div className="flex items-center justify-between gap-2">
        <span className="min-w-0 text-caption font-medium text-on-surface">
          <TruncatedText>{candidate.source_name}</TruncatedText>
        </span>
        <Badge tone="neutral">{originLabel(candidate.origin_type, t)}</Badge>
      </div>
      {candidate.git_remote_url ? (
        <span className="font-mono text-caption text-on-surface-variant">
          <TruncatedText>{candidate.git_remote_url}</TruncatedText>
        </span>
      ) : null}
      <span className="font-mono text-caption text-on-surface-variant">
        <TruncatedText>{path}</TruncatedText>
      </span>
      <div className="flex items-center justify-end gap-1.5 pt-0.5">
        <CopyPathButton
          compact
          copied={copiedPath === path}
          onClick={() => onCopyPath(path)}
          t={t}
        />
        {onOpenSkillDetail ? (
          <Button
            onClick={() => onOpenSkillDetail(candidate.skill_id)}
            size="sm"
            variant="outline"
          >
            <ExternalLink className="mr-1 size-3" />
            {t("conversation.skillPill.viewDetail")}
          </Button>
        ) : null}
      </div>
    </div>
  );
}
