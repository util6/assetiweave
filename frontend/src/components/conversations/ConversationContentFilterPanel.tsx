import { ChevronRight, RotateCcw, Search, Settings2 } from "lucide-react";
import { Fragment, useLayoutEffect, useMemo, useState } from "react";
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
import { Input } from "../ui/input";
import { Button } from "../ui/button";
import type { ConversationContentToolbarOption } from "./ConversationToolbarContentChips";
import { ConversationContentFilterRow } from "./ConversationContentFilterRow";
import {
  conversationContentScopeKeywords,
  filterConversationContentOptions,
  resolveConversationContentFilterChanges,
  shouldShowConversationContentFoldedSeparator,
  shouldShowConversationContentSearch,
  summarizeConversationContentFilter,
  type ConversationContentFilterAction,
} from "./conversationContentFilterModel";

function FoldedSeparator({ count, t }: { count: number; t: Translator }) {
  const label = t("conversation.content.filterFoldedSeparator", { count });
  return (
    <div
      aria-label={label}
      className="flex items-center gap-2 px-2 py-1 text-caption text-on-surface-variant"
      role="separator"
    >
      <span
        aria-hidden="true"
        className="h-px min-w-3 flex-1 border-t border-dashed border-theme-card-border/70"
      />
      <span>{label}</span>
      <span
        aria-hidden="true"
        className="h-px min-w-3 flex-1 border-t border-dashed border-theme-card-border/70"
      />
    </div>
  );
}

/**
 * Reusable content-card filter panel body (header count, batch actions,
 * conditional keyword search, ordered rows with optional folded separator and
 * optional settings shortcut). Shared by the anchored toolbar popover (`list`
 * form, folded separator on) and the flat export dialog panel (`grid` form, no
 * Top-N folded separator).
 */
