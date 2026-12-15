import { useMemo } from "react";
import type { Translator } from "../../i18n/I18nProvider";
import { useConversationCardKindRegistry } from "./ConversationCardKindRegistry";
import { conversationCardLabel } from "./conversationContentCardHelpers";
import {
  conversationContentToolbarOptions,
  type ConversationContentToolbarOption,
} from "./ConversationToolbarContentChips";

/**
 * Builds the aggregate content options for the current scope from the card
 * kind registry and global card order. Shared by the toolbar popover and the
 * flat export panel so both resolve identical labels, counts and ordering.
 */
export function useConversationContentToolbarOptions({
  contentCardOrder,
  contentTypeCounts,
  t,
}: {
  contentCardOrder?: readonly string[] | null;
  contentTypeCounts: Readonly<Record<string, number>>;
  t: Translator;
}): {
  hasOptions: boolean;
  options: ConversationContentToolbarOption[];
} {
  const { answerCard, groups } = useConversationCardKindRegistry();
  const options = useMemo(
    () =>
      conversationContentToolbarOptions({
        answerLabel: conversationCardLabel(answerCard.groupKey, t),
        contentCardOrder,
        contentTypeCounts,
        groups,
        t,
      }),
    [answerCard.groupKey, contentCardOrder, contentTypeCounts, groups, t],
  );
  return { hasOptions: options.length > 0, options };
}
