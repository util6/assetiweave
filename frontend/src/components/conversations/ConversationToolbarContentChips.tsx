import clsx from "clsx";
import { useLayoutEffect, useRef, type ReactNode } from "react";
import type { Translator } from "../../i18n/I18nProvider";
import {
  DEFAULT_CONTENT_CARD_TOOLBAR_LIMIT,
  normalizeContentCardOrder,
  normalizeConversationCardGroupKey,
  orderConversationCardGroups,
} from "../../store/settings/contentCardPreferences";
import {
  DEFAULT_CONVERSATION_CONTENT_CARD_COLORS,
  type ConversationContentCardColorSettings,
} from "../../store/settings/settingsSchema";
import type {
  ConversationContentType,
  ConversationContentVisibility,
} from "../../types";
import { ToolbarCluster } from "../common/DataToolbar";
import { TruncatedText } from "../foundation/TruncatedText";
import { Button } from "../ui/button";
import {
  resolveConversationCardColor,
  type ConversationCardGroup,
} from "./ConversationCardKindRegistry";
import {
  conversationCardLabel,
  conversationContentVisibilityKey,
} from "./conversationContentCardHelpers";
import { isConversationContentVisible } from "./conversationContentFilterModel";
import { useConversationContentToolbarOptions } from "./useConversationContentToolbarOptions";

/** One chip/row of the detail toolbar or filter popover. */
export interface ConversationContentToolbarOption {
  /** Aggregate visibility key: `answer`, a group key, or an undeclared key. */
  key: string;
  label: string;
  group: ConversationCardGroup | null;
  /** Number of cards of this aggregate type in the current scope. */
  count: number;
}

type CandidateKind = "answer" | "shared" | "scoped" | "leftover";

interface ToolbarOptionCandidate extends ConversationContentToolbarOption {
  kind: CandidateKind;
}

/**
 * Builds the aggregate content options present in the current scope, sorted
 * with the global card order: saved custom order first, then `answer`, shared
 * groups, scoped groups and finally undeclared leftovers by key.
 */
export function conversationContentToolbarOptions({
  answerLabel,
  contentCardOrder,
  contentTypeCounts,
  groups,
  t,
}: {
  answerLabel: string;
  contentCardOrder?: readonly string[] | null;
  contentTypeCounts: Readonly<Record<string, number>>;
  groups: readonly ConversationCardGroup[];
  t: Translator;
}): ConversationContentToolbarOption[] {
  const rawTypes = new Set<string>();
  const countsByKey = new Map<string, number>();
  for (const [type, count] of Object.entries(contentTypeCounts)) {
    if (!Number.isFinite(count) || count <= 0) continue;
    rawTypes.add(type);
    const visibilityKey = conversationContentVisibilityKey(type);
    countsByKey.set(
      visibilityKey,
      (countsByKey.get(visibilityKey) ?? 0) + count,
    );
  }

  const covered = new Set<string>();
  const candidates: ToolbarOptionCandidate[] = [];

  if (countsByKey.has("answer")) {
    candidates.push({
      key: "answer",
      label: answerLabel,
      group: null,
      count: countsByKey.get("answer") ?? 0,
      kind: "answer",
    });
    covered.add("answer");
  }

  for (const group of groups) {
    let count = countsByKey.get(group.groupKey) ?? 0;
    let inScope = countsByKey.has(group.groupKey);

    const countedMemberKeys = new Set<string>([group.groupKey]);
    for (const memberId of group.memberIds) {
      const memberKey = conversationContentVisibilityKey(memberId);
      if (countedMemberKeys.has(memberKey)) continue;
      if (rawTypes.has(memberId) || countsByKey.has(memberKey)) {
        inScope = true;
        count += countsByKey.get(memberKey) ?? 0;
        countedMemberKeys.add(memberKey);
      }
    }

    if (!inScope) continue;
    candidates.push({
      key: group.groupKey,
      label: group.displayLabel,
      group,
      count,
      kind: group.kind,
    });
    covered.add(group.groupKey);
    for (const memberId of group.memberIds) {
      covered.add(memberId);
      covered.add(conversationContentVisibilityKey(memberId));
    }
  }

  for (const key of [...countsByKey.keys()].sort()) {
    if (covered.has(key)) continue;
    candidates.push({
      key,
      label: conversationCardLabel(key, t),
      group: null,
      count: countsByKey.get(key) ?? 0,
      kind: "leftover",
    });
    covered.add(key);
  }

  return orderToolbarOptionCandidates(candidates, contentCardOrder);
}

