import * as DropdownMenuPrimitive from "@radix-ui/react-dropdown-menu";
import clsx from "clsx";
import { Check, ChevronDown } from "lucide-react";
import {
  forwardRef,
  useMemo,
  useRef,
  useState,
  type ButtonHTMLAttributes,
  type ReactNode,
} from "react";
import { toolbarIconRecipe, toolbarSurfaceRecipe } from "../../theme/recipes";
import { TruncatedText } from "../foundation/TruncatedText";
import { LazyTooltip } from "../ui/tooltip";
import {
  ToolbarLayoutContext,
  resolveToolbarDensity,
  useToolbarContainerWidth,
} from "./toolbar/useToolbarContainerWidth";

export {
  ResponsiveDataToolbar,
  type ResponsiveDataToolbarProps,
  type ResponsiveToolbarActionItem,
  type ResponsiveToolbarControlItem,
  type ResponsiveToolbarSearchConfig,
  type ToolbarActionRole,
} from "./toolbar/ResponsiveDataToolbar";
export {
  ToolbarOverflowMenu,
  type ToolbarOverflowActionItem,
  type ToolbarOverflowControlItem,
  type ToolbarOverflowLabels,
  type ToolbarOverflowMenuProps,
} from "./toolbar/ToolbarOverflowMenu";
export {
  DebouncedToolbarSearch,
  ToolbarSearch,
  type ToolbarSearchLabels,
} from "./toolbar/ToolbarSearch";
export {
  TOOLBAR_HYSTERESIS_PX,
  solveToolbarLayout,
  type ToolbarActionDisplay,
  type ToolbarControlDisplay,
  type ToolbarLayoutInput,
  type ToolbarLayoutPlan,
  type ToolbarSearchMode,
  type ToolbarSolverActionSpec,
  type ToolbarSolverControlSpec,
  type ToolbarSolverSearchSpec,
} from "./toolbar/toolbarLayoutSolver";
export {
  ToolbarLayoutContext,
  estimateTextWidthPx,
  resolveToolbarDensity,
  useToolbarContainerWidth,
  useToolbarLayout,
  type ToolbarDensity,
  type ToolbarLayoutContextValue,
} from "./toolbar/useToolbarContainerWidth";

export type ToolbarViewMode = "list" | "columns" | "grid";

export interface ToolbarViewOption<Value extends string = ToolbarViewMode> {
  icon: ReactNode;
  label: string;
  value: Value;
}

export interface ToolbarSelectOption<Value extends string = string> {
  label: string;
  swatchClassName?: string;
  value: Value;
}

export function DataToolbar({
  actions,
  ariaLabel,
  className,
  compact = false,
  containerWidthOverride,
  leading,
  overflowMode = "legacy",
  sticky = false,
  stickyBleed = false,
}: {
  actions: ReactNode;
  ariaLabel: string;
  className?: string;
  compact?: boolean;
  containerWidthOverride?: number | null;
  leading: ReactNode;
  overflowMode?: "legacy" | "responsive";
  sticky?: boolean;
  stickyBleed?: boolean;
}) {
  const rootRef = useRef<HTMLElement | null>(null);
  const containerWidth = useToolbarContainerWidth(
    rootRef,
    containerWidthOverride,
  );
  const isResponsive = overflowMode === "responsive";
  const layoutContextValue = useMemo(
    () => ({
      containerWidth,
      density: resolveToolbarDensity(containerWidth),
      inToolbar: true,
      responsive: isResponsive,
    }),
    [containerWidth, isResponsive],
  );

  return (
    <ToolbarLayoutContext.Provider value={layoutContextValue}>
      <section
        aria-label={ariaLabel}
        className={clsx(
          "grid w-full min-w-0 grid-cols-[minmax(0,1fr)_auto] items-center gap-3 overflow-hidden",
          compact && "gap-2",
          sticky &&
            "sticky top-[calc(var(--app-toolbar-top)+var(--app-notification-offset,0px))] z-10 border-b border-theme-card-border/45 bg-theme-toolbar/70 px-[var(--app-page-x)] py-[var(--app-toolbar-y)] shadow-[var(--theme-shadow-toolbar)] backdrop-blur-xl",
          sticky && stickyBleed && "toolbar-bleed -mx-[var(--app-page-x)]",
          className,
        )}
        data-toolbar-responsive={isResponsive ? "true" : undefined}
        data-toolbar-root=""
        ref={rootRef}
      >
        <div
          className={clsx(
            "flex min-w-0 flex-nowrap items-center gap-3",
            !isResponsive &&
              "toolbar-overflow-viewport overflow-x-auto overflow-y-hidden",
            compact && "gap-2",
          )}
          data-toolbar-leading=""
        >
          {leading}
        </div>
        <div
          className="flex min-w-max shrink-0 flex-nowrap items-center justify-end gap-1.5"
          data-toolbar-actions=""
        >
          {actions}
        </div>
      </section>
    </ToolbarLayoutContext.Provider>
  );
}

