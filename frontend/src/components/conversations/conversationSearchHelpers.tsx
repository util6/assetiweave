import { type CSSProperties, type ReactNode } from "react";
import { Loader2, Search } from "lucide-react";
import clsx from "clsx";

import type { Translator } from "../../i18n/I18nProvider";
import { cn } from "../../lib/utils";
import { TruncatedText } from "../foundation/TruncatedText";
import type {
  ConversationCardKindDefinition,
  ConversationCardRenderer,
  ConversationSearchCardType,
  ConversationSearchHit,
} from "../../types";
import {
  normalizeContentCardOrder,
  normalizeConversationCardGroupKey,
  orderConversationCardGroups,
} from "../../store/settings/contentCardPreferences";
import type { ConversationContentCardColorSettings } from "../../store/settings/settingsSchema";
import { conversationCardLabel } from "./ConversationContentCards";
import {
  ANSWER_CONVERSATION_CARD,
  type ConversationCardGroup,
  ConversationCardGroupIcon,
  ConversationCardKindIcon,
  conversationCardGroupKeyFor,
  isAnswerConversationCardKind,
  resolveConversationCardColor,
  useConversationCardKindRegistry,
} from "./ConversationCardKindRegistry";

export interface ConversationSearchAppChipMeta {
  accentColor?: string | null;
  name: string;
}

export function getHitKey(hit: ConversationSearchHit): string {
  return `${hit.session.id}-${hit.block_id}-${hit.turn_id}-${hit.part_id ?? ""}`;
}

/** Semantic role carried by a hit, either explicit or read from the registry. */
function hitSemanticRole(
  hit: Pick<ConversationSearchHit, "card_type"> & {
    semantic_role?: string | null;
  },
  definitions?: ReadonlyMap<string, ConversationCardKindDefinition>,
): string | null {
  return (
    hit.semantic_role ?? definitions?.get(hit.card_type)?.semantic_role ?? null
  );
}

/**
 * Aggregate card key of a search hit: the fixed `answer` skeleton, or the
 * shared/scoped group key resolved from semantic role / id tail.
 */
export function conversationSearchHitGroupKey(
  hit: Pick<ConversationSearchHit, "card_type"> & {
    semantic_role?: string | null;
    session?: { adapter_id?: string | null } | null;
  },
  definitions?: ReadonlyMap<string, ConversationCardKindDefinition>,
): string {
  const semanticRole = hitSemanticRole(hit, definitions);
  return isAnswerConversationCardKind(hit.card_type, semanticRole)
    ? "answer"
    : conversationCardGroupKeyFor(
        hit.card_type,
        semanticRole,
        hit.session?.adapter_id,
      );
}

export type ConversationSearchChipKind =
  "prompt" | "answer" | "shared" | "scoped";

export interface ConversationSearchFilterChip {
  /** Aggregate key: `prompt`, `answer`, a shared key, or a scoped key. */
  key: string;
  kind: ConversationSearchChipKind;
  label: string;
  count: number;
  iconHint: string | null;
  renderer: ConversationCardRenderer;
  /** Raw card ids this chip selects; a `shared` chip selects via its key. */
  memberIds: string[];
  active: boolean;
  /** Registry group backing the color/icon slot, when the registry knows it. */
  group: ConversationCardGroup | null;
}

export interface ConversationSearchFilterChipOptions {
  availableCardKinds: string[];
  /** Global card order; sorts every chip after the fixed `Prompt` slot. */
  contentCardOrder?: readonly string[] | null;
  countByKind: ReadonlyMap<string, number>;
  definitions?: ReadonlyMap<string, ConversationCardKindDefinition>;
  groups?: ConversationCardGroup[];
  includePrompts: boolean;
  promptHitCount: number;
  selectedCardKinds: string[];
  selectedSemanticRoles: string[];
  t: Translator;
}

function chipMembersForGroup(
  group: ConversationCardGroup | null,
  rawIds: string[],
): string[] {
  if (!group) return rawIds;
  const declared = group.memberIds.filter((id) => rawIds.includes(id));
  return declared.length > 0 ? declared : rawIds;
}

/**
 * Unified filter chips: the fixed search-only `Prompt` slot first, followed
 * by the sortable `Answer` skeleton, shared aggregates and single-host
 * aggregates ordered by the global `contentCardOrder` (default order fallback).
 */
