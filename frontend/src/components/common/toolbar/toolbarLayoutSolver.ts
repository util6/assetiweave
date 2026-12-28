export type ToolbarSearchMode = "full" | "compact" | "button";
export type ToolbarActionDisplay = "full" | "icon" | "overflow";
export type ToolbarControlDisplay = "inline" | "overflow";

export interface ToolbarSolverSearchSpec {
  compactWidth: number;
  fullWidth: number;
  buttonWidth: number;
}

export interface ToolbarSolverControlSpec {
  id: string;
  width: number;
  canOverflow?: boolean;
  overflowGroup?: string;
  overflowPriority?: number;
}

export interface ToolbarSolverActionSpec {
  id: string;
  groupIndex: number;
  fullWidth: number;
  iconWidth: number;
  hasLabel: boolean;
  primary?: boolean;
  canCollapseLabel?: boolean;
  canOverflow?: boolean;
  collapsePriority?: number;
  overflowPriority?: number;
}

export interface ToolbarLayoutInput {
  containerWidth: number | null;
  search?: ToolbarSolverSearchSpec | null;
  controls: readonly ToolbarSolverControlSpec[];
  actions: readonly ToolbarSolverActionSpec[];
  leadingGap?: number;
  actionsGap?: number;
  sectionGap?: number;
  separatorWidth?: number;
  overflowTriggerWidth?: number;
  previousPlan?: ToolbarLayoutPlan | null;
}

export interface ToolbarLayoutPlan {
  searchMode: ToolbarSearchMode;
  controlDisplay: Record<string, ToolbarControlDisplay>;
  actionDisplay: Record<string, ToolbarActionDisplay>;
  overflowControlIds: string[];
  overflowActionIds: string[];
  hasOverflow: boolean;
  requiredWidth: number;
  stage: 0 | 1 | 2 | 3 | 4 | 5;
}

export const TOOLBAR_HYSTERESIS_PX = 4;

const DEFAULT_LEADING_GAP = 12;
const DEFAULT_ACTIONS_GAP = 6;
const DEFAULT_SECTION_GAP = 12;
const DEFAULT_SEPARATOR_WIDTH = 9;
const DEFAULT_OVERFLOW_TRIGGER_WIDTH = 40;

type OverflowUnit =
  | { kind: "action"; id: string; priority: number }
  | { kind: "control-group"; ids: string[]; priority: number };

interface CandidateState {
  searchMode: ToolbarSearchMode;
  collapsedActionIds: Set<string>;
  overflowedControlIds: Set<string>;
  overflowedActionIds: Set<string>;
  stage: 0 | 1 | 2 | 3 | 4 | 5;
}

function measureCandidateWidth(
  input: ToolbarLayoutInput,
  state: CandidateState,
): number {
  const leadingGap = input.leadingGap ?? DEFAULT_LEADING_GAP;
  const actionsGap = input.actionsGap ?? DEFAULT_ACTIONS_GAP;
  const sectionGap = input.sectionGap ?? DEFAULT_SECTION_GAP;
  const separatorWidth = input.separatorWidth ?? DEFAULT_SEPARATOR_WIDTH;
  const overflowTriggerWidth =
    input.overflowTriggerWidth ?? DEFAULT_OVERFLOW_TRIGGER_WIDTH;

  const leadingWidths: number[] = [];
  if (input.search) {
    leadingWidths.push(
      state.searchMode === "full"
        ? input.search.fullWidth
        : state.searchMode === "compact"
          ? input.search.compactWidth
          : input.search.buttonWidth,
    );
  }
  for (const control of input.controls) {
    if (!state.overflowedControlIds.has(control.id)) {
      leadingWidths.push(control.width);
    }
  }
  const leadingWidth =
    leadingWidths.reduce((sum, width) => sum + width, 0) +
    Math.max(0, leadingWidths.length - 1) * leadingGap;

  const visibleActions = input.actions.filter(
    (action) => !state.overflowedActionIds.has(action.id),
  );
  const visibleNonPrimary = visibleActions
    .filter((action) => !action.primary)
    .sort((left, right) => left.groupIndex - right.groupIndex);
  const visiblePrimary = visibleActions.filter((action) => action.primary);
  const hasOverflow =
    state.overflowedControlIds.size > 0 || state.overflowedActionIds.size > 0;

  let actionsWidth = 0;
  let visibleActionItems = 0;
  let previousGroupIndex: number | null = null;

  for (const action of visibleNonPrimary) {
    const itemWidth =
      action.hasLabel && !state.collapsedActionIds.has(action.id)
        ? action.fullWidth
        : action.iconWidth;
    if (
      previousGroupIndex !== null &&
      previousGroupIndex !== action.groupIndex
    ) {
      actionsWidth += separatorWidth;
      visibleActionItems += 1;
    }
    actionsWidth += itemWidth;
    visibleActionItems += 1;
    previousGroupIndex = action.groupIndex;
  }

  if (hasOverflow) {
    actionsWidth += overflowTriggerWidth;
    visibleActionItems += 1;
  }

  for (const action of visiblePrimary) {
    const itemWidth =
      action.hasLabel && !state.collapsedActionIds.has(action.id)
        ? action.fullWidth
        : action.iconWidth;
    actionsWidth += itemWidth;
    visibleActionItems += 1;
  }

  if (visibleActionItems > 1) {
    actionsWidth += (visibleActionItems - 1) * actionsGap;
  }

  if (leadingWidth === 0) return actionsWidth;
  if (actionsWidth === 0) return leadingWidth;
  return leadingWidth + sectionGap + actionsWidth;
}

