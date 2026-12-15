import clsx from "clsx";
import { ListFilter } from "lucide-react";
import { useId, useState } from "react";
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
import { useAnchoredPopover } from "../common/useAnchoredPopover";
import { Button } from "../ui/button";
import { Tooltip, TooltipContent, TooltipTrigger } from "../ui/tooltip";
import { ConversationContentFilterPanel } from "./ConversationContentFilterPanel";
import { summarizeConversationContentFilter } from "./conversationContentFilterModel";
import { truncateConversationContentOptions } from "./ConversationToolbarContentChips";
import { useConversationContentToolbarOptions } from "./useConversationContentToolbarOptions";

const POPOVER_WIDTH = 352;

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
  const { hasOptions, options } = useConversationContentToolbarOptions({
    contentCardOrder,
    contentTypeCounts,
    t,
  });
  const [visibleRowCount, setVisibleRowCount] = useState(options.length);
  const { open, position, popoverRef, setOpen, toggle, triggerRef } =
    useAnchoredPopover({
      ignoreScrollInsidePopover: true,
      repositionKey: `${options.length}:${visibleRowCount}`,
      width: POPOVER_WIDTH,
    });
  const popoverId = useId();

  const limit = normalizeContentCardToolbarLimit(contentCardToolbarLimit);
  const { foldedOptions } = truncateConversationContentOptions(options, limit);
  const summary = summarizeConversationContentFilter({
    foldedOptions,
    options,
    visibility,
  });

  if (!hasOptions) return null;

  const tooltipText = summary.hasFoldedHidden
    ? t("conversation.content.filterFoldedHiddenTooltip", {
        count: summary.foldedHiddenCount,
        types: summary.foldedHiddenLabels.join(
          t("conversation.content.filterListSeparator"),
        ),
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
            onClick={toggle}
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
              className="fixed z-[100] rounded-2xl border border-theme-card-border/80 bg-theme-card/95 p-3 text-on-surface shadow-[var(--theme-shadow-modal),0_0_26px_rgb(var(--theme-glow)/0.12),inset_0_1px_0_rgb(var(--theme-inset-highlight)/0.18)] backdrop-blur-xl"
              data-content-filter-popover=""
              id={popoverId}
              ref={popoverRef}
              role="dialog"
              style={{
                left: position.left,
                top: position.top,
                width: position.width,
              }}
            >
              <ConversationContentFilterPanel
                colors={colors}
                contentCardToolbarLimit={limit}
                defaultVisibility={defaultVisibility}
                onOpenCardSettings={
                  onOpenCardSettings ? handleOpenCardSettings : undefined
                }
                onReset={onReset}
                onVisibleRowCountChange={setVisibleRowCount}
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