export function buildConversationSearchFilterChips({
  availableCardKinds,
  contentCardOrder,
  countByKind,
  definitions,
  groups = [],
  includePrompts,
  promptHitCount,
  selectedCardKinds,
  selectedSemanticRoles,
  t,
}: ConversationSearchFilterChipOptions): ConversationSearchFilterChip[] {
  const promptChip: ConversationSearchFilterChip = {
    active: includePrompts,
    count: promptHitCount,
    group: null,
    iconHint: null,
    key: "prompt",
    kind: "prompt",
    label: t("conversation.search.card.prompt"),
    memberIds: ["prompt"],
    renderer: "plain",
  };
  const answerChip: ConversationSearchFilterChip = {
    active:
      selectedCardKinds.includes(ANSWER_CONVERSATION_CARD.groupKey) ||
      selectedSemanticRoles.includes(ANSWER_CONVERSATION_CARD.groupKey),
    count: countByKind.get(ANSWER_CONVERSATION_CARD.groupKey) ?? 0,
    group: null,
    iconHint: ANSWER_CONVERSATION_CARD.iconHint,
    key: ANSWER_CONVERSATION_CARD.groupKey,
    kind: "answer",
    label: conversationCardLabel(ANSWER_CONVERSATION_CARD.groupKey, t),
    memberIds: [ANSWER_CONVERSATION_CARD.groupKey],
    renderer: ANSWER_CONVERSATION_CARD.renderer,
  };

  const rawIdsByKey = new Map<string, string[]>();
  for (const kind of availableCardKinds) {
    if (!kind || kind === "prompt") continue;
    const definition = definitions?.get(kind);
    if (isAnswerConversationCardKind(kind, definition?.semantic_role)) continue;
    const key = conversationCardGroupKeyFor(kind, definition?.semantic_role);
    const bucket = rawIdsByKey.get(key);
    if (bucket) bucket.push(kind);
    else rawIdsByKey.set(key, [kind]);
  }

  const registeredChips: ConversationSearchFilterChip[] = [answerChip];
  const undeclaredChips: ConversationSearchFilterChip[] = [];
  for (const [key, rawIds] of rawIdsByKey) {
    const group =
      groups.find((candidate) => candidate.groupKey === key) ?? null;
    const memberIds = chipMembersForGroup(group, rawIds);
    const definition =
      definitions?.get(memberIds[0] ?? key) ?? definitions?.get(key);
    const kind = group?.kind ?? "scoped";
    const chip: ConversationSearchFilterChip = {
      active:
        kind === "shared"
          ? selectedSemanticRoles.includes(key)
          : memberIds.every((id) => selectedCardKinds.includes(id)),
      count: countByKind.get(key) ?? 0,
      group,
      iconHint: group?.iconHint ?? definition?.icon_hint ?? null,
      key,
      kind,
      label:
        group?.displayLabel ??
        definition?.label ??
        conversationCardLabel(key, t),
      memberIds,
      renderer:
        group?.primaryRenderer ?? definition?.default_renderer ?? "plain",
    };
    if (group) registeredChips.push(chip);
    else undeclaredChips.push(chip);
  }

  const allSortable = [...registeredChips, ...undeclaredChips];
  const byNormalizedKey = new Map<string, ConversationSearchFilterChip>();
  for (const chip of allSortable) {
    const normalizedKey = normalizeConversationCardGroupKey(chip.key);
    if (!byNormalizedKey.has(normalizedKey)) {
      byNormalizedKey.set(normalizedKey, chip);
    }
  }

  const customOrdered: ConversationSearchFilterChip[] = [];
  const used = new Set<string>();
  for (const key of normalizeContentCardOrder(contentCardOrder ?? [])) {
    const chip = byNormalizedKey.get(key);
    if (!chip || used.has(key)) continue;
    customOrdered.push(chip);
    used.add(key);
  }

  const remainingRegistered = orderConversationCardGroups(
    registeredChips
      .filter((chip) => !used.has(normalizeConversationCardGroupKey(chip.key)))
      .map((chip) => ({
        chip,
        groupKey: chip.key,
        kind:
          chip.kind === "shared" ? ("shared" as const) : ("scoped" as const),
      })),
    [],
  ).map((entry) => entry.chip);

  const remainingUndeclared = undeclaredChips
    .filter((chip) => !used.has(normalizeConversationCardGroupKey(chip.key)))
    .sort((left, right) => left.key.localeCompare(right.key));

  return [
    promptChip,
    ...customOrdered,
    ...remainingRegistered,
    ...remainingUndeclared,
  ];
}

/**
 * Highlights matches in text according to Tantivy highlight_segments or fallback query matching.
 */