function buildPlan(
  input: ToolbarLayoutInput,
  state: CandidateState,
  requiredWidth: number,
): ToolbarLayoutPlan {
  const controlDisplay: Record<string, ToolbarControlDisplay> = {};
  const overflowControlIds: string[] = [];
  for (const control of input.controls) {
    if (state.overflowedControlIds.has(control.id)) {
      controlDisplay[control.id] = "overflow";
      overflowControlIds.push(control.id);
    } else {
      controlDisplay[control.id] = "inline";
    }
  }

  const actionDisplay: Record<string, ToolbarActionDisplay> = {};
  const overflowActionIds: string[] = [];
  for (const action of input.actions) {
    if (state.overflowedActionIds.has(action.id)) {
      actionDisplay[action.id] = "overflow";
      overflowActionIds.push(action.id);
    } else if (action.hasLabel && state.collapsedActionIds.has(action.id)) {
      actionDisplay[action.id] = "icon";
    } else {
      actionDisplay[action.id] = "full";
    }
  }

  return {
    searchMode: state.searchMode,
    controlDisplay,
    actionDisplay,
    overflowControlIds,
    overflowActionIds,
    hasOverflow: overflowControlIds.length > 0 || overflowActionIds.length > 0,
    requiredWidth,
    stage: state.stage,
  };
}

function buildOverflowUnits(input: ToolbarLayoutInput): OverflowUnit[] {
  const units: OverflowUnit[] = [];

  for (const action of input.actions) {
    if (action.canOverflow) {
      units.push({
        kind: "action",
        id: action.id,
        priority: action.overflowPriority ?? 40,
      });
    }
  }

  const groupedControls = new Map<string, ToolbarSolverControlSpec[]>();
  for (const control of input.controls) {
    if (control.canOverflow === false) continue;
    if (control.overflowGroup) {
      const bucket = groupedControls.get(control.overflowGroup) ?? [];
      bucket.push(control);
      groupedControls.set(control.overflowGroup, bucket);
    } else {
      units.push({
        kind: "control-group",
        ids: [control.id],
        priority: control.overflowPriority ?? 10,
      });
    }
  }

  for (const group of groupedControls.values()) {
    if (group.some((item) => item.canOverflow === false)) continue;
    const priority = Math.max(
      ...group.map((item) => item.overflowPriority ?? 10),
    );
    units.push({
      kind: "control-group",
      ids: group.map((item) => item.id),
      priority,
    });
  }

  return units.sort((left, right) => right.priority - left.priority);
}

function isStepDegeneratedInPrevious(
  previous: ToolbarLayoutPlan | null | undefined,
  stepKind:
    | "search-compact"
    | "search-button"
    | "collapse-action"
    | "overflow-action"
    | "overflow-control",
  targetId?: string,
): boolean {
  if (!previous) return false;
  switch (stepKind) {
    case "search-compact":
      return previous.searchMode !== "full";
    case "search-button":
      return previous.searchMode === "button";
    case "collapse-action":
      return Boolean(
        targetId &&
        (previous.actionDisplay[targetId] === "icon" ||
          previous.actionDisplay[targetId] === "overflow"),
      );
    case "overflow-action":
      return Boolean(
        targetId && previous.actionDisplay[targetId] === "overflow",
      );
    case "overflow-control":
      return Boolean(
        targetId && previous.controlDisplay[targetId] === "overflow",
      );
  }
}

function fitsContainer(
  requiredWidth: number,
  containerWidth: number,
  wasAlreadyDegraded: boolean,
): boolean {
  const effectiveBudget = wasAlreadyDegraded
    ? containerWidth - TOOLBAR_HYSTERESIS_PX
    : containerWidth;
  return requiredWidth <= effectiveBudget;
}

