import { describe, expect, it } from "vitest";
import {
  TOOLBAR_HYSTERESIS_PX,
  solveToolbarLayout,
  type ToolbarLayoutInput,
} from "./toolbarLayoutSolver";

function makeBaseInput(containerWidth: number | null): ToolbarLayoutInput {
  return {
    containerWidth,
    search: {
      fullWidth: 220,
      compactWidth: 156,
      buttonWidth: 40,
    },
    controls: [
      { id: "view-mode", width: 76, overflowPriority: 5 },
      { id: "kind", width: 132, overflowPriority: 10 },
      { id: "status", width: 132, overflowPriority: 20 },
      {
        id: "sort",
        width: 120,
        overflowGroup: "sort",
        overflowPriority: 30,
      },
      {
        id: "sort-direction",
        width: 36,
        overflowGroup: "sort",
        overflowPriority: 30,
      },
    ],
    actions: [
      {
        id: "import",
        groupIndex: 0,
        fullWidth: 112,
        iconWidth: 40,
        hasLabel: true,
        canCollapseLabel: false,
        canOverflow: false,
      },
      {
        id: "discover",
        groupIndex: 0,
        fullWidth: 116,
        iconWidth: 40,
        hasLabel: true,
        canCollapseLabel: true,
        canOverflow: true,
        collapsePriority: 61,
        overflowPriority: 51,
      },
      {
        id: "git-pull",
        groupIndex: 0,
        fullWidth: 108,
        iconWidth: 40,
        hasLabel: true,
        canCollapseLabel: true,
        canOverflow: true,
        collapsePriority: 62,
        overflowPriority: 52,
      },
      {
        id: "refresh",
        groupIndex: 1,
        fullWidth: 40,
        iconWidth: 40,
        hasLabel: false,
        canCollapseLabel: false,
        canOverflow: true,
        overflowPriority: 43,
      },
      {
        id: "settings",
        groupIndex: 1,
        fullWidth: 40,
        iconWidth: 40,
        hasLabel: false,
        canCollapseLabel: false,
        canOverflow: true,
        overflowPriority: 44,
      },
    ],
  };
}