export function renderHitSnippet(
  hit: ConversationSearchHit,
  query: string,
): ReactNode {
  if (hit.highlight_segments && hit.highlight_segments.length > 0) {
    return hit.highlight_segments.map((segment, idx) =>
      segment.matched ? (
        <mark
          className="rounded-md bg-primary/25 px-1 py-0.5 font-semibold text-primary shadow-[0_0_10px_rgb(var(--theme-glow)/0.15)]"
          key={idx}
        >
          {segment.text}
        </mark>
      ) : (
        segment.text
      ),
    );
  }
  return highlightMatch(hit.snippet, query);
}

export function highlightMatch(text: string, query: string): ReactNode {
  if (!query || !query.trim()) return text;
  const trimmed = query.trim();
  const escaped = trimmed.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  const regex = new RegExp(`(${escaped})`, "gi");
  const parts = text.split(regex);
  if (parts.length === 1) return text;
  return parts.map((part, idx) =>
    regex.test(part) ? (
      <mark
        className="rounded-md bg-primary/25 px-1 py-0.5 font-semibold text-primary shadow-[0_0_10px_rgb(var(--theme-glow)/0.15)]"
        key={idx}
      >
        {part}
      </mark>
    ) : (
      part
    ),
  );
}

export function SearchHitMetaChip({
  accentColor,
  className = "",
  label,
}: {
  accentColor?: string | null;
  className?: string;
  label: string;
}) {
  return (
    <TruncatedText
      className={cn(
        "h-5 max-w-full rounded-md border border-theme-control-border bg-theme-control/80 px-2 text-code-xs font-medium leading-[18px] text-on-surface-variant shadow-[var(--theme-shadow-control-inset)]",
        className,
      )}
      inline
      style={
        accentColor ? searchHitMetaChipAccentStyle(accentColor) : undefined
      }
    >
      {label}
    </TruncatedText>
  );
}

function searchHitMetaChipAccentStyle(accentColor: string): CSSProperties {
  return {
    backgroundColor: `${accentColor}18`,
    borderColor: `${accentColor}44`,
    color: accentColor,
  };
}

export function ConversationSearchFilterChipButton({
  chip,
  colors,
  disabled = false,
  onToggle,
}: {
  chip: ConversationSearchFilterChip;
  colors: ConversationContentCardColorSettings;
  disabled?: boolean;
  onToggle: (chip: ConversationSearchFilterChip) => void;
}) {
  const palette = searchCardTypePalette(chip.key, colors, chip.group);
  const active = chip.active;

  return (
    <button
      aria-label={chip.label}
      aria-pressed={active}
      className={clsx(
        "inline-flex h-7 shrink-0 items-center gap-1.5 rounded-full border px-2.5 text-caption font-medium transition-[transform,background-color,border-color,box-shadow,color] duration-150 hover:-translate-y-px active:translate-y-0 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/55 disabled:cursor-default",
        active
          ? "shadow-sm"
          : "border-theme-control-border/80 bg-theme-control/70 text-on-surface-variant hover:bg-theme-control-hover hover:text-on-surface",
      )}
      data-search-filter-channel={
        chip.kind === "shared" ? "semantic_roles" : "card_kinds"
      }
      data-search-filter-chip={chip.key}
      disabled={disabled}
      onClick={() => onToggle(chip)}
      style={{
        backgroundColor: active ? palette.backgroundColor : undefined,
        borderColor: active ? palette.borderColor : undefined,
        color: active ? palette.accentColor : undefined,
      }}
      type="button"
    >
      {chip.kind === "prompt" ? (
        <span
          className="size-2 rounded-full"
          style={{ backgroundColor: palette.accentColor }}
        />
      ) : chip.group ? (
        <ConversationCardGroupIcon group={chip.group} size={13} />
      ) : (
        <ConversationCardKindIcon
          iconHint={chip.iconHint}
          kind={chip.key}
          renderer={chip.renderer}
          size={13}
        />
      )}
      <span>{chip.label}</span>
      {chip.count > 0 ? (
        <span
          aria-hidden="true"
          className={`ml-0.5 inline-flex min-w-4 items-center justify-center rounded-full px-1 text-[10px] font-mono leading-none ${
            active ? "" : "bg-theme-control-border/25 text-on-surface-variant"
          }`}
          style={
            active
              ? {
                  backgroundColor: palette.borderColor,
                  color: palette.accentColor,
                }
              : undefined
          }
        >
          {chip.count}
        </span>
      ) : null}
    </button>
  );
}

