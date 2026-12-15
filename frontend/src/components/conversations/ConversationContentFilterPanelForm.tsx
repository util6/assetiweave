import { useMemo } from "react";
import type { Translator } from "../../i18n/I18nProvider";
import type { ConversationCardDefaultVisibility } from "../../store/settings/contentCardPreferences";
import {
  DEFAULT_CONVERSATION_CONTENT_CARD_COLORS,
  type ConversationContentCardColorSettings,
} from "../../store/settings/settingsSchema";
import type {
  ConversationContentType,
  ConversationContentVisibility,
} from "../../types";
import { useConversationCardKindRegistry } from "./ConversationCardKindRegistry";
import { ConversationContentFilterPanel } from "./ConversationContentFilterPanel";
import {
  conversationCardLabel,
  conversationContentVisibilityKey,
} from "./conversationContentCardHelpers";
import { resolveConversationContentDefaultChanges } from "./conversationContentFilterModel";
import { conversationContentToolbarOptions } from "./ConversationToolbarContentChips";

/**
 * Flat filter panel form (`panel` variant): lays out every currently available
 * card type with the same aggregate sorting, counts, badges and draft actions
 * as the toolbar popover, but inline inside the host surface (export dialog)
 * with no secondary popover and no toolbar-only Top-N folded separator.
 */
export function ConversationContentFilterPanelForm({
  availableTypes = [],
  colors = DEFAULT_CONVERSATION_CONTENT_CARD_COLORS,
  contentCardOrder,
  contentTypeCounts,
  defaultVisibility,
  layout = "grid",
  onVisibilityChange,
  t,
  visibility,
}: {
  availableTypes?: readonly ConversationContentType[];
  colors?: ConversationContentCardColorSettings;
  contentCardOrder?: readonly string[] | null;
  contentTypeCounts?: Readonly<Record<string, number>>;
  defaultVisibility?: Readonly<ConversationCardDefaultVisibility> | null;
  layout?: "list" | "grid";
  onVisibilityChange: (type: ConversationContentType, checked: boolean) => void;
  t: Translator;
  visibility: ConversationContentVisibility;
}) {
  const { answerCard, groups } = useConversationCardKindRegistry();
  const counts = useMemo(() => {
    if (contentTypeCounts && Object.keys(contentTypeCounts).length > 0) {
      return contentTypeCounts;
    }
    const fallback: Record<string, number> = {};
    for (const type of availableTypes) {
      const key = conversationContentVisibilityKey(type);
      fallback[key] = (fallback[key] ?? 0) + 1;
    }
    return fallback;
  }, [availableTypes, contentTypeCounts]);
  const options = useMemo(
    () =>
      conversationContentToolbarOptions({
        answerLabel: conversationCardLabel(answerCard.groupKey, t),
        contentCardOrder,
        contentTypeCounts: counts,
        groups,
        t,
      }),
    [answerCard.groupKey, contentCardOrder, counts, groups, t],
  );

  if (options.length === 0) return null;

  function handleReset() {
    const changes = resolveConversationContentDefaultChanges({
      defaultVisibility,
      options,
      visibility,
    });
    for (const change of changes) {
      onVisibilityChange(change.key, change.checked);
    }
  }

  return (
    <ConversationContentFilterPanel
      colors={colors}
      defaultVisibility={defaultVisibility}
      foldedSeparator={false}
      layout={layout}
      onReset={handleReset}
      onVisibilityChange={onVisibilityChange}
      options={options}
      t={t}
      visibility={visibility}
    />
  );
}
