import { useMemo } from "react";
import {
  conversationContentTypeCountsForTurns,
  conversationContentTypesForTurns,
} from "../../components/conversations/conversationContentCardHelpers";
import {
  buildEffectiveContentVisibility,
  type ConversationContentVisibilityGroup,
} from "../../store/settings/conversationContentVisibility";
import type {
  ConversationContentVisibility,
  ConversationSessionDetail,
  ConversationTurnDetail,
} from "../../types";

/**
 * Browse-state content visibility model for the conversation detail page:
 *
 * - `contentTypeCounts` counts the cards present in the current scope (the
 *   selected interactive turn, or the whole session when no turn is selected).
 * - `contentVisibility` is the effective map `override ?? globalDefault ?? true`
 *   covering every available type, so default-hidden cards are hidden on the
 *   first render and changing a global default affects un-overridden types.
 */
export function useConversationContentVisibility({
  defaultVisibility,
  groups,
  overrides,
  selectedTurnDetail,
  sessionDetail,
}: {
  defaultVisibility?: Readonly<Record<string, boolean>> | null;
  groups: readonly ConversationContentVisibilityGroup[];
  overrides: Readonly<Record<string, boolean>> | null | undefined;
  selectedTurnDetail: ConversationTurnDetail | null;
  sessionDetail: ConversationSessionDetail | null;
}): {
  contentTypeCounts: Record<string, number>;
  contentVisibility: ConversationContentVisibility;
} {
  const contentTypeCounts = useMemo(
    () =>
      conversationContentTypeCountsForTurns(
        selectedTurnDetail
          ? [selectedTurnDetail]
          : (sessionDetail?.turns ?? []),
      ),
    [selectedTurnDetail, sessionDetail],
  );
  const contentVisibility = useMemo(
    () =>
      buildEffectiveContentVisibility({
        defaultVisibility,
        extraKeys: conversationContentTypesForTurns(sessionDetail?.turns ?? []),
        groups,
        overrides,
      }),
    [defaultVisibility, groups, overrides, sessionDetail],
  );
  return { contentVisibility, contentTypeCounts };
}