/** Hit badge: aggregate color slot, no host prefix (the hit row already names the host). */
export function SearchCardTypeBadge({
  cardType,
  colors,
  t,
}: {
  cardType: ConversationSearchCardType;
  colors: ConversationContentCardColorSettings;
  t: Translator;
}) {
  const { definitions, groups } = useConversationCardKindRegistry();
  const definition = definitions.get(cardType);
  const groupKey = conversationSearchHitGroupKey(
    { card_type: cardType, semantic_role: definition?.semantic_role ?? null },
    definitions,
  );
  const group =
    groups.find((candidate) => candidate.groupKey === groupKey) ?? null;
  const palette = searchCardTypePalette(groupKey, colors, group);
  const label =
    group?.label ??
    definition?.label ??
    conversationSearchCardTypeLabel(groupKey, t);

  return (
    <span
      className="inline-flex shrink-0 items-center gap-1 rounded-full border px-2 py-0.5 text-caption font-medium"
      data-search-card-type-badge={cardType}
      style={{
        backgroundColor: palette.backgroundColor,
        borderColor: palette.borderColor,
        color: palette.accentColor,
      }}
    >
      {cardType === "prompt" ? (
        <span
          className="size-1.5 rounded-full"
          style={{ backgroundColor: palette.accentColor }}
        />
      ) : group ? (
        <ConversationCardGroupIcon group={group} size={11} />
      ) : (
        <ConversationCardKindIcon
          iconHint={definition?.icon_hint}
          kind={cardType}
          renderer={definition?.default_renderer ?? "plain"}
          size={11}
        />
      )}
      <span>{label}</span>
    </span>
  );
}

export function searchCardTypePalette(
  cardType: ConversationSearchCardType,
  colors: ConversationContentCardColorSettings,
  group?: ConversationCardGroup | null,
) {
  if (cardType === "prompt") {
    return {
      accentColor: "rgb(var(--color-primary-strong))",
      backgroundColor: "rgb(var(--color-primary-strong) / 0.12)",
      borderColor: "rgb(var(--color-primary-strong) / 0.42)",
    };
  }
  const accentColor = resolveConversationCardColor(cardType, colors, group);
  return {
    accentColor,
    backgroundColor: hexWithAlpha(accentColor, "18"),
    borderColor: hexWithAlpha(accentColor, "66"),
  };
}

function hexWithAlpha(hexColor: string, alpha: string) {
  return `${hexColor}${alpha}`;
}

export function conversationSearchCardTypeLabel(
  cardType: ConversationSearchCardType,
  t: Translator,
) {
  if (cardType === "prompt") {
    return t("conversation.search.card.prompt");
  }
  return conversationCardLabel(cardType, t);
}

export function formatRelativeTime(isoString?: string | null): string {
  if (!isoString) return "";
  try {
    const timestamp = new Date(isoString).getTime();
    if (Number.isNaN(timestamp)) return "";
    const diff = Math.floor((Date.now() - timestamp) / 1000);
    if (diff < 60) return "刚刚";
    if (diff < 3600) return `${Math.floor(diff / 60)}分钟前`;
    if (diff < 86400) return `${Math.floor(diff / 3600)}小时前`;
    if (diff < 86400 * 30) return `${Math.floor(diff / 86400)}天前`;
    const date = new Date(timestamp);
    return `${date.getFullYear()}-${String(date.getMonth() + 1).padStart(2, "0")}-${String(date.getDate()).padStart(2, "0")}`;
  } catch {
    return "";
  }
}

/**
 * Hit visibility filter.
 *
 * `selectedSemanticRoles` carries the shared aggregate keys and
 * `selectedCardKinds` carries the scoped raw card ids, so a hit survives when
 * either channel matches. The two channels are a union: selecting one shared
 * and one host-only chip must keep both families visible.
 */
export function filterVisibleConversationSearchHits(
  hits: ConversationSearchHit[],
  options: {
    adapterId?: string | null;
    definitions?: ReadonlyMap<string, ConversationCardKindDefinition>;
    includePrompts: boolean;
    selectedCardKinds: string[];
    selectedSemanticRoles: string[];
  },
): ConversationSearchHit[] {
  const {
    adapterId,
    definitions,
    includePrompts,
    selectedCardKinds,
    selectedSemanticRoles,
  } = options;
  const scopedIds = new Set(selectedCardKinds);
  const sharedKeys = new Set(selectedSemanticRoles);
  const hasSelection = scopedIds.size > 0 || sharedKeys.size > 0;

  return hits.filter((hit) => {
    if (adapterId && hit.session.adapter_id !== adapterId) {
      return false;
    }
    if (hit.card_type === "prompt") return includePrompts;
    if (!hasSelection) return true;

    const semanticRole = hitSemanticRole(hit, definitions);
    const groupKey = conversationSearchHitGroupKey(hit, definitions);
    return (
      scopedIds.has(hit.card_type) ||
      scopedIds.has(groupKey) ||
      sharedKeys.has(groupKey) ||
      Boolean(semanticRole && sharedKeys.has(semanticRole))
    );
  });
}