/**
 * Pure single-row responsive toolbar solver.
 *
 * Degradation order:
 * 0. Full expansion
 * 1. Compact search bar
 * 2. Search bar collapsed to icon trigger (keeps filters visible longer)
 * 3. Non-primary action labels collapsed to icons (highest collapsePriority first)
 * 4. Overflowable actions and controls moved into `···` (highest overflowPriority first;
 *    controls sharing `overflowGroup` move atomically)
 * 5. Last-resort fallback: collapse remaining primary action labels to icons
 */
export function solveToolbarLayout(
  input: ToolbarLayoutInput,
): ToolbarLayoutPlan {
  const state: CandidateState = {
    searchMode: "full",
    collapsedActionIds: new Set<string>(),
    overflowedControlIds: new Set<string>(),
    overflowedActionIds: new Set<string>(),
    stage: 0,
  };

  if (input.containerWidth === null || input.containerWidth <= 0) {
    return buildPlan(input, state, measureCandidateWidth(input, state));
  }

  const budget = input.containerWidth;
  const previous = input.previousPlan;

  const checkFit = (
    requiredWidth: number,
    degraded: boolean,
  ): ToolbarLayoutPlan | null =>
    fitsContainer(requiredWidth, budget, degraded)
      ? buildPlan(input, state, requiredWidth)
      : null;

  // Stage 0: full expansion.
  let width = measureCandidateWidth(input, state);
  let settled = checkFit(
    width,
    isStepDegeneratedInPrevious(previous, "search-compact"),
  );
  if (settled) return settled;

  // Stage 1: shrink search bar from full to compact.
  if (input.search) {
    state.searchMode = "compact";
    state.stage = 1;
    width = measureCandidateWidth(input, state);
    settled = checkFit(
      width,
      isStepDegeneratedInPrevious(previous, "search-button"),
    );
    if (settled) return settled;

    // Stage 2: collapse search bar into icon trigger before dropping filters.
    state.searchMode = "button";
    state.stage = 2;
    width = measureCandidateWidth(input, state);
    const anyActionCollapsedOrOverflowed = input.actions.some(
      (action) =>
        isStepDegeneratedInPrevious(previous, "collapse-action", action.id) ||
        isStepDegeneratedInPrevious(previous, "overflow-action", action.id),
    );
    settled = checkFit(width, anyActionCollapsedOrOverflowed);
    if (settled) return settled;
  }

  // Stage 3: collapse non-primary text action labels to icons.
  const collapsibleActions = input.actions
    .filter((action) => action.hasLabel && action.canCollapseLabel)
    .sort(
      (left, right) =>
        (right.collapsePriority ?? 60) - (left.collapsePriority ?? 60),
    );

  for (const action of collapsibleActions) {
    state.collapsedActionIds.add(action.id);
    state.stage = 3;
    width = measureCandidateWidth(input, state);
    const anyOverflowed = Boolean(previous?.hasOverflow);
    settled = checkFit(
      width,
      anyOverflowed ||
        isStepDegeneratedInPrevious(previous, "overflow-action", action.id),
    );
    if (settled) return settled;
  }

  // Stage 4: move actions and controls (or atomic groups) into `···`.
  const overflowUnits = buildOverflowUnits(input);
  for (const unit of overflowUnits) {
    if (unit.kind === "action") {
      state.overflowedActionIds.add(unit.id);
    } else {
      for (const id of unit.ids) {
        state.overflowedControlIds.add(id);
      }
    }
    state.stage = 4;
    width = measureCandidateWidth(input, state);
    const stillHadLaterOverflow = overflowUnits.some((other) => {
      if (other === unit) return false;
      if (other.kind === "action") {
        return (
          !state.overflowedActionIds.has(other.id) &&
          isStepDegeneratedInPrevious(previous, "overflow-action", other.id)
        );
      }
      return other.ids.some(
        (id) =>
          !state.overflowedControlIds.has(id) &&
          isStepDegeneratedInPrevious(previous, "overflow-control", id),
      );
    });
    settled = checkFit(width, stillHadLaterOverflow);
    if (settled) return settled;
  }

  // Stage 5: last-resort fallback — collapse remaining primary action labels.
  const fallbackActions = input.actions
    .filter(
      (action) =>
        action.hasLabel &&
        !action.canCollapseLabel &&
        !state.overflowedActionIds.has(action.id),
    )
    .sort(
      (left, right) =>
        (right.collapsePriority ?? 0) - (left.collapsePriority ?? 0),
    );

  for (const action of fallbackActions) {
    state.collapsedActionIds.add(action.id);
    state.stage = 5;
    width = measureCandidateWidth(input, state);
    settled = checkFit(width, false);
    if (settled) return settled;
  }

  return buildPlan(input, state, measureCandidateWidth(input, state));
}
