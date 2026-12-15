import clsx from "clsx";
import { ListFilter } from "lucide-react";
import { useCallback, useEffect, useId, useRef, useState } from "react";
import { createPortal } from "react-dom";
import type { Translator } from "../../i18n/I18nProvider";
import {
  DEFAULT_CONTENT_CARD_TOOLBAR_LIMIT,
  normalizeContentCardToolbarLimit,
  type ConversationCardDefaultVisibility,
} from "../../store/settings/contentCardPreferences";
import {
  DEFAULT_CONVERSATION_CONTENT_CARD_COLORS,
  type ConversationContentCardColorSettings,
} from "../../store/settings/settingsSchema";
import type {
  ConversationContentType,
  ConversationContentVisibility,
} from "../../types";
import { Button } from "../ui/button";
import { Tooltip, TooltipContent, TooltipTrigger } from "../ui/tooltip";
import { useConversationCardKindRegistry } from "./ConversationCardKindRegistry";
import { conversationCardLabel } from "./conversationContentCardHelpers";
import { ConversationContentFilterPanel } from "./ConversationContentFilterPanel";
import { summarizeConversationContentFilter } from "./conversationContentFilterModel";
import {
  conversationContentToolbarOptions,
  truncateConversationContentOptions,
} from "./ConversationToolbarContentChips";

const POPOVER_WIDTH = 352;
const VIEWPORT_PADDING = 12;
const SIDE_OFFSET = 8;

export function computeConversationFilterPopoverPosition(
  triggerRect: { bottom: number; left: number; top: number },
  viewportWidth: number,
  viewportHeight: number,
  popoverHeight: number,
): { left: number; top: number } {
  const width = Math.min(
    POPOVER_WIDTH,
    Math.max(0, viewportWidth - VIEWPORT_PADDING * 2),
  );
  const maxLeft = Math.max(
    VIEWPORT_PADDING,
    viewportWidth - width - VIEWPORT_PADDING,
  );
  const left = Math.min(Math.max(VIEWPORT_PADDING, triggerRect.left), maxLeft);
  let top = Math.max(VIEWPORT_PADDING, triggerRect.bottom + SIDE_OFFSET);
  if (
    popoverHeight > 0 &&
    top + popoverHeight > viewportHeight - VIEWPORT_PADDING &&
    triggerRect.top - SIDE_OFFSET - popoverHeight >= VIEWPORT_PADDING
  ) {
    top = triggerRect.top - SIDE_OFFSET - popoverHeight;
  }
  return { left, top };
}

/**
 * Non-modal anchored content-card filter popover for the conversation detail
 * toolbar. Trigger state summarizes visible/available types, highlights when
 * any type is hidden and flags hidden folded types without moving them into
 * the inline Top-N chip row.
 */