export function ToolbarCluster({
  ariaLabel,
  children,
  className,
  noScroll = false,
}: {
  ariaLabel: string;
  children: ReactNode;
  className?: string;
  noScroll?: boolean;
}) {
  return (
    <div
      aria-label={ariaLabel}
      className={clsx(
        "inline-flex min-h-10 min-w-0 max-w-full flex-nowrap items-center gap-1.5 px-2.5 py-1.5 text-body-sm [&>*]:shrink-0 [&>*]:whitespace-nowrap",
        !noScroll &&
          "toolbar-overflow-viewport overflow-x-auto overflow-y-hidden",
        toolbarSurfaceRecipe({ tone: "container", className: "" }),
        className,
      )}
      role="group"
    >
      {children}
    </div>
  );
}

export function ToolbarViewToggle<Value extends string = ToolbarViewMode>({
  ariaLabel,
  onChange,
  options,
  value,
}: {
  ariaLabel: string;
  onChange: (value: Value) => void;
  options: ToolbarViewOption<Value>[];
  value: Value;
}) {
  return (
    <div
      aria-label={ariaLabel}
      className={toolbarSurfaceRecipe({
        tone: "container",
        className: "flex h-10 shrink-0 items-center gap-0.5 p-1",
      })}
      role="group"
    >
      {options.map((option) => (
        <LazyTooltip content={option.label} key={option.value} side="bottom">
          <button
            aria-label={option.label}
            aria-pressed={value === option.value}
            className={toolbarIconRecipe({
              active: value === option.value,
              className: "size-8 text-on-surface-variant",
            })}
            onClick={() => onChange(option.value)}
            type="button"
          >
            {option.icon}
          </button>
        </LazyTooltip>
      ))}
    </div>
  );
}

export function ToolbarActionButton({
  collapsed = false,
  disabled = false,
  icon,
  label,
  onClick,
  primary = false,
  text,
}: {
  collapsed?: boolean;
  disabled?: boolean;
  icon: ReactNode;
  label: string;
  onClick?: () => void;
  primary?: boolean;
  text?: string;
}) {
  const showText = Boolean(text && !collapsed);
  return (
    <LazyTooltip content={label} side="bottom">
      <button
        aria-label={label}
        className={toolbarSurfaceRecipe({
          tone: primary ? "primary" : "neutral",
          className: clsx(
            "h-10 gap-1.5",
            showText
              ? "min-w-[5.25rem] px-2.5 text-body-sm font-semibold"
              : collapsed
                ? "w-10 px-0"
                : "w-9",
          ),
        })}
        data-toolbar-collapsed={collapsed ? "true" : undefined}
        data-toolbar-control="action"
        disabled={disabled}
        onClick={onClick}
        type="button"
      >
        {icon}
        {showText && <span className="whitespace-nowrap">{text}</span>}
      </button>
    </LazyTooltip>
  );
}

export function ToolbarTextButton({
  disabled = false,
  icon,
  label,
  onClick,
}: {
  disabled?: boolean;
  icon: ReactNode;
  label: string;
  onClick?: () => void;
}) {
  return (
    <button
      className={toolbarSurfaceRecipe({ className: "h-10 gap-1.5 px-2.5" })}
      disabled={disabled}
      data-toolbar-control="text"
      onClick={onClick}
      type="button"
    >
      {icon}
      <span>{label}</span>
    </button>
  );
}

const DROPDOWN_ACTION_ITEM_CLASS =
  "h-8 w-full rounded-xl px-2 text-left text-body-sm text-on-surface-variant transition-[background-color,color] duration-200 hover:bg-theme-control-hover hover:text-on-surface";

