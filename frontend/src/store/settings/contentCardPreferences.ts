/**
 * Conversation content card preference contract and pure kernel.
 *
 * Persisted under `appSettings.conversations` as JSON passthrough fields, keyed
 * by normalized aggregate group keys (lowercase, `_` → `-`). The fixed `answer`
 * skeleton is the only privileged key.
 */

export type ConversationCardDefaultVisibility = Record<string, boolean>;

export interface ConversationCardPreferences {
  /** 归一化聚合键的自定义顺序；默认空数组。 */
  contentCardOrder: string[];
  /** 工具条直接外显上限 N；默认 4，夹紧至 0..=8 的整数。 */
  contentCardToolbarLimit: number;
  /** 聚合键 → 默认是否显示；缺省视为 true。 */
  contentCardDefaultVisibility: ConversationCardDefaultVisibility;
}

export const DEFAULT_CONTENT_CARD_TOOLBAR_LIMIT = 4;
export const CONTENT_CARD_TOOLBAR_LIMIT_MIN = 0;
export const CONTENT_CARD_TOOLBAR_LIMIT_MAX = 8;

export const DEFAULT_CONTENT_CARD_ORDER: string[] = [];
export const DEFAULT_CONTENT_CARD_DEFAULT_VISIBILITY: ConversationCardDefaultVisibility =
  {};

const CARD_KEY_PATTERN = /^[a-z0-9][a-z0-9.-]{0,127}$/;

/** Lowercase, trimmed, `_` → `-`: bridges `file_change` and `file-change`. */
export function normalizeConversationCardGroupKey(value: string): string {
  return value.trim().toLowerCase().replace(/_/g, "-");
}

export function stripConversationCardAdapterPrefix(
  id: string,
  adapterId?: string | null,
): string {
  if (adapterId && id.startsWith(`${adapterId}.`)) {
    return id.slice(adapterId.length + 1);
  }
  const separator = id.indexOf(".");
  return separator >= 0 ? id.slice(separator + 1) : id;
}

export function normalizeContentCardPreferenceKey(
  value: unknown,
): string | null {
  if (typeof value !== "string") return null;
  const normalized = normalizeConversationCardGroupKey(value);
  return CARD_KEY_PATTERN.test(normalized) ? normalized : null;
}

export function normalizeContentCardOrder(value: unknown): string[] {
  if (!Array.isArray(value)) return [];
  const seen = new Set<string>();
  const result: string[] = [];
  for (const item of value) {
    const key = normalizeContentCardPreferenceKey(item);
    if (!key || seen.has(key)) continue;
    seen.add(key);
    result.push(key);
  }
  return result;
}

export function normalizeContentCardToolbarLimit(value: unknown): number {
  if (typeof value !== "number" || !Number.isFinite(value)) {
    return DEFAULT_CONTENT_CARD_TOOLBAR_LIMIT;
  }
  return Math.min(
    Math.max(Math.round(value), CONTENT_CARD_TOOLBAR_LIMIT_MIN),
    CONTENT_CARD_TOOLBAR_LIMIT_MAX,
  );
}

export function normalizeContentCardDefaultVisibility(
  value: unknown,
): ConversationCardDefaultVisibility {
  const result: ConversationCardDefaultVisibility = {};
  if (!isRecord(value)) return result;
  for (const [rawKey, rawValue] of Object.entries(value)) {
    if (typeof rawValue !== "boolean") continue;
    const key = normalizeContentCardPreferenceKey(rawKey);
    if (!key) continue;
    result[key] = rawValue;
  }
  return result;
}

export interface ConversationCardOrderGroup {
  groupKey: string;
  kind: "shared" | "scoped";
}

export interface ConversationCardVisibilityGroup {
  groupKey: string;
  memberIds?: readonly string[];
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return Boolean(value) && typeof value === "object" && !Array.isArray(value);
}

function conversationCardOrderRank(group: ConversationCardOrderGroup): number {
  if (normalizeConversationCardGroupKey(group.groupKey) === "answer") return 0;
  return group.kind === "shared" ? 1 : 2;
}

/**
 * Default order comparator: `answer` skeleton first, then shared cards
 * alphabetically, then host-scoped cards alphabetically.
 */
export function compareConversationCardGroups(
  left: ConversationCardOrderGroup,
  right: ConversationCardOrderGroup,
): number {
  const rankDifference =
    conversationCardOrderRank(left) - conversationCardOrderRank(right);
  if (rankDifference !== 0) return rankDifference;
  return normalizeConversationCardGroupKey(left.groupKey).localeCompare(
    normalizeConversationCardGroupKey(right.groupKey),
  );
}

/**
 * Orders registered card groups for every consumer (toolbar, filter popover,
 * export dialog, search bar, settings list). Saved custom order comes first;
 * groups missing from it are appended in default order.
 */
export function orderConversationCardGroups<
  T extends ConversationCardOrderGroup,
