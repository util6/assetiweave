import clsx from "clsx";
import { MoreHorizontal } from "lucide-react";
import { useId, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { toolbarSurfaceRecipe } from "../../../theme/recipes";
import { TruncatedText } from "../../foundation/TruncatedText";
import { LazyTooltip } from "../../ui/tooltip";
import { useAnchoredPopover } from "../useAnchoredPopover";

export interface ToolbarOverflowActionItem {
  id: string;
  disabled?: boolean;
  icon: ReactNode;
  label: string;
  onClick?: () => void;
  primary?: boolean;
  text?: string;
}

export interface ToolbarOverflowControlItem {
  id: string;
  activeCount?: number;
  overflowGroup?: string;
  render: () => ReactNode;
}

export interface ToolbarOverflowLabels {
  actionsSection?: string;
  controlsSection?: string;
  more?: string;
  moreWithActiveFilters?: (count: number) => string;
}

export interface ToolbarOverflowMenuProps {
  actions: readonly ToolbarOverflowActionItem[];
  controls: readonly ToolbarOverflowControlItem[];
  labels?: ToolbarOverflowLabels;
}

const DEFAULT_OVERFLOW_LABELS: Required<ToolbarOverflowLabels> = {
  actionsSection: "操作",
  controlsSection: "筛选与排序",
  more: "更多选项",
  moreWithActiveFilters: (count) => `更多选项（含 ${count} 项已启用筛选）`,
};

const OVERFLOW_POPOVER_WIDTH = 288;

interface ControlRenderRow {
  key: string;
  grouped: boolean;
  items: readonly ToolbarOverflowControlItem[];
}

function groupOverflowControls(
  controls: readonly ToolbarOverflowControlItem[],
): ControlRenderRow[] {
  const rows: ControlRenderRow[] = [];
  for (const control of controls) {
    const previous = rows[rows.length - 1];
    if (
      control.overflowGroup &&
      previous?.grouped &&
      previous.key === control.overflowGroup
    ) {
      rows[rows.length - 1] = {
        ...previous,
        items: [...previous.items, control],
      };
    } else {
      rows.push({
        key: control.overflowGroup ?? control.id,
        grouped: Boolean(control.overflowGroup),
        items: [control],
      });
    }
  }
  return rows;
}

export function ToolbarOverflowMenu({
  actions,
  controls,
  labels,
}: ToolbarOverflowMenuProps) {
  const popoverId = useId();
  const resolvedLabels = { ...DEFAULT_OVERFLOW_LABELS, ...labels };
  const totalCount = actions.length + controls.length;
  const activeFilterCount = controls.reduce(
    (sum, control) => sum + (control.activeCount ?? 0),
    0,
  );
  const { open, position, popoverRef, setOpen, toggle, triggerRef } =
    useAnchoredPopover({
      align: "end",
      ignoreOutsideSelector: "[data-toolbar-dropdown-content]",
      ignoreScrollInsidePopover: true,
      repositionKey: `${actions.length}:${controls.length}`,
      width: OVERFLOW_POPOVER_WIDTH,
    });

  if (totalCount === 0) return null;

  const triggerLabel =
    activeFilterCount > 0
      ? resolvedLabels.moreWithActiveFilters(activeFilterCount)
      : resolvedLabels.more;
  const controlRows = groupOverflowControls(controls);

  return (
    <>
      <LazyTooltip content={triggerLabel} disabled={open} side="bottom">
        <button
          aria-controls={open ? popoverId : undefined}
          aria-expanded={open}
          aria-haspopup="dialog"
          aria-label={triggerLabel}
          className={toolbarSurfaceRecipe({
            tone: activeFilterCount > 0 || open ? "active" : "neutral",
            className: "relative h-10 w-10 shrink-0 px-0",
          })}
          data-active-filter-count={activeFilterCount}
          data-overflow-count={totalCount}
          data-toolbar-control="overflow-trigger"
          onClick={toggle}
          ref={triggerRef}
          type="button"
        >
          <MoreHorizontal aria-hidden="true" size={18} />
          {activeFilterCount > 0 ? (
            <span
              aria-hidden="true"
              className="absolute right-1.5 top-1.5 size-2 rounded-full border border-theme-card bg-primary shadow-[0_0_6px_rgb(var(--theme-glow)/0.45)]"
              data-toolbar-overflow-active-dot=""
            />
          ) : null}
        </button>
      </LazyTooltip>

      {open && typeof document !== "undefined"
        ? createPortal(
            <div
              aria-label={resolvedLabels.more}
              className="fixed z-[95] flex flex-col gap-2 rounded-2xl border border-theme-card-border/80 bg-theme-card/95 p-2.5 text-on-surface shadow-[var(--theme-shadow-modal),0_0_26px_rgb(var(--theme-glow)/0.12),inset_0_1px_0_rgb(var(--theme-inset-highlight)/0.18)] backdrop-blur-xl"
              data-toolbar-overflow-popover=""
              id={popoverId}
              ref={popoverRef}
              role="dialog"
              style={{
                left: position.left,
                top: position.top,
                width: position.width,
              }}
            >
              {actions.length > 0 ? (
                <div className="flex flex-col gap-1">
                  <div className="px-2 py-0.5 text-caption font-medium text-on-surface-variant">
                    {resolvedLabels.actionsSection}
                  </div>
                  {actions.map((action) => (
                    <button
                      className={clsx(
                        "flex h-9 w-full items-center gap-2.5 rounded-xl px-2.5 text-left text-body-sm transition-[background-color,color] duration-200 disabled:cursor-not-allowed disabled:opacity-50",
                        action.primary
                          ? "bg-primary/12 font-semibold text-primary hover:bg-primary/18"
                          : "text-on-surface-variant hover:bg-theme-control-hover hover:text-on-surface",
                      )}
                      disabled={action.disabled}
                      key={action.id}
                      onClick={() => {
                        setOpen(false);
                        action.onClick?.();
                      }}
                      type="button"
                    >
                      <span className="grid size-4 shrink-0 place-items-center">
                        {action.icon}
                      </span>
                      <TruncatedText className="min-w-0 flex-1">
                        {action.text ?? action.label}
                      </TruncatedText>
                    </button>
                  ))}
                </div>
              ) : null}

              {actions.length > 0 && controls.length > 0 ? (
                <div
                  aria-hidden="true"
                  className="h-px shrink-0 bg-theme-control-border/65"
                />
              ) : null}

              {controls.length > 0 ? (
                <div className="flex flex-col gap-1.5">
                  <div className="px-2 py-0.5 text-caption font-medium text-on-surface-variant">
                    {resolvedLabels.controlsSection}
                  </div>
                  {controlRows.map((row) =>
                    row.grouped && row.items.length > 1 ? (
                      <div
                        className="flex min-w-0 items-center gap-1.5 [&>*:first-child]:min-w-0 [&>*:first-child]:flex-1 [&>[data-toolbar-control='dropdown']]:max-w-none"
                        key={row.key}
                      >
                        {row.items.map((item) => (
                          <div
                            className="flex min-w-0 items-center"
                            key={item.id}
                          >
                            {item.render()}
                          </div>
                        ))}
                      </div>
                    ) : (
                      <div
                        className="flex w-full min-w-0 items-center [&>[data-toolbar-control='dropdown']]:w-full [&>[data-toolbar-control='dropdown']]:max-w-none [&>[data-toolbar-control='dropdown']]:justify-between"
                        key={row.key}
                      >
                        {row.items[0]?.render()}
                      </div>
                    ),
                  )}
                </div>
              ) : null}
            </div>,
            document.body,
          )
        : null}
    </>
  );
}