export function ToolbarMultiSelectDropdown<Value extends string>({
  allLabel,
  ariaLabel,
  clearLabel,
  emptyLabel,
  footerAction,
  icon,
  label,
  onClear,
  onToggleValue,
  options,
  selectedValues,
}: {
  allLabel: string;
  ariaLabel: string;
  clearLabel: string;
  emptyLabel: string;
  footerAction?: { label: string; onSelect: () => void };
  icon?: ReactNode;
  label: string;
  onClear: () => void;
  onToggleValue: (value: Value) => void;
  options: ToolbarSelectOption<Value>[];
  selectedValues: Value[];
}) {
  const [open, setOpen] = useState(false);
  const selectedSet = useMemo(() => new Set(selectedValues), [selectedValues]);
  const selectedCount = selectedValues.length;

  return (
    <DropdownMenuPrimitive.Root onOpenChange={setOpen} open={open}>
      <DropdownMenuPrimitive.Trigger asChild>
        <ToolbarDropdownButton
          active={selectedCount > 0 || open}
          ariaLabel={ariaLabel}
          expanded={open}
          icon={icon}
          label={selectedCount > 0 ? `${label}(${selectedCount})` : allLabel}
        />
      </DropdownMenuPrimitive.Trigger>
      <DropdownMenuPrimitive.Portal>
        <ToolbarDropdownContent>
          <div className="flex max-h-[min(22rem,var(--radix-dropdown-menu-content-available-height))] flex-col gap-1 overflow-y-auto pr-1">
            <ToolbarDropdownCheckItem
              checked={selectedCount === 0}
              label={allLabel}
              onChange={onClear}
            />
            {options.length === 0 ? (
              <div className="px-2 py-2 text-body-sm text-outline">
                {emptyLabel}
              </div>
            ) : (
              options.map((option) => (
                <ToolbarDropdownCheckItem
                  checked={selectedSet.has(option.value)}
                  key={option.value}
                  label={option.label}
                  onChange={() => onToggleValue(option.value)}
                  swatchClassName={option.swatchClassName}
                />
              ))
            )}
          </div>
          {selectedCount > 0 && (
            <>
              <DropdownMenuPrimitive.Separator className="my-2 h-px bg-theme-control-border" />
              <button
                className={DROPDOWN_ACTION_ITEM_CLASS}
                onClick={onClear}
                type="button"
              >
                {clearLabel}
              </button>
            </>
          )}
          {footerAction ? (
            <>
              <DropdownMenuPrimitive.Separator className="my-2 h-px bg-theme-control-border" />
              <DropdownMenuPrimitive.Item asChild>
                <button
                  className={DROPDOWN_ACTION_ITEM_CLASS}
                  onClick={() => {
                    setOpen(false);
                    footerAction.onSelect();
                  }}
                  type="button"
                >
                  {footerAction.label}
                </button>
              </DropdownMenuPrimitive.Item>
            </>
          ) : null}
        </ToolbarDropdownContent>
      </DropdownMenuPrimitive.Portal>
    </DropdownMenuPrimitive.Root>
  );
}

export function ToolbarSingleSelectDropdown<Value extends string>({
  active = false,
  ariaLabel,
  icon,
  onChange,
  options,
  value,
}: {
  active?: boolean;
  ariaLabel: string;
  icon?: ReactNode;
  onChange: (value: Value) => void;
  options: ToolbarSelectOption<Value>[];
  value: Value;
}) {
  const [open, setOpen] = useState(false);
  const selectedOption = useMemo(
    () => options.find((option) => option.value === value) ?? null,
    [options, value],
  );

  return (
    <DropdownMenuPrimitive.Root onOpenChange={setOpen} open={open}>
      <DropdownMenuPrimitive.Trigger asChild>
        <ToolbarDropdownButton
          active={active || open}
          ariaLabel={ariaLabel}
          expanded={open}
          icon={icon}
          label={selectedOption?.label ?? ariaLabel}
        />
      </DropdownMenuPrimitive.Trigger>
      <DropdownMenuPrimitive.Portal>
        <ToolbarDropdownContent>
          <div className="flex max-h-[min(22rem,var(--radix-dropdown-menu-content-available-height))] flex-col gap-1 overflow-y-auto pr-1">
            {options.map((option) => {
              const selected = option.value === value;
              return (
                <DropdownMenuPrimitive.Item
                  className={clsx(
                    "grid h-9 cursor-default grid-cols-[minmax(0,1fr)_1rem] items-center gap-3 rounded-xl px-2 text-left text-body-sm outline-none transition-[background-color,color] duration-200",
                    selected
                      ? "bg-theme-control-hover text-primary"
                      : "text-on-surface-variant hover:bg-theme-control-hover hover:text-on-surface",
                  )}
                  key={option.value}
                  onClick={() => {
                    onChange(option.value);
                  }}
                >
                  <TruncatedText>{option.label}</TruncatedText>
                  {selected && <Check size={15} />}
                </DropdownMenuPrimitive.Item>
              );
            })}
          </div>
        </ToolbarDropdownContent>
      </DropdownMenuPrimitive.Portal>
    </DropdownMenuPrimitive.Root>
  );
}

