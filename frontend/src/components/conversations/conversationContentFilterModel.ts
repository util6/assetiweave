import type { Translator } from "../../i18n/I18nProvider";
import {
  resolveConversationCardDefaultVisibility,
  type ConversationCardDefaultVisibility,
} from "../../store/settings/contentCardPreferences";
import type { ConversationContentVisibility } from "../../types";
import {
  ANSWER_CONVERSATION_CARD,
  type ConversationCardGroup,
} from "./ConversationCardKindRegistry";

/** Available card types needed to run filter actions and render rows. */
export interface ConversationContentFilterOption {
  count: number;
  group: ConversationCardGroup | null;
  key: string;
  label: string;
}

export interface ConversationContentFilterSummary {
  foldedHiddenCount: number;
  foldedHiddenLabels: string[];
  hasFoldedHidden: boolean;
  hasHidden: boolean;
  hiddenCount: number;
  totalCount: number;
  visibleCount: number;
}

export type ConversationContentFilterAction =
  | { type: "selectAll" }
  | { type: "answerOnly" }
  | { type: "invert" }
  | { type: "isolate"; key: string };

export interface ConversationContentVisibilityChange {
  checked: boolean;
  key: string;
}

/** Localized scope keywords matched by the filter search box. */
export interface ConversationContentScopeKeywords {
  answer: string;
  scoped: string;
  shared: string;
}

/** Search box appears only once the available type list grows past six. */
export const CONVERSATION_CONTENT_FILTER_SEARCH_THRESHOLD = 6;

export function conversationContentScopeKeywords(
  t: Translator,
): ConversationContentScopeKeywords {
  return {
    answer: t("conversation.content.filterScopeKeywordAnswer"),
    scoped: t("conversation.content.filterScopeKeywordScoped"),
    shared: t("conversation.content.filterScopeKeywordShared"),
  };
}

export function isConversationContentVisible(
  visibility: Readonly<ConversationContentVisibility> | null | undefined,
  key: string,
): boolean {
  return visibility?.[key] ?? true;
}

export function summarizeConversationContentFilter({
  foldedOptions = [],
  options,
  visibility,
}: {
  foldedOptions?: readonly ConversationContentFilterOption[];
  options: readonly ConversationContentFilterOption[];
  visibility: Readonly<ConversationContentVisibility> | null | undefined;
}): ConversationContentFilterSummary {
  let visibleCount = 0;
  for (const option of options) {
    if (isConversationContentVisible(visibility, option.key)) visibleCount += 1;
  }
  const totalCount = options.length;
  const foldedHiddenOptions = foldedOptions.filter(
    (option) => !isConversationContentVisible(visibility, option.key),
  );
  const foldedHiddenCount = foldedHiddenOptions.length;
  return {
    foldedHiddenCount,
    foldedHiddenLabels: foldedHiddenOptions.map((option) => option.label),
    hasFoldedHidden: foldedHiddenCount > 0,
    hasHidden: visibleCount < totalCount,
    hiddenCount: totalCount - visibleCount,
    totalCount,
    visibleCount,
  };
}

export function shouldShowConversationContentSearch(
  optionCount: number,
): boolean {
  return optionCount > CONVERSATION_CONTENT_FILTER_SEARCH_THRESHOLD;
}

export function shouldShowConversationContentFoldedSeparator(
  limit: number,
  optionCount: number,
): boolean {
  return (
    Number.isFinite(limit) &&
    Math.floor(limit) > 0 &&
    Math.floor(limit) < optionCount
  );
}

export function conversationContentOptionScope(
  option: ConversationContentFilterOption,
): "answer" | "shared" | "scoped" | null {
  if (option.key === ANSWER_CONVERSATION_CARD.groupKey) return "answer";
  return option.group?.kind ?? null;
}

export function isConversationContentOptionDefaultHidden(
  option: ConversationContentFilterOption,
  defaultVisibility:
    Readonly<ConversationCardDefaultVisibility> | null | undefined,
): boolean {
  return (
    resolveConversationCardDefaultVisibility(
      option.key,
      defaultVisibility,
      option.group,
    ) === false
  );
}

