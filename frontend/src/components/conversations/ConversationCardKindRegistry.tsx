import {
  BookOpen,
  Braces,
  Brain,
  CheckCircle2,
  Eye,
  FileText,
  FolderOpen,
  GitCompareArrows,
  GitFork,
  ListCollapse,
  Terminal,
  Wrench,
  type LucideIcon,
} from "lucide-react";
import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useState,
  type ReactNode,
} from "react";
import { I18nContext } from "react-i18next";
import { listConversationAdapters } from "../../services/conversations";
import type { ConversationContentCardColorSettings } from "../../store/settings/settingsSchema";
import {
  CARD_ACCENT_TONE_HEX,
  HUE_ACCENT_TONES,
  type CardAccentTone,
} from "../../theme/themes";
import type {
  ConversationCardKindDefinition,
  ConversationCardRenderer,
} from "../../types";

/**
 * Conversation card kind registry.
 *
 * Two views over the Adapter-declared card kinds:
 *
 * - `definitions`: the raw declaration table keyed by the raw card `id`. The
 *   body renderer uses it to resolve a renderer for a `node_type` exactly.
 * - `groups`: aggregated control items consumed by the settings color picker,
 *   detail visibility toggles, export filters and search facets. A group is
 *   `shared` when at least two distinct Adapters declare the same semantic key,
 *   and `scoped` when a single Adapter owns it.
 *
 * `answer` is never a process control: it is removed unconditionally from the
 * process card set and exposed through the fixed {@link ANSWER_CONVERSATION_CARD}
 * skeleton instead.
 */

export interface ConversationCardKindAdapterSource {
  id: string;
  name?: string | null;
  card_kinds?: ConversationCardKindDefinition[] | null;
}

export interface ConversationCardKindDeclaration extends ConversationCardKindDefinition {
  adapterId: string;
  adapterName: string;
}

export type ConversationCardGroupKind = "shared" | "scoped";

export interface ConversationCardGroup {
  /** Normalized semantic key shared by every member. */
  groupKey: string;
  kind: ConversationCardGroupKind;
  /** Elected localized label without host prefix. */
  label: string;
  /** Elected label; `scoped` groups are prefixed with the Adapter name. */
  displayLabel: string;
  /** Raw card ids covered by this control item. */
  memberIds: string[];
  /** Distinct Adapters declaring this key, sorted for stable output. */
  adapterIds: string[];
  adapterCount: number;
  /** Elected icon hint, or null when the primary renderer icon should be used. */
  iconHint: string | null;
  /** Renderer of the elected primary member, used for the icon/color slot. */
  primaryRenderer: ConversationCardRenderer;
  primaryDefinitionId: string;
  definitions: ConversationCardKindDefinition[];
}

export interface ConversationCardAnswerSkeleton {
  groupKey: "answer";
  displayLabel: string;
  renderer: ConversationCardRenderer;
  iconHint: string;
}

export interface ConversationCardRegistrySnapshot {
  definitions: ReadonlyMap<string, ConversationCardKindDefinition>;
  declarations: ConversationCardKindDeclaration[];
  groups: ConversationCardGroup[];
}

/** `Answer` is a fixed skeleton, never an aggregated process control. */
export const ANSWER_CONVERSATION_CARD: ConversationCardAnswerSkeleton = {
  groupKey: "answer",
  displayLabel: "Answer",
  renderer: "markdown",
  iconHint: "result",
};

const ANSWER_CARD_KEY = "answer";

/** Lowercase, `_` → `-`: bridges `file_change` and `file-change`. */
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

export function isAnswerConversationCardKind(
  kind: string,
  semanticRole?: string | null,
): boolean {
  return (
    semanticRole?.trim().toLowerCase() === ANSWER_CARD_KEY ||
    kind === ANSWER_CARD_KEY ||
    kind.endsWith(`.${ANSWER_CARD_KEY}`)
  );
}

/** Aggregate control key of a raw card: semantic role first, id tail otherwise. */
export function conversationCardGroupKeyFor(
  kind: string,
  semanticRole?: string | null,
  adapterId?: string | null,
): string {
  const role = semanticRole?.trim();
  return normalizeConversationCardGroupKey(
    role ? role : stripConversationCardAdapterPrefix(kind, adapterId),
  );
}

function modeOrLexicographic(values: string[]): string | null {
  if (values.length === 0) return null;
  const counts = new Map<string, number>();
  for (const value of values) {
    counts.set(value, (counts.get(value) ?? 0) + 1);
  }
  const sorted = [...counts.entries()].sort(
    ([leftValue, leftCount], [rightValue, rightCount]) =>
      rightCount - leftCount || leftValue.localeCompare(rightValue),
  );
  return sorted[0]?.[0] ?? null;
}