export function ConversationContentFilterPanel({
  colors = DEFAULT_CONVERSATION_CONTENT_CARD_COLORS,
  contentCardToolbarLimit = DEFAULT_CONTENT_CARD_TOOLBAR_LIMIT,
  defaultVisibility,
  foldedSeparator = true,
  layout = "list",
  onOpenCardSettings,
  onReset,
  onVisibleRowCountChange,
  onVisibilityChange,
  options,
  t,
  visibility,
}: {
  colors?: ConversationContentCardColorSettings;
  contentCardToolbarLimit?: number;
  defaultVisibility?: Readonly<ConversationCardDefaultVisibility> | null;
  /** Toolbar-only Top-N separator; the flat export panel opts out. */
  foldedSeparator?: boolean;
  layout?: "list" | "grid";
  onOpenCardSettings?: () => void;
  onReset: () => void;
  onVisibleRowCountChange?: (count: number) => void;
  onVisibilityChange: (type: ConversationContentType, checked: boolean) => void;
  options: readonly ConversationContentToolbarOption[];
  t: Translator;
  visibility: ConversationContentVisibility;
}) {
  const [query, setQuery] = useState("");
  const limit = normalizeContentCardToolbarLimit(contentCardToolbarLimit);
  const keys = useMemo(() => options.map((option) => option.key), [options]);
  const summary = summarizeConversationContentFilter({ options, visibility });
  const showSearch = shouldShowConversationContentSearch(options.length);
  const showFoldedSeparator =
    foldedSeparator &&
    shouldShowConversationContentFoldedSeparator(limit, options.length);

  const scopeKeywords = useMemo(() => conversationContentScopeKeywords(t), [t]);

  const rows = useMemo(() => {
    const indexByKey = new Map(
      options.map((option, index) => [option.key, index]),
    );
    return filterConversationContentOptions(options, query, scopeKeywords).map(
      (option) => ({
        index: indexByKey.get(option.key) ?? 0,
        option,
      }),
    );
  }, [options, query, scopeKeywords]);

  const firstFoldedPosition = showFoldedSeparator
    ? rows.findIndex((row) => row.index >= limit)
    : -1;
  const separatorPosition = firstFoldedPosition > 0 ? firstFoldedPosition : -1;

  useLayoutEffect(() => {
    onVisibleRowCountChange?.(rows.length);
  }, [onVisibleRowCountChange, rows.length]);

  function runAction(action: ConversationContentFilterAction) {
    const changes = resolveConversationContentFilterChanges(action, {
      keys,
      visibility,
    });
    for (const change of changes) {
      onVisibilityChange(change.key, change.checked);
    }
  }

  return (
    <div className="flex min-w-0 flex-col gap-3">
      <div className="flex items-start justify-between gap-3">
        <div className="flex min-w-0 flex-col gap-0.5">
          <h3 className="text-body-md font-semibold text-on-surface">
            {t("conversation.content.filterTitle")}
          </h3>
          <span className="text-caption text-on-surface-variant">
            {t("conversation.content.filterVisibleCount", {
              total: summary.totalCount,
              visible: summary.visibleCount,
            })}
          </span>
        </div>
        <span className="shrink-0 rounded-full border border-theme-control-border/70 bg-theme-control/60 px-2.5 py-0.5 font-mono text-caption tabular-nums text-on-surface-variant">
          {summary.visibleCount}/{summary.totalCount}
        </span>
      </div>

      <div className="flex flex-wrap items-center gap-1.5">
        <Button
          className="h-7 rounded-full px-2.5 text-caption transition-[transform,background-color,border-color,box-shadow,color] duration-200 hover:-translate-y-px active:translate-y-0"
          onClick={() => runAction({ type: "selectAll" })}
          size="sm"
          type="button"
          variant="outline"
        >
          {t("conversation.content.filterSelectAll")}
        </Button>
        <Button
          className="h-7 rounded-full px-2.5 text-caption transition-[transform,background-color,border-color,box-shadow,color] duration-200 hover:-translate-y-px active:translate-y-0"
          onClick={() => runAction({ type: "answerOnly" })}
          size="sm"
          type="button"
          variant="outline"
        >
          {t("conversation.content.filterAnswerOnly")}
        </Button>
        <Button
          className="h-7 rounded-full px-2.5 text-caption transition-[transform,background-color,border-color,box-shadow,color] duration-200 hover:-translate-y-px active:translate-y-0"
          onClick={() => runAction({ type: "invert" })}
          size="sm"
          type="button"
          variant="outline"
        >
          {t("conversation.content.filterInvert")}
        </Button>
        <Button
          className="h-7 rounded-full px-2.5 text-caption text-on-surface-variant transition-[transform,background-color,color] duration-200 hover:-translate-y-px active:translate-y-0"
          onClick={onReset}
          size="sm"
          type="button"
          variant="ghost"
        >
          <RotateCcw aria-hidden="true" size={12} />
          {t("conversation.content.filterRestoreDefault")}
        </Button>
      </div>

      {showSearch ? (
        <div className="relative">
          <Search
            aria-hidden="true"
            className="pointer-events-none absolute top-1/2 left-2.5 size-3.5 -translate-y-1/2 text-outline"
          />
          <Input
            aria-label={t("conversation.content.filterSearchAria")}
            className="h-8 rounded-xl pr-3 pl-8 text-body-sm"
            onChange={(event) => setQuery(event.target.value)}
            placeholder={t("conversation.content.filterSearchPlaceholder")}
            type="search"
            value={query}
          />
        </div>
      ) : null}

      {rows.length === 0 ? (
        <p className="rounded-xl border border-theme-control-border/55 bg-theme-control/40 px-3 py-3 text-center text-body-sm text-on-surface-variant">
          {t("conversation.content.filterSearchEmpty")}
        </p>
      ) : (
        <div
          aria-label={t("conversation.content.filterListAria")}
          className={
            layout === "grid"
              ? "grid max-h-[min(20rem,50vh)] min-w-0 grid-cols-1 content-start gap-1 overflow-y-auto pr-1 sm:grid-cols-2"
              : "flex max-h-[min(20rem,50vh)] min-w-0 flex-col gap-0.5 overflow-y-auto pr-1"
          }
          role="list"
        >
          {rows.map(({ option }, position) => (
            <Fragment key={option.key}>
              {position === separatorPosition ? (
                <FoldedSeparator count={limit} t={t} />
              ) : null}
              <ConversationContentFilterRow
                checked={visibility[option.key] ?? true}
                colors={colors}
                defaultVisibility={defaultVisibility}
                onIsolate={(key) => runAction({ key, type: "isolate" })}
                onToggle={(key, checked) => onVisibilityChange(key, checked)}
                option={option}
                t={t}
              />
            </Fragment>
          ))}
        </div>
      )}

      {onOpenCardSettings ? (
        <>
          <div
            aria-hidden="true"
            className="h-px shrink-0 bg-theme-control-border/55"
          />
          <Button
            className="h-9 w-full justify-between rounded-xl px-2.5 text-body-sm text-on-surface-variant transition-[transform,background-color,color] duration-200 hover:-translate-y-px active:translate-y-0"
            onClick={onOpenCardSettings}
            size="sm"
            type="button"
            variant="ghost"
          >
            <span className="inline-flex min-w-0 items-center gap-2">
              <Settings2 aria-hidden="true" size={15} />
              <span className="min-w-0">
                {t("conversation.content.filterManageSettings")}
              </span>
            </span>
            <ChevronRight aria-hidden="true" size={14} />
          </Button>
        </>
      ) : null}
    </div>
  );
}
