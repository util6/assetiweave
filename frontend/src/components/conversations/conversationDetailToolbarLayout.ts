import { normalizeContentCardToolbarLimit } from "../../store/settings/contentCardPreferences";

export interface DetailToolbarLayoutInput {
  containerWidth: number | null;
  userChipLimit: number;
  backWidth: number;
  browserShortcutVisible: boolean;
  browserShortcutFullWidth: number;
  browserShortcutIconWidth?: number;
  exportFullWidth: number;
  exportIconWidth?: number;
  hasFilterOptions: boolean;
  filterTriggerWidth: number;
  chipWidths: readonly number[];
  sectionGap?: number;
  leadingGap?: number;
  clusterPaddingX?: number;
  clusterBorderX?: number;
  clusterGap?: number;
  dividerWidth?: number;
}

export interface DetailToolbarLayoutPlan {
  effectiveChipLimit: number;
  collapseBrowserShortcut: boolean;
  collapseExport: boolean;
  requiredWidth: number;
}

const DEFAULT_ICON_BUTTON_WIDTH = 40;
const DEFAULT_SECTION_GAP = 12;
const DEFAULT_LEADING_GAP = 12;
const DEFAULT_CLUSTER_PADDING_X = 20;
const DEFAULT_CLUSTER_BORDER_X = 2;
const DEFAULT_CLUSTER_GAP = 6;
const DEFAULT_DIVIDER_WIDTH = 5;

function measureDetailWidth(
  input: DetailToolbarLayoutInput,
  {
    chipCount,
    collapseBrowserShortcut,
    collapseExport,
  }: {
    chipCount: number;
    collapseBrowserShortcut: boolean;
    collapseExport: boolean;
  },
): number {
  const sectionGap = input.sectionGap ?? DEFAULT_SECTION_GAP;
  const leadingGap = input.leadingGap ?? DEFAULT_LEADING_GAP;
  const clusterPaddingX = input.clusterPaddingX ?? DEFAULT_CLUSTER_PADDING_X;
  const clusterBorderX = input.clusterBorderX ?? DEFAULT_CLUSTER_BORDER_X;
  const clusterGap = input.clusterGap ?? DEFAULT_CLUSTER_GAP;
  const dividerWidth = input.dividerWidth ?? DEFAULT_DIVIDER_WIDTH;
  const browserIconWidth =
    input.browserShortcutIconWidth ?? DEFAULT_ICON_BUTTON_WIDTH;
  const exportIconWidth = input.exportIconWidth ?? DEFAULT_ICON_BUTTON_WIDTH;

  const browserWidth = input.browserShortcutVisible
    ? collapseBrowserShortcut
      ? browserIconWidth
      : input.browserShortcutFullWidth
    : 0;
  const exportWidth = collapseExport ? exportIconWidth : input.exportFullWidth;

  let leadingWidth = input.backWidth;
  if (input.browserShortcutVisible) {
    leadingWidth += leadingGap + browserWidth;
  }

  if (input.hasFilterOptions) {
    let clusterWidth =
      clusterPaddingX + clusterBorderX + input.filterTriggerWidth;
    if (chipCount > 0) {
      clusterWidth += clusterGap + dividerWidth + clusterGap;
      for (let i = 0; i < chipCount; i++) {
        clusterWidth += (input.chipWidths[i] ?? 0) + (i > 0 ? clusterGap : 0);
      }
    }
    leadingWidth += leadingGap + clusterWidth;
  }

  return leadingWidth + sectionGap + exportWidth;
}

/**
 * Dynamically solves how many content-card chips fit in ConversationDetailToolbar
 * without horizontal scrolling, collapsing secondary button labels before trimming chips.
 */
export function solveConversationDetailToolbarLayout(
  input: DetailToolbarLayoutInput,
): DetailToolbarLayoutPlan {
  const normalizedLimit = normalizeContentCardToolbarLimit(input.userChipLimit);
  const desiredCount = Math.min(normalizedLimit, input.chipWidths.length);

  if (input.containerWidth === null || input.containerWidth <= 0) {
    return {
      effectiveChipLimit: normalizedLimit,
      collapseBrowserShortcut: false,
      collapseExport: false,
      requiredWidth: measureDetailWidth(input, {
        chipCount: desiredCount,
        collapseBrowserShortcut: false,
        collapseExport: false,
      }),
    };
  }

  const budget = input.containerWidth;

  const tryCandidate = (
    chipCount: number,
    collapseBrowserShortcut: boolean,
    collapseExport: boolean,
  ): DetailToolbarLayoutPlan | null => {
    const requiredWidth = measureDetailWidth(input, {
      chipCount,
      collapseBrowserShortcut,
      collapseExport,
    });
    if (requiredWidth <= budget) {
      return {
        effectiveChipLimit: chipCount,
        collapseBrowserShortcut,
        collapseExport,
        requiredWidth,
      };
    }
    return null;
  };

  // Step 1: full buttons + all desired chips.
  let settled = tryCandidate(desiredCount, false, false);
  if (settled) return settled;

  // Step 2: collapse "Sessions list" label if visible.
  if (input.browserShortcutVisible) {
    settled = tryCandidate(desiredCount, true, false);
    if (settled) return settled;
  }

  // Step 3: collapse "Export" label too.
  settled = tryCandidate(desiredCount, input.browserShortcutVisible, true);
  if (settled) return settled;

  // Step 4: reduce inline chip count down to 0 so folded chips stay accessible in the filter popover.
  for (let count = desiredCount - 1; count >= 0; count--) {
    settled = tryCandidate(count, input.browserShortcutVisible, true);
    if (settled) return settled;
  }

  return {
    effectiveChipLimit: 0,
    collapseBrowserShortcut: input.browserShortcutVisible,
    collapseExport: true,
    requiredWidth: measureDetailWidth(input, {
      chipCount: 0,
      collapseBrowserShortcut: input.browserShortcutVisible,
      collapseExport: true,
    }),
  };
}