function primarySubtag(locale?: string | null): string | null {
  if (!locale) return null;
  const trimmed = locale.trim().toLowerCase();
  if (!trimmed) return null;
  return trimmed.split(/[-_]/)[0] ?? null;
}

function localizedLabel(
  declaration: ConversationCardKindDeclaration,
  locale?: string | null,
): string | null {
  const labels = declaration.labels;
  if (!labels) return null;
  const direct = locale ? labels[locale] : undefined;
  if (direct?.trim()) return direct.trim();
  const subtag = primarySubtag(locale);
  const fallback = subtag ? labels[subtag] : undefined;
  return fallback?.trim() ? fallback.trim() : null;
}

function electLabel(
  members: ConversationCardKindDeclaration[],
  groupKey: string,
  locale?: string | null,
): string {
  const localized = members
    .map((member) => localizedLabel(member, locale))
    .filter((label): label is string => Boolean(label));
  const electedLocalized = modeOrLexicographic(localized);
  if (electedLocalized) return electedLocalized;

  const plain = members
    .map((member) => member.label?.trim())
    .filter((label): label is string => Boolean(label));
  return modeOrLexicographic(plain) ?? groupKey;
}

function electIconHint(
  members: ConversationCardKindDeclaration[],
): string | null {
  const hints = members
    .map((member) => member.icon_hint?.trim())
    .filter((hint): hint is string => Boolean(hint));
  return modeOrLexicographic(hints);
}

function pickPrimaryMember(
  members: ConversationCardKindDeclaration[],
  groupKey: string,
): ConversationCardKindDeclaration {
  return (
    members.find(
      (member) =>
        normalizeConversationCardGroupKey(
          stripConversationCardAdapterPrefix(member.id, member.adapterId),
        ) === groupKey,
    ) ??
    members.find((member) => member.id === groupKey) ??
    members[0]
  );
}

function buildGroup(
  groupKey: string,
  members: ConversationCardKindDeclaration[],
  locale?: string | null,
): ConversationCardGroup {
  const primary = pickPrimaryMember(members, groupKey);
  const adapterIds = [
    ...new Set(members.map((member) => member.adapterId)),
  ].sort();
  const kind: ConversationCardGroupKind =
    adapterIds.length >= 2 ? "shared" : "scoped";
  const label = electLabel(members, groupKey, locale);
  const adapterName =
    members.find((member) => member.adapterId === adapterIds[0])?.adapterName ??
    adapterIds[0] ??
    "";

  return {
    groupKey,
    kind,
    label,
    displayLabel: kind === "scoped" ? `${adapterName} · ${label}` : label,
    memberIds: members.map((member) => member.id),
    adapterIds,
    adapterCount: adapterIds.length,
    iconHint: electIconHint(members),
    primaryRenderer: primary.default_renderer,
    primaryDefinitionId: primary.id,
    definitions: members.map(
      ({ adapterId: _adapterId, adapterName: _name, ...definition }) =>
        definition,
    ),
  };
}

const groupKindRank: Record<ConversationCardGroupKind, number> = {
  shared: 0,
  scoped: 1,
};

export function buildConversationCardRegistry(
  adapters: readonly ConversationCardKindAdapterSource[],
  options: { locale?: string | null } = {},
): ConversationCardRegistrySnapshot {
  const definitions = new Map<string, ConversationCardKindDefinition>();
  const buckets = new Map<string, ConversationCardKindDeclaration[]>();

  for (const adapter of adapters) {
    const adapterName = adapter.name?.trim() || adapter.id;
    for (const definition of adapter.card_kinds ?? []) {
      if (!definition?.id) continue;
      definitions.set(definition.id, definition);
      if (
        isAnswerConversationCardKind(definition.id, definition.semantic_role)
      ) {
        continue;
      }
      const groupKey = conversationCardGroupKeyFor(
        definition.id,
        definition.semantic_role,
        adapter.id,
      );
      const bucket = buckets.get(groupKey);
      const declaration: ConversationCardKindDeclaration = {
        ...definition,
        adapterId: adapter.id,
        adapterName,
      };
      if (bucket) bucket.push(declaration);
      else buckets.set(groupKey, [declaration]);
    }
  }

  const groups = [...buckets.entries()]
    .map(([groupKey, members]) => buildGroup(groupKey, members, options.locale))
    .sort(
      (left, right) =>
        groupKindRank[left.kind] - groupKindRank[right.kind] ||
        left.groupKey.localeCompare(right.groupKey),
    );

  const declarations = [...buckets.values()].flat();

  return { definitions, declarations, groups };
}