/** Hit counts keyed by aggregate key, so a shared kind reports the host sum. */
export function countHitsByKind(
  hits: ConversationSearchHit[],
  definitions?: ReadonlyMap<string, ConversationCardKindDefinition>,
): {
  promptHitCount: number;
  countByKind: Map<string, number>;
} {
  const countByKind = new Map<string, number>();
  let promptHitCount = 0;
  for (const h of hits) {
    if (h.card_type === "prompt") {
      promptHitCount++;
      continue;
    }
    const groupKey = conversationSearchHitGroupKey(h, definitions);
    countByKind.set(groupKey, (countByKind.get(groupKey) ?? 0) + 1);
  }
  return { promptHitCount, countByKind };
}

/**
 * Trigger component for mounting on the toolbar to open the search modal.
 */
export function ConversationSearchTrigger({
  activeQuery,
  className,
  disabled = false,
  onClick,
  placeholder,
  resultCount,
  resultCountLabel,
  searching = false,
  searchingLabel = "搜索中…",
  searchingQuery,
  shortcut = "⌘K",
}: {
  activeQuery?: string;
  className?: string;
  disabled?: boolean;
  onClick: () => void;
  placeholder: string;
  resultCount?: number | null;
  resultCountLabel?: string;
  searching?: boolean;
  searchingLabel?: string;
  searchingQuery?: string;
  shortcut?: string;
}) {
  const effectiveQuery = searching
    ? searchingQuery?.trim() || activeQuery?.trim() || ""
    : activeQuery?.trim() || "";
  const displayLabel = effectiveQuery || placeholder;
  const showResultBadge =
    !searching && Boolean(effectiveQuery) && resultCount != null;

  return (
    <button
      aria-label={placeholder}
      className={clsx(
        "group flex h-10 min-w-0 max-w-[14.5rem] shrink-0 items-center justify-between gap-2.5 rounded-2xl border border-theme-control-border/80 bg-theme-control/70 px-3 text-left text-body-sm text-outline shadow-[var(--theme-shadow-control-inset)] backdrop-blur-md transition-[transform,border-color,background-color,box-shadow,color] duration-200 hover:-translate-y-px hover:border-primary/50 hover:bg-theme-control/95 hover:text-on-surface active:translate-y-0 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/55 disabled:cursor-not-allowed disabled:opacity-60",
        searching && "border-primary/45 bg-primary/8 text-on-surface",
        className,
      )}
      disabled={disabled}
      onClick={onClick}
      type="button"
    >
      <div className="flex min-w-0 items-center gap-2">
        {searching ? (
          <Loader2 className="size-4 shrink-0 animate-spin text-status-update" />
        ) : (
          <Search className="size-4 shrink-0 transition-colors group-hover:text-primary" />
        )}
        <TruncatedText
          className={clsx(
            "font-medium",
            effectiveQuery ? "text-on-surface" : "text-outline",
          )}
        >
          {displayLabel}
        </TruncatedText>
      </div>
      <div className="flex shrink-0 items-center gap-1.5">
        {searching ? (
          <span className="inline-flex items-center rounded-full bg-status-update/15 px-2 py-0.5 text-[11px] font-semibold text-status-update">
            {searchingLabel}
          </span>
        ) : showResultBadge ? (
          <span className="inline-flex items-center rounded-full bg-primary/15 px-2 py-0.5 text-[11px] font-semibold text-primary">
            {resultCountLabel ?? `${resultCount} 个结果`}
          </span>
        ) : null}
        {shortcut ? (
          <kbd className="hidden shrink-0 items-center rounded-lg border border-theme-control-border bg-theme-control px-2 py-0.5 font-mono text-[11px] font-medium text-on-surface-variant group-hover:border-primary/30 group-hover:text-primary sm:inline-flex shadow-sm">
            {shortcut}
          </kbd>
        ) : null}
      </div>
    </button>
  );
}