describe("solveToolbarLayout", () => {
  it("keeps everything fully expanded when containerWidth is null or non-positive", () => {
    for (const width of [null, 0, -100]) {
      const plan = solveToolbarLayout(makeBaseInput(width));
      expect(plan.stage).toBe(0);
      expect(plan.searchMode).toBe("full");
      expect(plan.hasOverflow).toBe(false);
      expect(Object.values(plan.controlDisplay)).toEqual([
        "inline",
        "inline",
        "inline",
        "inline",
        "inline",
      ]);
      expect(Object.values(plan.actionDisplay)).toEqual([
        "full",
        "full",
        "full",
        "full",
        "full",
      ]);
    }
  });

  it("degrades strictly in order: search compact -> search button -> collapse labels -> overflow -> primary fallback", () => {
    const full = solveToolbarLayout(makeBaseInput(1300));
    expect(full.stage).toBe(0);
    expect(full.searchMode).toBe("full");

    const compact = solveToolbarLayout(makeBaseInput(full.requiredWidth - 20));
    expect(compact.stage).toBe(1);
    expect(compact.searchMode).toBe("compact");
    expect(compact.actionDisplay["git-pull"]).toBe("full");
    expect(compact.hasOverflow).toBe(false);

    const searchBtn = solveToolbarLayout(
      makeBaseInput(compact.requiredWidth - 20),
    );
    expect(searchBtn.stage).toBe(2);
    expect(searchBtn.searchMode).toBe("button");
    expect(searchBtn.hasOverflow).toBe(false);
    expect(searchBtn.controlDisplay.kind).toBe("inline");
    expect(searchBtn.controlDisplay.status).toBe("inline");
    expect(searchBtn.actionDisplay["git-pull"]).toBe("full");

    const collapsed = solveToolbarLayout(
      makeBaseInput(searchBtn.requiredWidth - 20),
    );
    expect(collapsed.stage).toBe(3);
    expect(collapsed.searchMode).toBe("button");
    expect(collapsed.actionDisplay["git-pull"]).toBe("icon");
    expect(collapsed.actionDisplay.import).toBe("full");
    expect(collapsed.hasOverflow).toBe(false);

    const overflowed = solveToolbarLayout(
      makeBaseInput(collapsed.requiredWidth - 180),
    );
    expect(overflowed.stage).toBe(4);
    expect(overflowed.hasOverflow).toBe(true);
    expect(overflowed.actionDisplay.import).toBe("full");

    const extreme = solveToolbarLayout(makeBaseInput(120));
    expect(extreme.stage).toBe(5);
    expect(extreme.actionDisplay.import).toBe("icon");
  });

  it("moves grouped controls atomically into overflow and preserves original declaration order", () => {
    const plan = solveToolbarLayout(makeBaseInput(460));
    expect(plan.controlDisplay.sort).toBe("overflow");
    expect(plan.controlDisplay["sort-direction"]).toBe("overflow");
    const sortIndex = plan.overflowControlIds.indexOf("sort");
    const dirIndex = plan.overflowControlIds.indexOf("sort-direction");
    expect(sortIndex).toBeGreaterThanOrEqual(0);
    expect(dirIndex).toBe(sortIndex + 1);
  });

  it("removes separator width once an action group is completely overflowed", () => {
    const withGroup1: ToolbarLayoutInput = {
      containerWidth: 400,
      controls: [],
      actions: [
        {
          id: "refresh",
          groupIndex: 0,
          fullWidth: 40,
          iconWidth: 40,
          hasLabel: false,
          canOverflow: true,
          overflowPriority: 55,
        },
        {
          id: "settings",
          groupIndex: 1,
          fullWidth: 40,
          iconWidth: 40,
          hasLabel: false,
          canOverflow: true,
          overflowPriority: 45,
        },
        {
          id: "primary",
          groupIndex: 2,
          fullWidth: 100,
          iconWidth: 40,
          hasLabel: true,
          primary: true,
          canCollapseLabel: false,
          canOverflow: false,
        },
      ],
      separatorWidth: 9,
      actionsGap: 6,
      overflowTriggerWidth: 40,
    };
    const withoutOverflow = solveToolbarLayout({
      ...withGroup1,
      containerWidth: 220,
    });
    // direct(40) + gap(6) + sep(9) + gap(6) + dialog(40) + gap(6) + primary(100) = 207
    expect(withoutOverflow.requiredWidth).toBe(207);
    expect(withoutOverflow.hasOverflow).toBe(false);

    const overflowed = solveToolbarLayout({
      ...withGroup1,
      containerWidth: 200,
    });
    // direct overflows first -> sep disappears, order is dialog(40) + gap(6) + overflow(40) + gap(6) + primary(100) = 192
    expect(overflowed.actionDisplay.refresh).toBe("overflow");
    expect(overflowed.actionDisplay.settings).toBe("full");
    expect(overflowed.actionDisplay.primary).toBe("full");
    expect(overflowed.requiredWidth).toBe(192);
  });

  it("applies hysteresis to avoid jitter around transition thresholds", () => {
    const full = solveToolbarLayout(makeBaseInput(1300));
    const justBelow = solveToolbarLayout({
      ...makeBaseInput(full.requiredWidth - 1),
      previousPlan: full,
    });
    expect(justBelow.searchMode).toBe("compact");

    // Re-growing back to the exact threshold stays compact until gaining TOOLBAR_HYSTERESIS_PX.
    const atThreshold = solveToolbarLayout({
      ...makeBaseInput(full.requiredWidth),
      previousPlan: justBelow,
    });
    expect(atThreshold.searchMode).toBe("compact");

    const pastHysteresis = solveToolbarLayout({
      ...makeBaseInput(full.requiredWidth + TOOLBAR_HYSTERESIS_PX),
      previousPlan: justBelow,
    });
    expect(pastHysteresis.searchMode).toBe("full");
  });

  it.each([1152, 1000, 896, 744, 560])(
    "always fits within container budget for Sources-like toolbar at %ipx",
    (width) => {
      const plan = solveToolbarLayout(makeBaseInput(width));
      expect(plan.requiredWidth).toBeLessThanOrEqual(width);
    },
  );
});