interface ConversationCardKindRegistryValue {
  definitions: ReadonlyMap<string, ConversationCardKindDefinition>;
  declarations: ConversationCardKindDeclaration[];
  groups: ConversationCardGroup[];
  answerCard: ConversationCardAnswerSkeleton;
  refresh: () => Promise<void>;
}

const emptyDefinitions = new Map<string, ConversationCardKindDefinition>();
const emptyRegistry: ConversationCardRegistrySnapshot = {
  definitions: emptyDefinitions,
  declarations: [],
  groups: [],
};

const ConversationCardKindRegistryContext =
  createContext<ConversationCardKindRegistryValue>({
    ...emptyRegistry,
    answerCard: ANSWER_CONVERSATION_CARD,
    refresh: async () => undefined,
  });

function readDocumentLocale(): string | null {
  if (typeof document === "undefined") return null;
  return document.documentElement.lang || null;
}

export function ConversationCardKindRegistryProvider({
  children,
  locale,
}: {
  children: ReactNode;
  locale?: string | null;
}) {
  const i18nContext = useContext(I18nContext);
  const i18nInstance = i18nContext?.i18n;
  const [i18nLocale, setI18nLocale] = useState<string | null>(
    () => i18nInstance?.resolvedLanguage || i18nInstance?.language || null,
  );
  const [adapters, setAdapters] = useState<
    readonly ConversationCardKindAdapterSource[]
  >([]);
  const refresh = useCallback(async () => {
    setAdapters(await listConversationAdapters());
  }, []);

  useEffect(() => {
    if (!i18nInstance) return;
    const syncLocale = () => {
      setI18nLocale(
        i18nInstance.resolvedLanguage || i18nInstance.language || null,
      );
    };
    syncLocale();
    i18nInstance.on("languageChanged", syncLocale);
    return () => {
      i18nInstance.off("languageChanged", syncLocale);
    };
  }, [i18nInstance]);

  useEffect(() => {
    void refresh();
    const handleRefresh = () => void refresh();
    window.addEventListener(
      "assetiweave:conversation-adapters-changed",
      handleRefresh,
    );
    return () =>
      window.removeEventListener(
        "assetiweave:conversation-adapters-changed",
        handleRefresh,
      );
  }, [refresh]);

  const effectiveLocale = locale ?? i18nLocale ?? readDocumentLocale();

  const value = useMemo(() => {
    const snapshot = buildConversationCardRegistry(adapters, {
      locale: effectiveLocale,
    });
    return { ...snapshot, answerCard: ANSWER_CONVERSATION_CARD, refresh };
  }, [adapters, effectiveLocale, refresh]);

  return (
    <ConversationCardKindRegistryContext.Provider value={value}>
      {children}
    </ConversationCardKindRegistryContext.Provider>
  );
}

export function useConversationCardKindRegistry() {
  return useContext(ConversationCardKindRegistryContext);
}

const rendererAccentTones: Record<ConversationCardRenderer, CardAccentTone> = {
  markdown: "ochre",
  plain: "sky",
  path: "sky",
  json: "indigo",
  code: "indigo",
  command: "amber",
  terminal_output: "emerald",
  diff: "emerald",
  compact_action: "neutral",
  subagent_tree: "violet",
  subagent_portal: "violet",
  accordion: "indigo",
};

function hashGroupKey(groupKey: string): number {
  let hash = 0x811c9dc5;
  for (let index = 0; index < groupKey.length; index += 1) {
    hash ^= groupKey.charCodeAt(index);
    hash = Math.imul(hash, 0x01000193) >>> 0;
  }
  return hash;
}

/**
 * Stable, palette-bound default color: same key, same color, every session.
 *
 * 中性灰只留给 `compact_action` 等低噪渲染器自身：其它卡片在哈希时排除该槽位，
 * 避免新装卡片落到生硬灰暗的兜底色（ADR-0009 的“温润且有区分度”要求）。
 */
export function derivedConversationCardColor(
  renderer: ConversationCardRenderer,
  groupKey: string,
): string {
  const tone = rendererAccentTones[renderer] ?? "ochre";
  if (tone === "neutral") return CARD_ACCENT_TONE_HEX.neutral;

  const slotIndex = Math.max(0, HUE_ACCENT_TONES.indexOf(tone));
  const offset = hashGroupKey(groupKey) % HUE_ACCENT_TONES.length;
  return CARD_ACCENT_TONE_HEX[
    HUE_ACCENT_TONES[(slotIndex + offset) % HUE_ACCENT_TONES.length]
  ];
}

