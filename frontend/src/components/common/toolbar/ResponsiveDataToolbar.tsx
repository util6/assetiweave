import clsx from "clsx";
import {
  Fragment,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { toolbarSurfaceRecipe } from "../../../theme/recipes";
import { LazyTooltip } from "../../ui/tooltip";
import {
  ToolbarOverflowMenu,
  type ToolbarOverflowLabels,
} from "./ToolbarOverflowMenu";
import {
  DebouncedToolbarSearch,
  ToolbarSearch,
  type ToolbarSearchLabels,
} from "./ToolbarSearch";
import {
  solveToolbarLayout,
  type ToolbarLayoutPlan,
  type ToolbarSolverActionSpec,
  type ToolbarSolverControlSpec,
} from "./toolbarLayoutSolver";
import {
  ToolbarLayoutContext,
  estimateTextWidthPx,
  resolveToolbarDensity,
  useToolbarContainerWidth,
} from "./useToolbarContainerWidth";

export interface ResponsiveToolbarSearchConfig {
  ariaLabel?: string;
  className?: string;
  commitDelayMs?: number;
  commitImmediatelyWhen?: (value: string) => boolean;
  compactWidth?: number;
  debounced?: boolean;
  fullWidth?: number;
  labels?: ToolbarSearchLabels;
  onChange: (value: string) => void;
  placeholder: string;
  resetSignal?: string;
  searching?: boolean;
  submitLabel?: string;
  value: string;
}

export interface ResponsiveToolbarControlItem {
  id: string;
  activeCount?: number;
  canOverflow?: boolean;
  estimatedWidth?: number;
  overflowGroup?: string;
  overflowPriority?: number;
  render: () => ReactNode;
}

export type ToolbarActionRole = "direct" | "dialog" | "primary";

export interface ResponsiveToolbarActionItem {
  id: string;
  canCollapseLabel?: boolean;
  canOverflow?: boolean;
  collapsePriority?: number;
  disabled?: boolean;
  groupIndex?: number;
  icon: ReactNode;
  label: string;
  onClick?: () => void;
  overflowPriority?: number;
  primary?: boolean;
  role?: ToolbarActionRole;
  text?: string;
}

export interface ResponsiveDataToolbarProps {
  actions: readonly ResponsiveToolbarActionItem[];
  ariaLabel: string;
  className?: string;
  compact?: boolean;
  containerWidthOverride?: number | null;
  controls: readonly ResponsiveToolbarControlItem[];
  overflowLabels?: ToolbarOverflowLabels;
  search?: ResponsiveToolbarSearchConfig | null;
  sticky?: boolean;
  stickyBleed?: boolean;
}

const DEFAULT_SEARCH_FULL_WIDTH = 220;
const DEFAULT_SEARCH_COMPACT_WIDTH = 156;
const DEFAULT_SEARCH_BUTTON_WIDTH = 40;
const DEFAULT_ICON_ACTION_WIDTH = 40;

function estimateActionFullWidth(action: ResponsiveToolbarActionItem): number {
  if (!action.text) return DEFAULT_ICON_ACTION_WIDTH;
  return Math.max(84, estimateTextWidthPx(action.text) + 46);
}

function resolveActionRole(
  action: ResponsiveToolbarActionItem,
): ToolbarActionRole {
  if (action.primary || action.role === "primary") return "primary";
  if (action.role === "dialog") return "dialog";
  return "direct";
}

function resolveActionGroupIndex(action: ResponsiveToolbarActionItem): number {
  if (action.groupIndex !== undefined) return action.groupIndex;
  const role = resolveActionRole(action);
  if (role === "primary") return 2;
  if (role === "dialog") return 1;
  return 0;
}

function estimateControlWidth(control: ResponsiveToolbarControlItem): number {
  if (
    typeof control.estimatedWidth === "number" &&
    control.estimatedWidth > 0
  ) {
    return control.estimatedWidth;
  }
  if (control.id === "sort-direction") return 36;
  if (control.id === "view-mode") return 76;
  return 132;
}

export function ResponsiveDataToolbar({
  actions,
  ariaLabel,
  className,
  compact = false,
  containerWidthOverride,
  controls,
  overflowLabels,
  search,
  sticky = false,
  stickyBleed = false,
}: ResponsiveDataToolbarProps) {
  const rootRef = useRef<HTMLElement | null>(null);
  const controlNodeRefs = useRef<Map<string, HTMLDivElement>>(new Map());
  const actionNodeRefs = useRef<Map<string, HTMLButtonElement>>(new Map());
  const measuredControlWidthsRef = useRef<Map<string, number>>(new Map());
  const measuredActionWidthsRef = useRef<Map<string, number>>(new Map());
  const previousPlanRef = useRef<ToolbarLayoutPlan | null>(null);
  const [measureVersion, setMeasureVersion] = useState(0);

  const containerWidth = useToolbarContainerWidth(
    rootRef,
    containerWidthOverride,
  );

  const controlSpecs = useMemo<ToolbarSolverControlSpec[]>(
    () =>
      controls.map((control) => ({
        id: control.id,
        width:
          measuredControlWidthsRef.current.get(control.id) ??
          estimateControlWidth(control),
        canOverflow: control.canOverflow,
        overflowGroup: control.overflowGroup,
        overflowPriority: control.overflowPriority,
      })),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [controls, measureVersion],
  );

  const actionSpecs = useMemo<ToolbarSolverActionSpec[]>(
    () =>
      actions.map((action, index) => {
        const role = resolveActionRole(action);
        const isPrimary = role === "primary";
        const isDialog = role === "dialog";
        return {
          id: action.id,
          groupIndex: resolveActionGroupIndex(action),
          fullWidth:
            measuredActionWidthsRef.current.get(action.id) ??
            estimateActionFullWidth(action),
          iconWidth: DEFAULT_ICON_ACTION_WIDTH,
          hasLabel: Boolean(action.text),
          primary: isPrimary,
          canCollapseLabel: action.canCollapseLabel ?? !isPrimary,
          canOverflow: action.canOverflow ?? !isPrimary,
          collapsePriority:
            action.collapsePriority ??
            (action.text
              ? isDialog
                ? 60 + index
                : isPrimary
                  ? 0
                  : 70 + index
              : 0),
          overflowPriority:
            action.overflowPriority ??
            (isDialog ? 45 + index : isPrimary ? 0 : 55 + index),
        };
      }),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [actions, measureVersion],
  );

  const plan = useMemo(() => {
    const leadingGap = compact ? 8 : 12;
    const sectionGap = compact ? 8 : 12;
    const nextPlan = solveToolbarLayout({
      containerWidth,
      search: search
        ? {
            fullWidth: search.fullWidth ?? DEFAULT_SEARCH_FULL_WIDTH,
            compactWidth: search.compactWidth ?? DEFAULT_SEARCH_COMPACT_WIDTH,
            buttonWidth: DEFAULT_SEARCH_BUTTON_WIDTH,
          }
        : null,
      controls: controlSpecs,
      actions: actionSpecs,
      leadingGap,
      actionsGap: 6,
      sectionGap,
      separatorWidth: 9,
      overflowTriggerWidth: 40,
      previousPlan: previousPlanRef.current,
    });
    return nextPlan;
  }, [actionSpecs, compact, containerWidth, controlSpecs, search]);

  useLayoutEffect(() => {
    previousPlanRef.current = plan;
  }, [plan]);

  useLayoutEffect(() => {
    if (containerWidth === null || containerWidth <= 0) return;
    let changed = false;

    for (const control of controls) {
      if (plan.controlDisplay[control.id] !== "inline") continue;
      const node = controlNodeRefs.current.get(control.id);
      if (!node) continue;
      const rect = node.getBoundingClientRect();
      const width = Math.round(rect.width);
      if (width <= 0 || rect.height <= 0 || width >= containerWidth) continue;
      const prev = measuredControlWidthsRef.current.get(control.id);
      if (prev === undefined || Math.abs(prev - width) > 2) {
        measuredControlWidthsRef.current.set(control.id, width);
        changed = true;
      }
    }

    for (const action of actions) {
      if (plan.actionDisplay[action.id] !== "full") continue;
      const node = actionNodeRefs.current.get(action.id);
      if (!node) continue;
      const rect = node.getBoundingClientRect();
      const width = Math.round(rect.width);
      if (width <= 0 || rect.height <= 0 || width >= containerWidth) continue;
      const prev = measuredActionWidthsRef.current.get(action.id);
      if (prev === undefined || Math.abs(prev - width) > 2) {
        measuredActionWidthsRef.current.set(action.id, width);
        changed = true;
      }
    }

    if (changed) {
      setMeasureVersion((version) => version + 1);
    }
  }, [actions, containerWidth, controls, plan]);

  const inlineControls = controls.filter(
    (control) => plan.controlDisplay[control.id] === "inline",
  );
  const overflowControls = controls.filter(
    (control) => plan.controlDisplay[control.id] === "overflow",
  );
  const visibleActions = actions.filter(
    (action) => plan.actionDisplay[action.id] !== "overflow",
  );
  const nonPrimaryVisibleActions = visibleActions
    .filter((action) => resolveActionRole(action) !== "primary")
    .sort(
      (left, right) =>
        resolveActionGroupIndex(left) - resolveActionGroupIndex(right),
    );
  const primaryVisibleActions = visibleActions.filter(
    (action) => resolveActionRole(action) === "primary",
  );
  const overflowActions = actions.filter(
    (action) => plan.actionDisplay[action.id] === "overflow",
  );

  const renderActionButton = (action: ResponsiveToolbarActionItem) => {
    const isPrimary = resolveActionRole(action) === "primary";
    const isCollapsed =
      !action.text || plan.actionDisplay[action.id] === "icon";
    const button = (
      <button
        aria-label={action.label}
        className={toolbarSurfaceRecipe({
          tone: isPrimary ? "primary" : "neutral",
          className: clsx(
            "h-10 gap-1.5",
            isCollapsed
              ? "w-10 px-0"
              : "min-w-[5.25rem] px-2.5 text-body-sm font-semibold",
          ),
        })}
        data-toolbar-action-role={resolveActionRole(action)}
        data-toolbar-collapsed={isCollapsed ? "true" : undefined}
        data-toolbar-control="action"
        disabled={action.disabled}
        onClick={action.onClick}
        ref={(node) => {
          if (node) {
            actionNodeRefs.current.set(action.id, node);
          } else {
            actionNodeRefs.current.delete(action.id);
          }
        }}
        type="button"
      >
        {action.icon}
        {!isCollapsed && action.text ? (
          <span className="whitespace-nowrap">{action.text}</span>
        ) : null}
      </button>
    );

    return (
      <LazyTooltip content={action.label} side="bottom">
        {button}
      </LazyTooltip>
    );
  };

  const layoutContextValue = useMemo(
    () => ({
      containerWidth,
      density: resolveToolbarDensity(containerWidth),
      inToolbar: true,
      responsive: true,
    }),
    [containerWidth],
  );

  const searchBarClassName =
    plan.searchMode === "full"
      ? clsx("w-[13.75rem] min-w-[11rem] shrink", search?.className)
      : plan.searchMode === "compact"
        ? "w-[9.75rem] min-w-[9.75rem] shrink-0"
        : undefined;

  return (
    <ToolbarLayoutContext.Provider value={layoutContextValue}>
      <section
        aria-label={ariaLabel}
        className={clsx(
          "grid w-full min-w-0 grid-cols-[minmax(0,1fr)_auto] items-center gap-3",
          compact && "gap-2",
          sticky &&
            "sticky top-[calc(var(--app-toolbar-top)+var(--app-notification-offset,0px))] z-10 border-b border-theme-card-border/45 bg-theme-toolbar/70 px-[var(--app-page-x)] py-[var(--app-toolbar-y)] shadow-[var(--theme-shadow-toolbar)] backdrop-blur-xl",
          sticky && stickyBleed && "toolbar-bleed -mx-[var(--app-page-x)]",
          className,
        )}
        data-toolbar-responsive="true"
        data-toolbar-root=""
        data-toolbar-search-mode={search ? plan.searchMode : undefined}
        ref={rootRef}
      >
        <div
          className={clsx(
            "flex min-w-0 flex-nowrap items-center gap-3",
            compact && "gap-2",
          )}
          data-toolbar-leading=""
        >
          {search ? (
            search.debounced === false ? (
              <ToolbarSearch
                ariaLabel={search.ariaLabel}
                className={searchBarClassName}
                labels={search.labels}
                mode={plan.searchMode}
                onChange={(nextValue) => search.onChange(nextValue)}
                placeholder={search.placeholder}
                searching={search.searching}
                value={search.value}
              />
            ) : (
              <DebouncedToolbarSearch
                ariaLabel={search.ariaLabel}
                className={searchBarClassName}
                commitDelayMs={search.commitDelayMs ?? 700}
                commitImmediatelyWhen={search.commitImmediatelyWhen}
                labels={search.labels}
                mode={plan.searchMode}
                onChange={search.onChange}
                placeholder={search.placeholder}
                resetSignal={search.resetSignal}
                searching={search.searching}
                submitLabel={search.submitLabel}
                value={search.value}
              />
            )
          ) : null}
          {inlineControls.map((control) => (
            <div
              className="flex min-w-0 shrink-0 items-center"
              data-toolbar-control-id={control.id}
              key={control.id}
              ref={(node) => {
                if (node) {
                  controlNodeRefs.current.set(control.id, node);
                } else {
                  controlNodeRefs.current.delete(control.id);
                }
              }}
            >
              {control.render()}
            </div>
          ))}
        </div>

        <div
          className="flex min-w-max shrink-0 flex-nowrap items-center justify-end gap-1.5"
          data-toolbar-actions=""
        >
          {nonPrimaryVisibleActions.map((action, index) => {
            const previous =
              index > 0 ? nonPrimaryVisibleActions[index - 1] : null;
            const showSeparator =
              previous !== null &&
              resolveActionGroupIndex(previous) !==
                resolveActionGroupIndex(action);
            return (
              <Fragment key={action.id}>
                {showSeparator ? (
                  <span
                    aria-hidden="true"
                    className="mx-1 h-6 w-px shrink-0 bg-theme-control-border"
                  />
                ) : null}
                {renderActionButton(action)}
              </Fragment>
            );
          })}
          {plan.hasOverflow ? (
            <ToolbarOverflowMenu
              actions={overflowActions}
              controls={overflowControls}
              labels={overflowLabels}
            />
          ) : null}
          {primaryVisibleActions.map((action) => (
            <Fragment key={action.id}>{renderActionButton(action)}</Fragment>
          ))}
        </div>
      </section>
    </ToolbarLayoutContext.Provider>
  );
}