export function ToolbarSortDirectionButton({
  direction,
  label,
  onClick,
  title,
}: {
  direction: "asc" | "desc";
  label: string;
  onClick: () => void;
  title: string;
}) {
  return (
    <LazyTooltip content={title} side="bottom">
      <button
        aria-label={label}
        className={toolbarSurfaceRecipe({
          className: "h-10 w-9 px-0 text-body-sm font-semibold",
        })}
        data-toolbar-control="sort-direction"
        onClick={onClick}
        type="button"
      >
        {direction === "desc" ? "↓" : "↑"}
      </button>
    </LazyTooltip>
  );
}

export function ToolbarSeparator() {
  return (
    <span
      className="mx-1 h-6 w-px shrink-0 bg-theme-control-border"
      aria-hidden="true"
    />
  );
}

const ToolbarDropdownButton = forwardRef<
  HTMLButtonElement,
  ToolbarDropdownButtonProps
>(function ToolbarDropdownButton(
  { active, ariaLabel, expanded, icon, label, ...buttonProps },
  ref,
) {
  return (
    <button
      {...buttonProps}
      aria-label={ariaLabel}
      className={toolbarSurfaceRecipe({
        tone: active ? "active" : "neutral",
        className: clsx(
          "h-10 max-w-[11.5rem] gap-1.5 px-2.5",
          buttonProps.className,
        ),
      })}
      data-toolbar-control="dropdown"
      ref={ref}
      type="button"
    >
      {icon}
      <TruncatedText>{label}</TruncatedText>
      <ChevronDown
        className={clsx(
          "shrink-0 transition-transform",
          expanded && "rotate-180",
        )}
        size={15}
      />
    </button>
  );
});

interface ToolbarDropdownButtonProps extends Omit<
  ButtonHTMLAttributes<HTMLButtonElement>,
  "children"
> {
  active: boolean;
  ariaLabel: string;
  expanded: boolean;
  icon?: ReactNode;
  label: string;
}

function ToolbarDropdownContent({ children }: { children: ReactNode }) {
  return (
    <DropdownMenuPrimitive.Content
      align="start"
      className="ui-menu z-[105] w-64 rounded-2xl border border-theme-card-border/75 bg-theme-card/84 p-2 text-theme-control-fg shadow-[var(--theme-shadow-panel)] backdrop-blur-xl"
      collisionPadding={12}
      data-toolbar-dropdown-content=""
      sideOffset={8}
    >
      {children}
    </DropdownMenuPrimitive.Content>
  );
}

function ToolbarDropdownCheckItem({
  checked,
  label,
  onChange,
  swatchClassName,
}: {
  checked: boolean;
  label: string;
  onChange: () => void;
  swatchClassName?: string;
}) {
  return (
    <DropdownMenuPrimitive.CheckboxItem
      checked={checked}
      className={clsx(
        "grid h-9 cursor-default grid-cols-[1rem_minmax(0,1fr)] items-center gap-3 rounded-xl px-2 text-body-sm outline-none transition-[background-color,color] duration-200",
        checked
          ? "bg-theme-control-hover text-primary shadow-[inset_0_1px_0_rgb(var(--theme-inset-highlight)/0.16)]"
          : "text-on-surface-variant hover:bg-theme-control-hover hover:text-on-surface",
      )}
      onCheckedChange={onChange}
      onSelect={(event) => event.preventDefault()}
    >
      <span className="grid size-3.5 place-items-center rounded border border-theme-control-border bg-theme-control">
        <DropdownMenuPrimitive.ItemIndicator>
          <Check size={11} />
        </DropdownMenuPrimitive.ItemIndicator>
      </span>
      <span className="flex min-w-0 items-center gap-2">
        {swatchClassName ? (
          <span
            aria-hidden="true"
            className={clsx(
              "size-2.5 shrink-0 rounded-full border",
              swatchClassName,
            )}
            data-toolbar-option-swatch=""
          />
        ) : null}
        <TruncatedText>{label}</TruncatedText>
      </span>
    </DropdownMenuPrimitive.CheckboxItem>
  );
}
