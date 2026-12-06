import type { Translator } from "../../i18n/I18nProvider";
import {
  DEFAULT_CONVERSATION_CONTENT_CARD_COLORS,
  type ConversationContentCardColorSettings,
} from "../../store/settings/settingsSchema";
import type {
  ConversationContentType,
  ConversationContentVisibility,
} from "../../types";

import { ToolbarCluster } from "../common/DataToolbar";
import { Switch } from "../ui/switch";
import {
  resolveConversationCardColor,
  useConversationCardKindRegistry,
  type ConversationCardGroup,
} from "./ConversationCardKindRegistry";
import {
  conversationCardLabel,
  conversationContentVisibilityKey,
} from "./ConversationContentCards";

/**
 * One toggle of the content filter. `key` is always the aggregate key written to
 * `ConversationContentVisibility`; `group` is the declaring aggregate group, and
 * `null` for the fixed Answer skeleton or for a kind no Adapter declared yet.
 */
export interface ConversationContentFilterOption {
  key: string;
  label: string;
  group: ConversationCardGroup | null;
}

/**
 * Options of the detail/export content filter, in a fixed order:
 * `Answer` skeleton → shared aggregate groups (stable `groupKey` order) →
 * host-scoped groups (`<Host> · <Label>`) → undeclared leftovers.
 *
 * Every option is keyed by its aggregate key, so the same switch keeps its state
 * when the user switches to a session of another host.
 */
export function conversationContentFilterOptions({
  answerLabel,
  availableTypes,
  groups,
  t,
}: {
  answerLabel: string;
  availableTypes: readonly ConversationContentType[];
  groups: readonly ConversationCardGroup[];
  t: Translator;
}): ConversationContentFilterOption[] {
  const scopeKeys = new Set(
    availableTypes.map((type) => conversationContentVisibilityKey(type)),
  );
  const rawTypes = new Set(availableTypes);
  const covered = new Set<string>();
  const options: ConversationContentFilterOption[] = [];

  if (scopeKeys.has("answer")) {
    options.push({ key: "answer", label: answerLabel, group: null });
    covered.add("answer");
  }

  // `groups` is already ordered shared-first, then by `groupKey`.
  for (const group of groups) {
    const inScope =
      scopeKeys.has(group.groupKey) ||
      group.memberIds.some((memberId) => rawTypes.has(memberId));
    if (!inScope || covered.has(group.groupKey)) continue;
    options.push({ key: group.groupKey, label: group.displayLabel, group });
    covered.add(group.groupKey);
    for (const memberId of group.memberIds) {
      covered.add(memberId);
      // A raw scope id may reach us without its semantic role; fold it onto the
      // group that already owns the id so no duplicate row shows up.
      covered.add(conversationContentVisibilityKey(memberId));
    }
  }

  for (const key of [...scopeKeys].sort()) {
    if (covered.has(key)) continue;
    options.push({ key, label: conversationCardLabel(key, t), group: null });
    covered.add(key);
  }

  return options;
}

export function ConversationContentFilter({
  availableTypes,
  colors = DEFAULT_CONVERSATION_CONTENT_CARD_COLORS,
  onChange,
  t,
  visibility,
}: {
  availableTypes: readonly ConversationContentType[];
  colors?: ConversationContentCardColorSettings;
  onChange: (type: ConversationContentType, checked: boolean) => void;
  t: Translator;
  visibility: ConversationContentVisibility;
}) {
  const { answerCard, groups } = useConversationCardKindRegistry();
  const options = conversationContentFilterOptions({
    answerLabel: conversationCardLabel(answerCard.groupKey, t),
    availableTypes,
    groups,
    t,
  });
  if (options.length === 0) return null;

  return (
    <ToolbarCluster
      ariaLabel={t("conversation.content.filterAria")}
      className="justify-start"
    >
      <span className="mr-1 whitespace-nowrap text-label-caps text-on-surface-muted">
        {t("conversation.content.visible")}
      </span>
      {options.map((option) => (
        <label
          className="inline-flex min-h-8 shrink-0 items-center gap-2 whitespace-nowrap rounded-xl px-1.5 text-body-sm text-on-surface-variant transition-[background-color,color] duration-200 hover:bg-theme-control-hover/70"
          data-content-filter-key={option.key}
          key={option.key}
        >
          <span
            className="size-2 rounded-full"
            style={{
              backgroundColor: resolveConversationCardColor(
                option.key,
                colors,
                option.group,
              ),
            }}
          />
          <span className="whitespace-nowrap">{option.label}</span>
          <Switch
            aria-label={t("conversation.content.toggle", { type: option.label })}
            checked={visibility[option.key] ?? true}
            onCheckedChange={(checked) => onChange(option.key, checked)}
          />
        </label>
      ))}
    </ToolbarCluster>
  );
}