>(
  groups: readonly T[],
  contentCardOrder: readonly string[] | null | undefined,
): T[] {
  const byKey = new Map<string, T>();
  for (const group of groups) {
    const key = normalizeContentCardPreferenceKey(group.groupKey);
    if (key && !byKey.has(key)) byKey.set(key, group);
  }

  const ordered: T[] = [];
  const used = new Set<string>();
  for (const key of normalizeContentCardOrder(contentCardOrder ?? [])) {
    const group = byKey.get(key);
    if (!group || used.has(key)) continue;
    used.add(key);
    ordered.push(group);
  }

  const remaining = [...byKey.entries()]
    .filter(([key]) => !used.has(key))
    .map(([, group]) => group)
    .sort(compareConversationCardGroups);
  return [...ordered, ...remaining];
}

/**
 * Builds the next persisted order after the user reorders currently registered
 * cards. Saved keys that are no longer registered (e.g. a temporarily
 * uninstalled Adapter) are appended untouched in their previous relative order
 * so reinstalling the Adapter restores the old preference.
 */
export function mergeConversationCardOrder(
  previousOrder: readonly string[] | null | undefined,
  nextKnownOrder: readonly string[] | null | undefined,
  registeredGroupKeys: Iterable<string> | null | undefined,
): string[] {
  const registered = new Set<string>();
  for (const rawKey of registeredGroupKeys ?? []) {
    const key = normalizeContentCardPreferenceKey(rawKey);
    if (key) registered.add(key);
  }

  const next = normalizeContentCardOrder(nextKnownOrder ?? []);
  const seen = new Set(next);
  for (const key of normalizeContentCardOrder(previousOrder ?? [])) {
    if (registered.has(key) || seen.has(key)) continue;
    seen.add(key);
    next.push(key);
  }
  return next;
}

/**
 * Updates one default visibility entry while keeping every other entry
 * (including saved-but-unregistered legacy keys) untouched.
 */
export function setConversationCardDefaultVisibility(
  visibility: Readonly<Record<string, boolean>> | null | undefined,
  key: string,
  visible: boolean,
): ConversationCardDefaultVisibility {
  const current = visibility ?? {};
  const normalizedKey = normalizeContentCardPreferenceKey(key);
  if (!normalizedKey) return { ...current };
  return { ...current, [normalizedKey]: visible };
}

function lookupBooleanSetting(
  source: Readonly<Record<string, boolean>> | null | undefined,
  targetKey: string,
): boolean | undefined {
  if (!source || !targetKey) return undefined;
  const direct = source[targetKey];
  if (typeof direct === "boolean") return direct;

  const normalizedTarget = normalizeConversationCardGroupKey(targetKey);
  if (!normalizedTarget) return undefined;
  for (const [entryKey, entryValue] of Object.entries(source)) {
    if (
      typeof entryValue === "boolean" &&
      normalizeConversationCardGroupKey(entryKey) === normalizedTarget
    ) {
      return entryValue;
    }
  }
  return undefined;
}

/**
 * `defaultVisibility[groupKey] ?? defaultVisibility[key] ?? memberIds... ?? leaf...`.
 * Mirrors the existing card color inheritance chain so saved member and legacy
 * underscore keys keep working after a scoped group is shared by more Adapters.
 */
export function resolveConversationCardDefaultVisibility(
  key: string,
  defaultVisibility: Readonly<Record<string, boolean>> | null | undefined,
  group?: ConversationCardVisibilityGroup | null,
): boolean | undefined {
  const visibility = defaultVisibility ?? {};
  if (group) {
    const byGroupKey = lookupBooleanSetting(visibility, group.groupKey);
    if (byGroupKey !== undefined) return byGroupKey;
  }

  const byKey = lookupBooleanSetting(visibility, key);
  if (byKey !== undefined) return byKey;

  if (group) {
    for (const memberId of group.memberIds ?? []) {
      const byMember = lookupBooleanSetting(visibility, memberId);
      if (byMember !== undefined) return byMember;
    }
    for (const memberId of group.memberIds ?? []) {
      const leaf = stripConversationCardAdapterPrefix(memberId);
      const byLeaf = lookupBooleanSetting(visibility, leaf);
      if (byLeaf !== undefined) return byLeaf;
    }
  }
  return undefined;
}

/**
 * Effective visibility overlay:
 * `overrides[key] ?? resolveDefaultVisibility(key, defaults, group) ?? true`.
 */
export function effectiveConversationCardVisibility(
  key: string,
  overrides: Readonly<Record<string, boolean>> | null | undefined,
  defaultVisibility: Readonly<Record<string, boolean>> | null | undefined,
  group?: ConversationCardVisibilityGroup | null,
): boolean {
  const overrideValue =
    (group ? lookupBooleanSetting(overrides, group.groupKey) : undefined) ??
    lookupBooleanSetting(overrides, key);
  return (
    overrideValue ??
    resolveConversationCardDefaultVisibility(key, defaultVisibility, group) ??
    true
  );
}
