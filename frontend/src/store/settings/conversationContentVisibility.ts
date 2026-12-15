import {
  effectiveConversationCardVisibility,
  normalizeConversationCardGroupKey,
} from "./contentCardPreferences";
import type { ConversationContentVisibility } from "../../types";

export interface ConversationContentVisibilityGroup {
  groupKey: string;
  memberIds?: readonly string[];
}

/**
 * Derives the effective browse-state visibility map from the persisted global
 * defaults and the current window's explicit overrides:
 * `overrides[key] ?? defaultValue(key, group) ?? true`.
 *
 * The result covers the `answer` skeleton, every registered group, the keys
 * present in the current scope (`extraKeys`) and every explicit override, so
 * default-hidden types are already `false` on the very first render.
 */
export function buildEffectiveContentVisibility({
  defaultVisibility,
  extraKeys = [],
  groups = [],
  overrides,
}: {
  defaultVisibility?: Readonly<Record<string, boolean>> | null;
  extraKeys?: Iterable<string>;
  groups?: readonly ConversationContentVisibilityGroup[];
  overrides?: Readonly<Record<string, boolean>> | null;
}): ConversationContentVisibility {
  const groupByKey = new Map<string, ConversationContentVisibilityGroup>();
  const groupByMember = new Map<string, ConversationContentVisibilityGroup>();

  for (const group of groups) {
    const key = normalizeConversationCardGroupKey(group.groupKey);
    if (key && !groupByKey.has(key)) groupByKey.set(key, group);
    for (const memberId of group.memberIds ?? []) {
      const normalizedMember = normalizeConversationCardGroupKey(memberId);
      if (normalizedMember && !groupByMember.has(normalizedMember)) {
        groupByMember.set(normalizedMember, group);
      }
    }
  }

  const result: ConversationContentVisibility = {};
  const resolved = new Set<string>();
  const resolveKey = (key: string) => {
    if (!key || resolved.has(key)) return;
    resolved.add(key);
    const normalized = normalizeConversationCardGroupKey(key);
    const group = groupByKey.get(normalized) ?? groupByMember.get(normalized);
    result[key] = effectiveConversationCardVisibility(
      key,
      overrides,
      defaultVisibility,
      group ?? null,
    );
  };

  resolveKey("answer");
  for (const key of groupByKey.keys()) resolveKey(key);
  for (const key of extraKeys) resolveKey(key);
  for (const key of Object.keys(overrides ?? {})) resolveKey(key);
  return result;
}