function optionSearchHaystack(
  option: ConversationContentFilterOption,
  scopeKeywords: ConversationContentScopeKeywords,
): string {
  const scope = conversationContentOptionScope(option);
  const group = option.group;
  return [
    option.label,
    option.key,
    group?.groupKey,
    group?.label,
    group?.kind,
    ...(group?.adapterIds ?? []),
    scope ? scopeKeywords[scope] : "",
  ]
    .filter((part): part is string => Boolean(part))
    .join(" ")
    .toLowerCase();
}

/**
 * Filters available card types by label or localized scope keywords. Every
 * whitespace separated keyword must match the label, aggregate key, host
 * adapter id, group key or the caller-provided scope keywords.
 */
export function filterConversationContentOptions<
  Option extends ConversationContentFilterOption,
>(
  options: readonly Option[],
  query: string,
  scopeKeywords: ConversationContentScopeKeywords,
): Option[] {
  const tokens = query.trim().toLowerCase().split(/\s+/).filter(Boolean);
  if (tokens.length === 0) return [...options];
  return options.filter((option) => {
    const haystack = optionSearchHaystack(option, scopeKeywords);
    return tokens.every((token) => haystack.includes(token));
  });
}

export function resolveConversationContentFilterAction(
  action: ConversationContentFilterAction,
  {
    keys,
    visibility,
  }: {
    keys: readonly string[];
    visibility: Readonly<ConversationContentVisibility> | null | undefined;
  },
): Record<string, boolean> {
  const next: Record<string, boolean> = {};
  for (const key of keys) {
    switch (action.type) {
      case "selectAll":
        next[key] = true;
        break;
      case "answerOnly":
        next[key] = key === ANSWER_CONVERSATION_CARD.groupKey;
        break;
      case "invert":
        next[key] = !isConversationContentVisible(visibility, key);
        break;
      case "isolate":
        next[key] = key === action.key;
        break;
    }
  }
  return next;
}

export function diffConversationContentVisibility({
  keys,
  nextVisibility,
  visibility,
}: {
  keys: readonly string[];
  nextVisibility: Readonly<Record<string, boolean>>;
  visibility: Readonly<ConversationContentVisibility> | null | undefined;
}): ConversationContentVisibilityChange[] {
  const changes: ConversationContentVisibilityChange[] = [];
  for (const key of keys) {
    const current = isConversationContentVisible(visibility, key);
    const next = nextVisibility[key] ?? current;
    if (next !== current) changes.push({ checked: next, key });
  }
  return changes;
}

/**
 * Returns only the explicit visibility writes needed to apply a batch or row
 * action to the current effective visibility map.
 */
export function resolveConversationContentFilterChanges(
  action: ConversationContentFilterAction,
  context: {
    keys: readonly string[];
    visibility: Readonly<ConversationContentVisibility> | null | undefined;
  },
): ConversationContentVisibilityChange[] {
  const nextVisibility = resolveConversationContentFilterAction(
    action,
    context,
  );
  return diffConversationContentVisibility({
    keys: context.keys,
    nextVisibility,
    visibility: context.visibility,
  });
}

/**
 * Returns the explicit draft writes needed to restore the global default
 * visibility (resolved per aggregate group, honoring member-key inheritance)
 * for every available option.
 */
export function resolveConversationContentDefaultChanges({
  defaultVisibility,
  options,
  visibility,
}: {
  defaultVisibility:
    Readonly<ConversationCardDefaultVisibility> | null | undefined;
  options: readonly ConversationContentFilterOption[];
  visibility: Readonly<ConversationContentVisibility> | null | undefined;
}): ConversationContentVisibilityChange[] {
  const changes: ConversationContentVisibilityChange[] = [];
  for (const option of options) {
    const next =
      resolveConversationCardDefaultVisibility(
        option.key,
        defaultVisibility,
        option.group,
      ) ?? true;
    if (next !== isConversationContentVisible(visibility, option.key)) {
      changes.push({ checked: next, key: option.key });
    }
  }
  return changes;
}