function lookupConfiguredColor(
  colors: ConversationContentCardColorSettings,
  targetKey: string,
): string | undefined {
  if (!targetKey) return undefined;
  const exact = colors[targetKey];
  if (exact) return exact;

  const normalizedTarget = normalizeConversationCardGroupKey(targetKey);
  if (!normalizedTarget) return undefined;
  for (const [entryKey, entryColor] of Object.entries(colors)) {
    if (
      entryColor &&
      normalizeConversationCardGroupKey(entryKey) === normalizedTarget
    ) {
      return entryColor;
    }
  }
  return undefined;
}

/**
 * `colors[groupKey] ?? firstDefined(colors[memberIds...]) ?? derivedDefaultColor`.
 * Member-id inheritance (including legacy underscore keys) keeps user colors
 * alive when a scoped group is promoted to shared by a second Adapter.
 */
export function resolveConversationCardColor(
  key: string,
  colors: ConversationContentCardColorSettings,
  group?: ConversationCardGroup | null,
): string {
  if (group) {
    const byGroupKey = lookupConfiguredColor(colors, group.groupKey);
    if (byGroupKey) return byGroupKey;
  }

  const direct = colors[key];
  if (direct) return direct;

  const normalizedKey = normalizeConversationCardGroupKey(key);
  const byKey = lookupConfiguredColor(colors, normalizedKey);
  if (byKey) return byKey;

  if (group) {
    for (const memberId of group.memberIds) {
      const memberColor = lookupConfiguredColor(colors, memberId);
      if (memberColor) return memberColor;
    }
    for (const memberId of group.memberIds) {
      const leaf = stripConversationCardAdapterPrefix(memberId);
      const leafColor = lookupConfiguredColor(colors, leaf);
      if (leafColor) return leafColor;
    }
    return derivedConversationCardColor(group.primaryRenderer, group.groupKey);
  }

  return derivedConversationCardColor(
    normalizedKey === ANSWER_CARD_KEY
      ? ANSWER_CONVERSATION_CARD.renderer
      : "markdown",
    normalizedKey,
  );
}

const iconHints: Record<string, LucideIcon> = {
  brain: Brain,
  "book-open": BookOpen,
  code: Braces,
  command: Terminal,
  result: CheckCircle2,
  terminal: Terminal,
  tool: Wrench,
  subagent: GitFork,
  "subagent-tree": GitFork,
  subagent_tree: GitFork,
  accordion: ListCollapse,
  diff: GitCompareArrows,
  eye: Eye,
  "file-change": GitCompareArrows,
  skill: BookOpen,
};

const rendererIcons: Record<ConversationCardRenderer, LucideIcon> = {
  markdown: FileText,
  plain: FileText,
  path: FolderOpen,
  json: Braces,
  code: Braces,
  command: Terminal,
  terminal_output: CheckCircle2,
  diff: GitCompareArrows,
  compact_action: Eye,
  subagent_tree: GitFork,
  subagent_portal: GitFork,
  accordion: ListCollapse,
};

function fallbackIconForKind(kind: string): LucideIcon | undefined {
  const normalized = normalizeConversationCardGroupKey(kind);
  if (Object.prototype.hasOwnProperty.call(iconHints, normalized)) {
    return iconHints[normalized];
  }
  if (normalized === ANSWER_CARD_KEY) {
    return iconHints.result;
  }
  if (normalized === "prompt-envelope") {
    return iconHints.accordion;
  }
  return undefined;
}

export function ConversationCardKindIcon({
  iconHint,
  kind,
  renderer,
  size = 15,
}: {
  iconHint?: string | null;
  kind?: string;
  renderer: ConversationCardRenderer;
  size?: number;
}) {
  const Icon =
    (iconHint && Object.prototype.hasOwnProperty.call(iconHints, iconHint)
      ? iconHints[iconHint]
      : undefined) ??
    (kind ? fallbackIconForKind(kind) : undefined) ??
    rendererIcons[renderer] ??
    FileText;
  return <Icon aria-hidden="true" size={size} />;
}

/** Group icon: elected hint first, primary renderer icon otherwise. */
export function ConversationCardGroupIcon({
  group,
  size = 15,
}: {
  group: ConversationCardGroup;
  size?: number;
}) {
  return (
    <ConversationCardKindIcon
      iconHint={group.iconHint}
      kind={group.groupKey}
      renderer={group.primaryRenderer}
      size={size}
    />
  );
}