function orderToolbarOptionCandidates(
  candidates: readonly ToolbarOptionCandidate[],
  contentCardOrder: readonly string[] | null | undefined,
): ConversationContentToolbarOption[] {
  const byNormalizedKey = new Map<string, ToolbarOptionCandidate>();
  for (const candidate of candidates) {
    const normalizedKey = normalizeConversationCardGroupKey(candidate.key);
    if (!byNormalizedKey.has(normalizedKey)) {
      byNormalizedKey.set(normalizedKey, candidate);
    }
  }

  const ordered: ToolbarOptionCandidate[] = [];
  const used = new Set<string>();
  for (const key of normalizeContentCardOrder(contentCardOrder ?? [])) {
    const candidate = byNormalizedKey.get(key);
    if (!candidate || used.has(key)) continue;
    ordered.push(candidate);
    used.add(key);
  }

  const remaining = [...byNormalizedKey.entries()]
    .filter(([normalizedKey]) => !used.has(normalizedKey))
    .map(([, candidate]) => candidate);
  const registered = remaining.filter(
    (candidate) => candidate.kind !== "leftover",
  );
  const registeredEntries: {
    candidate: ToolbarOptionCandidate;
    groupKey: string;
    kind: "shared" | "scoped";
  }[] = registered.map((candidate) => ({
    candidate,
    groupKey: candidate.key,
    kind: candidate.kind === "shared" ? "shared" : "scoped",
  }));
  const orderedRegistered = orderConversationCardGroups(
    registeredEntries,
    [],
  ).map((entry) => entry.candidate);
  const leftovers = remaining
    .filter((candidate) => candidate.kind === "leftover")
    .sort((left, right) => left.key.localeCompare(right.key));

  return [...ordered, ...orderedRegistered, ...leftovers].map(
    ({ kind: _kind, ...option }) => option,
  );
}

/**
 * Deterministic Top-N truncation: inline the first `limit` options and fold
 * the rest; with fewer or equal options show all; with `limit = 0` hide every
 * inline chip (only the filter trigger remains).
 */
export function truncateConversationContentOptions<Option>(
  orderedOptions: readonly Option[],
  limit: number,
): { inlineOptions: Option[]; foldedOptions: Option[] } {
  const safeLimit = Number.isFinite(limit) ? Math.max(0, Math.floor(limit)) : 0;
  if (safeLimit === 0) {
    return { inlineOptions: [], foldedOptions: [...orderedOptions] };
  }
  if (orderedOptions.length <= safeLimit) {
    return { inlineOptions: [...orderedOptions], foldedOptions: [] };
  }
  return {
    inlineOptions: orderedOptions.slice(0, safeLimit),
    foldedOptions: orderedOptions.slice(safeLimit),
  };
}

