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
import { ConversationContentFilterPanel } from "./ConversationContentFilterPanel";
import { resolveConversationContentDefaultChanges } from "./conversationContentFilterModel";
import { useConversationContentToolbarOptions } from "./useConversationContentToolbarOptions";

/**
 * Flat filter panel form (`panel` variant): lays out every currently available
 * card type with the same aggregate sorting, counts, badges and draft actions
 * as the toolbar popover, but inline inside the host surface (export dialog)
 * with no secondary popover and no toolbar-only Top-N folded separator.
 */
export function ConversationContentFilterPanelForm({
  colors = DEFAULT_CONVERSATION_CONTENT_CARD_COLORS,
  contentCardOrder,
  contentTypeCounts,
  defaultVisibility,
  onVisibilityChange,
  t,
  visibility,
}: {
  colors?: ConversationContentCardColorSettings;
  contentCardOrder?: readonly string[] | null;
  contentTypeCounts: Readonly<Record<string, number>>;
  defaultVisibility?: Readonly<ConversationCardDefaultVisibility> | null;
  onVisibilityChange: (type: ConversationContentType, checked: boolean) => void;
  t: Translator;
  visibility: ConversationContentVisibility;
}) {
  const { hasOptions, options } = useConversationContentToolbarOptions({
    contentCardOrder,
    contentTypeCounts,
    t,
  });

  if (!hasOptions) return null;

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
      layout="grid"
      onReset={handleReset}
      onVisibilityChange={onVisibilityChange}
      options={options}
      t={t}
      visibility={visibility}
    />
  );
}
