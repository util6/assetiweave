import { describe, expect, it } from "vitest";
import { solveConversationDetailToolbarLayout } from "./conversationDetailToolbarLayout";

const baseInput = {
  userChipLimit: 4,
  backWidth: 88,
  browserShortcutVisible: true,
  browserShortcutFullWidth: 112,
  exportFullWidth: 92,
  hasFilterOptions: true,
  filterTriggerWidth: 92,
  chipWidths: [108, 108, 96, 120, 110],
};

describe("solveConversationDetailToolbarLayout", () => {
  it("preserves userChipLimit and expanded buttons when containerWidth is null", () => {
    const plan = solveConversationDetailToolbarLayout({
      ...baseInput,
      containerWidth: null,
    });
    expect(plan.effectiveChipLimit).toBe(4);
    expect(plan.collapseBrowserShortcut).toBe(false);
    expect(plan.collapseExport).toBe(false);
  });

  it("keeps all desired chips and button labels at wide width (1152px)", () => {
    const plan = solveConversationDetailToolbarLayout({
      ...baseInput,
      containerWidth: 1152,
    });
    expect(plan.effectiveChipLimit).toBe(4);
    expect(plan.collapseBrowserShortcut).toBe(false);
    expect(plan.collapseExport).toBe(false);
    expect(plan.requiredWidth).toBeLessThanOrEqual(1152);
  });

  it("collapses browser shortcut and export labels before trimming chips", () => {
    const fullPlan = solveConversationDetailToolbarLayout({
      ...baseInput,
      containerWidth: 1152,
    });
    const browserCollapsed = solveConversationDetailToolbarLayout({
      ...baseInput,
      containerWidth: fullPlan.requiredWidth - 10,
    });
    expect(browserCollapsed.collapseBrowserShortcut).toBe(true);
    expect(browserCollapsed.collapseExport).toBe(false);
    expect(browserCollapsed.effectiveChipLimit).toBe(4);

    const bothCollapsed = solveConversationDetailToolbarLayout({
      ...baseInput,
      containerWidth: browserCollapsed.requiredWidth - 10,
    });
    expect(bothCollapsed.collapseBrowserShortcut).toBe(true);
    expect(bothCollapsed.collapseExport).toBe(true);
    expect(bothCollapsed.effectiveChipLimit).toBe(4);
  });

  it.each([896, 744, 520, 320])(
    "dynamically reduces inline chip count at %ipx so total width fits container",
    (width) => {
      const plan = solveConversationDetailToolbarLayout({
        ...baseInput,
        containerWidth: width,
      });
      expect(plan.effectiveChipLimit).toBeLessThanOrEqual(4);
      expect(plan.requiredWidth).toBeLessThanOrEqual(width);
    },
  );
});