export function ConversationContentChip({
  checked,
  colors,
  count,
  group,
  label,
  onToggle,
  optionKey,
  t,
}: {
  checked: boolean;
  colors: ConversationContentCardColorSettings;
  count: number;
  group: ConversationCardGroup | null;
  label: string;
  onToggle: (type: ConversationContentType, checked: boolean) => void;
  optionKey: string;
  t: Translator;
}) {
  const accentColor = resolveConversationCardColor(optionKey, colors, group);

  return (
    <Button
      aria-checked={checked}
      aria-label={t("conversation.content.chipToggleAria", {
        count,
        type: label,
      })}
      className={clsx(
        "h-8 max-w-[13rem] shrink-0 gap-1.5 rounded-full border px-2.5 text-body-sm font-medium transition-[transform,background-color,border-color,box-shadow,color,opacity] duration-200 hover:-translate-y-px active:translate-y-0",
        checked
          ? "text-on-surface shadow-[inset_0_1px_0_rgb(var(--theme-inset-highlight)/0.24)]"
          : "border-theme-card-border/55 bg-transparent text-on-surface-variant opacity-75 hover:bg-theme-control/35 hover:opacity-100",
      )}
      data-content-chip-key={optionKey}
      onClick={() => onToggle(optionKey, !checked)}
      role="switch"
      size="sm"
      style={
        checked
          ? {
              backgroundColor: `${accentColor}1f`,
              borderColor: `${accentColor}73`,
            }
          : undefined
      }
      type="button"
      variant="ghost"
    >
      <span
        aria-hidden="true"
        className={clsx(
          "size-2.5 shrink-0 rounded-full",
          checked ? "" : "border-2 bg-transparent",
        )}
        style={
          checked
            ? {
                backgroundColor: accentColor,
                boxShadow: `0 0 0 2px ${accentColor}40`,
              }
            : { borderColor: accentColor }
        }
      />
      <TruncatedText
        className="max-w-[8rem] min-w-0 text-body-sm font-medium"
        lines={1}
        tooltip={t("conversation.content.chipTooltip", {
          count,
          type: label,
        })}
      >
        {label}
      </TruncatedText>
      <span
        aria-hidden="true"
        className={clsx(
          "inline-flex min-w-4 shrink-0 items-center justify-center rounded-full px-1 font-mono text-[10px] leading-none tabular-nums",
          checked
            ? "bg-theme-control/70 text-on-surface"
            : "bg-theme-control/45 text-on-surface-variant",
        )}
      >
        {count}
      </span>
    </Button>
  );
}

export function ConversationToolbarContentChips({
  contentCardColors = DEFAULT_CONVERSATION_CONTENT_CARD_COLORS,
  contentCardOrder,
  contentCardToolbarLimit = DEFAULT_CONTENT_CARD_TOOLBAR_LIMIT,
  contentTypeCounts,
  filterTrigger,
  noScroll = false,
  onChange,
  onMeasureChipWidth,
  t,
  visibility,
}: {
  contentCardColors?: ConversationContentCardColorSettings;
  contentCardOrder?: readonly string[] | null;
  contentCardToolbarLimit?: number;
  contentTypeCounts: Readonly<Record<string, number>>;
  /** 可选筛选器触发入口插槽，由后续筛选器浮层挂载消费。 */
  filterTrigger?: ReactNode;
  noScroll?: boolean;
  onChange: (type: ConversationContentType, checked: boolean) => void;
  onMeasureChipWidth?: (key: string, width: number) => void;
  t: Translator;
  visibility: ConversationContentVisibility;
}) {
  const chipNodeRefs = useRef<Map<string, HTMLSpanElement>>(new Map());
  const { hasOptions, options } = useConversationContentToolbarOptions({
    contentCardOrder,
    contentTypeCounts,
    t,
  });

  const { inlineOptions } = truncateConversationContentOptions(
    options,
    contentCardToolbarLimit,
  );

  useLayoutEffect(() => {
    if (!onMeasureChipWidth) return;
    for (const option of inlineOptions) {
      const node = chipNodeRefs.current.get(option.key);
      if (!node) continue;
      const width = Math.round(node.getBoundingClientRect().width);
      if (width > 0) {
        onMeasureChipWidth(option.key, width);
      }
    }
  }, [inlineOptions, onMeasureChipWidth]);

  if (!hasOptions) return null;
  if (inlineOptions.length === 0 && !filterTrigger) return null;

  return (
    <ToolbarCluster
      ariaLabel={t("conversation.content.filterAria")}
      className="justify-start"
      noScroll={noScroll}
    >
      {filterTrigger ?? null}
      {filterTrigger && inlineOptions.length > 0 ? (
        <span
          aria-hidden="true"
          className="mx-0.5 h-5 w-px shrink-0 bg-theme-card-border/55"
        />
      ) : null}
      {inlineOptions.map((option) => (
        <span
          className="inline-flex shrink-0 items-center"
          key={option.key}
          ref={(node) => {
            if (node) {
              chipNodeRefs.current.set(option.key, node);
            } else {
              chipNodeRefs.current.delete(option.key);
            }
          }}
        >
          <ConversationContentChip
            checked={isConversationContentVisible(visibility, option.key)}
            colors={contentCardColors}
            count={option.count}
            group={option.group}
            label={option.label}
            onToggle={onChange}
            optionKey={option.key}
            t={t}
          />
        </span>
      ))}
    </ToolbarCluster>
  );
}