export function ConversationContentFilterPopover({
  colors = DEFAULT_CONVERSATION_CONTENT_CARD_COLORS,
  contentCardOrder,
  contentCardToolbarLimit = DEFAULT_CONTENT_CARD_TOOLBAR_LIMIT,
  contentTypeCounts,
  defaultVisibility,
  onChange,
  onOpenCardSettings,
  onReset,
  t,
  visibility,
}: {
  colors?: ConversationContentCardColorSettings;
  contentCardOrder?: readonly string[] | null;
  contentCardToolbarLimit?: number;
  contentTypeCounts: Readonly<Record<string, number>>;
  defaultVisibility?: Readonly<ConversationCardDefaultVisibility> | null;
  onChange: (type: ConversationContentType, checked: boolean) => void;
  onOpenCardSettings?: () => void;
  onReset: () => void;
  t: Translator;
  visibility: ConversationContentVisibility;
}) {
  const { answerCard, groups } = useConversationCardKindRegistry();
  const [open, setOpen] = useState(false);
  const [position, setPosition] = useState({
    left: VIEWPORT_PADDING,
    top: VIEWPORT_PADDING,
  });
  const triggerRef = useRef<HTMLButtonElement | null>(null);
  const popoverRef = useRef<HTMLDivElement | null>(null);
  const popoverId = useId();

  const options = conversationContentToolbarOptions({
    answerLabel: conversationCardLabel(answerCard.groupKey, t),
    contentCardOrder,
    contentTypeCounts,
    groups,
    t,
  });
  const limit = normalizeContentCardToolbarLimit(contentCardToolbarLimit);
  const { foldedOptions } = truncateConversationContentOptions(options, limit);
  const summary = summarizeConversationContentFilter({
    foldedOptions,
    options,
    visibility,
  });

  const updatePosition = useCallback(() => {
    if (!triggerRef.current || typeof window === "undefined") return;
    const rect = triggerRef.current.getBoundingClientRect();
    const popoverHeight =
      popoverRef.current?.getBoundingClientRect().height ?? 0;
    setPosition(
      computeConversationFilterPopoverPosition(
        rect,
        window.innerWidth,
        window.innerHeight,
        popoverHeight,
      ),
    );
  }, []);

  useEffect(() => {
    if (!open) return undefined;
    updatePosition();
    const handleOutside = (event: MouseEvent | TouchEvent) => {
      const target = event.target as Node | null;
      if (!target) return;
      if (
        popoverRef.current?.contains(target) ||
        triggerRef.current?.contains(target)
      ) {
        return;
      }
      setOpen(false);
    };
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      setOpen(false);
      triggerRef.current?.focus();
    };
    document.addEventListener("mousedown", handleOutside);
    document.addEventListener("touchstart", handleOutside);
    document.addEventListener("keydown", handleKeyDown);
    window.addEventListener("resize", updatePosition);
    window.addEventListener("scroll", updatePosition, true);
    return () => {
      document.removeEventListener("mousedown", handleOutside);
      document.removeEventListener("touchstart", handleOutside);
      document.removeEventListener("keydown", handleKeyDown);
      window.removeEventListener("resize", updatePosition);
      window.removeEventListener("scroll", updatePosition, true);
    };
  }, [open, updatePosition]);

  if (options.length === 0) return null;

  const tooltipText = summary.hasFoldedHidden
    ? t("conversation.content.filterFoldedHiddenTooltip", {
        count: summary.foldedHiddenCount,
      })
    : summary.hasHidden
      ? t("conversation.content.filterHiddenTooltip", {
          count: summary.hiddenCount,
        })
      : t("conversation.content.filterTooltip");
  const triggerLabel = summary.hasHidden
    ? t("conversation.content.filterTriggerSummary", {
        total: summary.totalCount,
        visible: summary.visibleCount,
      })
    : t("conversation.content.filterTrigger");

  function handleOpenCardSettings() {
    setOpen(false);
    onOpenCardSettings?.();
  }

  return (
    <>
      <Tooltip>
        <TooltipTrigger asChild>
          <Button
            aria-controls={open ? popoverId : undefined}
            aria-expanded={open}
            aria-haspopup="dialog"
            className={clsx(
              "relative h-8 shrink-0 gap-1.5 rounded-full border px-2.5 text-body-sm font-medium transition-[transform,background-color,border-color,box-shadow,color] duration-200 hover:-translate-y-px active:translate-y-0",
              summary.hasHidden
                ? "border-primary/50 bg-primary/10 text-primary shadow-[0_0_18px_rgb(var(--theme-glow)/0.16),inset_0_1px_0_rgb(var(--theme-inset-highlight)/0.22)]"
                : "border-theme-control-border/75 bg-theme-control/65 text-theme-control-fg hover:bg-theme-control-hover",
            )}
            data-filter-state={summary.hasHidden ? "active" : "neutral"}
            onClick={() => setOpen((current) => !current)}
            ref={triggerRef}
            size="sm"
            type="button"
            variant="ghost"
          >
            <ListFilter aria-hidden="true" size={14} />
            <span>{triggerLabel}</span>
            {summary.hasFoldedHidden ? (
              <span
                aria-hidden="true"
                className="relative inline-flex size-2 shrink-0"
                data-content-filter-folded-dot=""
              >
                <span className="absolute inline-flex size-full animate-pulse rounded-full bg-status-update opacity-40" />
                <span className="relative inline-flex size-2 rounded-full border border-theme-card bg-status-update shadow-[0_0_6px_rgb(var(--theme-glow)/0.45)]" />
              </span>
            ) : null}
          </Button>
        </TooltipTrigger>
        <TooltipContent>{tooltipText}</TooltipContent>
      </Tooltip>

      {open && typeof document !== "undefined"
        ? createPortal(
            <div
              aria-label={t("conversation.content.filterPopoverAria")}
              className="fixed z-[100] w-[min(22rem,calc(100vw-1.5rem))] rounded-2xl border border-theme-card-border/80 bg-theme-card/95 p-3 text-on-surface shadow-[var(--theme-shadow-modal),0_0_26px_rgb(var(--theme-glow)/0.12),inset_0_1px_0_rgb(var(--theme-inset-highlight)/0.18)] backdrop-blur-xl"
              data-content-filter-popover=""
              id={popoverId}
              ref={popoverRef}
              role="dialog"
              style={{ left: position.left, top: position.top }}
            >
              <ConversationContentFilterPanel
                colors={colors}
                contentCardToolbarLimit={limit}
                defaultVisibility={defaultVisibility}
                onOpenCardSettings={
                  onOpenCardSettings ? handleOpenCardSettings : undefined
                }
                onReset={onReset}
                onVisibilityChange={onChange}
                options={options}
                t={t}
                visibility={visibility}
              />
            </div>,
            document.body,
          )
        : null}
    </>
  );
}
