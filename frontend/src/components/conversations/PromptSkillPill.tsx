import { useEffect, useRef, useState } from "react";
import { AlertTriangle, Check, Copy, ExternalLink, FolderGit2, Wrench } from "lucide-react";
import type { Translator } from "../../i18n/I18nProvider";
import type {
  ResolvedSkillCandidate,
  ResolvedSkillInvocation,
} from "../../types";
import { abbreviateHomePath } from "../../utils/path";
import { Badge } from "../foundation/Badge";
import { TruncatedText } from "../foundation/TruncatedText";
import { Button } from "../ui/button";

function originLabel(originType: string | null | undefined, t: Translator): string {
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
  const [open, setOpen] = useState(false);
  const [pinned, setPinned] = useState(false);
  const [copiedPath, setCopiedPath] = useState<string | null>(null);
  const containerRef = useRef<HTMLSpanElement | null>(null);
  const copyTimerRef = useRef<number | null>(null);
  const closeTimerRef = useRef<number | null>(null);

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

  useEffect(() => {
    if (!open) return;
    function handleOutside(event: MouseEvent) {
      if (
        containerRef.current &&
        !containerRef.current.contains(event.target as Node)
      ) {
        if (closeTimerRef.current !== null) {
          window.clearTimeout(closeTimerRef.current);
          closeTimerRef.current = null;
        }
        setPinned(false);
        setOpen(false);
      }
    }
    function handleKeyDown(event: KeyboardEvent) {
      if (event.key === "Escape") {
        if (closeTimerRef.current !== null) {
          window.clearTimeout(closeTimerRef.current);
          closeTimerRef.current = null;
        }
        setPinned(false);
        setOpen(false);
      }
    }
    document.addEventListener("mousedown", handleOutside);
    document.addEventListener("keydown", handleKeyDown);
    return () => {
      document.removeEventListener("mousedown", handleOutside);
      document.removeEventListener("keydown", handleKeyDown);
    };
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
  const displayLabel = label.trim() || mention.raw_token.trim() || mention.skill_slug;
  const displayPath = mention.display_path
    ? abbreviateHomePath(mention.display_path)
    : null;
  const rawPath = mention.raw_skill_path
    ? abbreviateHomePath(mention.raw_skill_path)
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
      onMouseLeave={() => {
        if (pinned) return;
        clearCloseTimer();
        closeTimerRef.current = window.setTimeout(() => {
          setOpen(false);
          closeTimerRef.current = null;
        }, 150);
      }}
      ref={containerRef}
    >
      <button
        aria-expanded={open}
        aria-haspopup="dialog"
        className={`inline-flex items-center gap-1 rounded-full border px-2 py-0.5 font-mono text-xs leading-none transition-all duration-200 hover:-translate-y-px focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/55 active:translate-y-0 ${
          isWarning
            ? "border-status-conflict/35 bg-status-conflict/10 text-status-conflict hover:bg-status-conflict/15"
            : "border-primary/30 bg-primary/10 text-primary hover:bg-primary/15"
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
        type="button"
      >
        {isWarning ? (
          <AlertTriangle className="size-3 shrink-0" />
        ) : (
          <FolderGit2 className="size-3 shrink-0" />
        )}
        <span>{displayLabel}</span>
      </button>

      {open ? (
        <span
          className="absolute bottom-full left-0 z-50 mb-2 block w-80 max-w-[calc(100vw-2rem)] rounded-2xl border border-theme-card-border bg-theme-card/95 p-3 text-left font-sans text-body-sm text-on-surface shadow-[var(--theme-shadow-card)] backdrop-blur-xl"
          onClick={(event) => event.stopPropagation()}
          role="dialog"
        >
          {mention.status === "resolved" ? (
            <span className="flex flex-col gap-2">
              <span className="flex items-center justify-between gap-2">
                <span className="min-w-0 font-semibold text-on-surface">
                  <TruncatedText>
                    {mention.skill_name ?? mention.skill_slug}
                  </TruncatedText>
                </span>
                {mention.origin_type ? (
                  <Badge tone="primary">
                    {originLabel(mention.origin_type, t)}
                  </Badge>
                ) : null}
              </span>
              {mention.source_name ? (
                <span className="flex items-center gap-1.5 text-caption text-on-surface-variant">
                  <span>{t("conversation.skillPill.sourceLabel")}:</span>
                  <span className="min-w-0 text-on-surface">
                    <TruncatedText>{mention.source_name}</TruncatedText>
                  </span>
                </span>
              ) : null}
              {displayPath ? (
                <span className="rounded-xl border border-theme-control-border/70 bg-theme-control/60 px-2.5 py-1.5 font-mono text-caption text-on-surface-variant">
                  <TruncatedText>{displayPath}</TruncatedText>
                </span>
              ) : null}
              <span className="flex items-center justify-end gap-2 pt-0.5">
                {displayPath ? (
                  <Button
                    onClick={() => void copyPath(displayPath)}
                    size="sm"
                    variant="outline"
                  >
                    {copiedPath === displayPath ? (
                      <Check className="mr-1.5 size-3.5 text-status-create" />
                    ) : (
                      <Copy className="mr-1.5 size-3.5" />
                    )}
                    {copiedPath === displayPath
                      ? t("conversation.skillPill.copiedPath")
                      : t("conversation.skillPill.copyPath")}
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
              </span>
            </span>
          ) : mention.status === "ambiguous_multi_source" ? (
            <span className="flex flex-col gap-2">
              <span className="flex items-center justify-between gap-2">
                <span className="font-semibold text-on-surface">
                  {mention.skill_slug}
                </span>
                <Badge tone="conflict">
                  {t("conversation.skillPill.ambiguousBadge")}
                </Badge>
              </span>
              <span className="text-caption text-on-surface-variant">
                {t("conversation.skillPill.ambiguousHint")}
              </span>
              <span className="flex flex-col gap-1.5">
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
              </span>
            </span>
          ) : (
            <span className="flex flex-col gap-2">
              <span className="flex items-center justify-between gap-2">
                <span className="font-semibold text-on-surface">
                  {mention.skill_slug}
                </span>
                <Badge tone="conflict">
                  {t("conversation.skillPill.needsRemappingBadge")}
                </Badge>
              </span>
              <span className="text-caption text-on-surface-variant">
                {t("conversation.skillPill.needsRemappingHint")}
              </span>
              {rawPath ? (
                <span className="rounded-xl border border-theme-control-border/70 bg-theme-control/60 px-2.5 py-1.5 font-mono text-caption text-on-surface-variant">
                  <TruncatedText>{rawPath}</TruncatedText>
                </span>
              ) : null}
              <span className="flex items-center justify-end gap-2 pt-0.5">
                {rawPath ? (
                  <Button
                    onClick={() => void copyPath(rawPath)}
                    size="sm"
                    variant="outline"
                  >
                    {copiedPath === rawPath ? (
                      <Check className="mr-1.5 size-3.5 text-status-create" />
                    ) : (
                      <Copy className="mr-1.5 size-3.5" />
                    )}
                    {copiedPath === rawPath
                      ? t("conversation.skillPill.copiedPath")
                      : t("conversation.skillPill.copyPath")}
                  </Button>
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
              </span>
            </span>
          )}
        </span>
      ) : null}
    </span>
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
    <span className="flex flex-col gap-1 rounded-xl border border-theme-control-border/70 bg-theme-control/55 px-2.5 py-2">
      <span className="flex items-center justify-between gap-2">
        <span className="min-w-0 text-caption font-medium text-on-surface">
          <TruncatedText>{candidate.source_name}</TruncatedText>
        </span>
        <Badge tone="neutral">{originLabel(candidate.origin_type, t)}</Badge>
      </span>
      <span className="font-mono text-caption text-on-surface-variant">
        <TruncatedText>{path}</TruncatedText>
      </span>
      <span className="flex items-center justify-end gap-1.5 pt-0.5">
        <Button onClick={() => onCopyPath(path)} size="sm" variant="outline">
          {copiedPath === path ? (
            <Check className="mr-1 size-3 text-status-create" />
          ) : (
            <Copy className="mr-1 size-3" />
          )}
          {t("conversation.skillPill.copyPath")}
        </Button>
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
      </span>
    </span>
  );
}
