import * as DropdownMenuPrimitive from "@radix-ui/react-dropdown-menu";
import clsx from "clsx";
import { Check, ChevronDown, RefreshCw, Search } from "lucide-react";
import {
  useEffect,
  useMemo,
  useRef,
  useState,
  useTransition,
  forwardRef,
  type ButtonHTMLAttributes,
  type ChangeEvent,
  type ClipboardEvent,
  type CompositionEvent,
  type KeyboardEvent,
  type ReactNode,
  type Ref,
} from "react";
import { toolbarIconRecipe, toolbarSurfaceRecipe } from "../../theme/recipes";
import { TruncatedText } from "../foundation/TruncatedText";

export type ToolbarViewMode = "list" | "columns" | "grid";

export interface ToolbarViewOption<
  Value extends ToolbarViewMode = ToolbarViewMode,
> {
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
  leading,
  sticky = false,
  stickyBleed = false,
}: {
  actions: ReactNode;
  ariaLabel: string;
  className?: string;
  compact?: boolean;
  leading: ReactNode;
  sticky?: boolean;
  stickyBleed?: boolean;
}) {
  return (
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
      data-toolbar-root=""
    >
      <div
        className={clsx(
          "toolbar-overflow-viewport flex min-w-0 flex-nowrap items-center gap-3 overflow-x-auto overflow-y-hidden",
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
  );
}

export function ToolbarCluster({
  ariaLabel,
  children,
  className,
}: {
  ariaLabel: string;
  children: ReactNode;
  className?: string;
}) {
  return (
    <div
      aria-label={ariaLabel}
      className={clsx(
        "toolbar-overflow-viewport inline-flex min-h-10 min-w-0 max-w-full flex-nowrap items-center gap-1.5 overflow-x-auto overflow-y-hidden px-2.5 py-1.5 text-body-sm [&>*]:shrink-0 [&>*]:whitespace-nowrap",
        toolbarSurfaceRecipe({ tone: "container", className: "" }),
        className,
      )}
      role="group"
    >
      {children}
    </div>
  );
}

export function ToolbarSearch({
  ariaLabel,
  className,
  defaultValue,
  inputRef,
  onChange,
  onClick,
  onCompositionEnd,
  onCompositionStart,
  onFocus,
  onKeyDown,
  onPaste,
  placeholder,
  trailing,
  value,
}: {
  ariaLabel?: string;
  className?: string;
  defaultValue?: string;
  inputRef?: Ref<HTMLInputElement>;
  onChange: (value: string, event: ChangeEvent<HTMLInputElement>) => void;
  onClick?: (event: React.MouseEvent<HTMLInputElement>) => void;
  onCompositionEnd?: (event: CompositionEvent<HTMLInputElement>) => void;
  onCompositionStart?: (event: CompositionEvent<HTMLInputElement>) => void;
  onFocus?: (event: React.FocusEvent<HTMLInputElement>) => void;
  onKeyDown?: (event: KeyboardEvent<HTMLInputElement>) => void;
  onPaste?: (event: ClipboardEvent<HTMLInputElement>) => void;
  placeholder: string;
  trailing?: ReactNode;
  value?: string;
}) {
  return (
    <div
      className={clsx(
        "flex h-10 min-w-[16rem] shrink-0 items-center gap-2 whitespace-nowrap px-3 text-outline focus-within:border-primary/60 focus-within:text-primary focus-within:shadow-[0_0_20px_rgb(var(--theme-glow)/0.13)]",
        toolbarSurfaceRecipe({ tone: "container", className: "" }),
        className,
      )}
      data-toolbar-control="search"
    >
      <Search size={17} />
      <input
        aria-label={ariaLabel ?? placeholder}
        className="min-w-0 flex-1 whitespace-nowrap border-0 bg-transparent text-body-sm text-on-surface outline-none placeholder:text-outline"
        defaultValue={defaultValue}
        onChange={(event) => onChange(event.target.value, event)}
        onClick={onClick}
        onCompositionEnd={onCompositionEnd}
        onCompositionStart={onCompositionStart}
        onFocus={onFocus}
        onKeyDown={onKeyDown}
        onPaste={onPaste}
        placeholder={placeholder}
        ref={inputRef}
        type="search"
        value={value}
      />
      {trailing}
    </div>
  );
}

export function DebouncedToolbarSearch({
  ariaLabel,
  className,
  commitDelayMs,
  commitImmediatelyWhen,
  onChange,
  onClick,
  onFocus,
  placeholder,
  resetSignal,
  searching = false,
  submitLabel,
  value,
}: {
  ariaLabel?: string;
  className?: string;
  commitDelayMs: number;
  commitImmediatelyWhen?: (value: string) => boolean;
  onChange: (value: string) => void;
  onClick?: () => void;
  onFocus?: () => void;
  placeholder: string;
  resetSignal?: string;
  searching?: boolean;
  submitLabel?: string;
  value: string;
}) {
  const inputRef = useRef<HTMLInputElement | null>(null);
  const committedValueRef = useRef(value);
  const composingRef = useRef(false);
  const isPasteRef = useRef(false);
  const draftRef = useRef(value);
  const resetSignalRef = useRef(resetSignal);
  const onChangeRef = useRef(onChange);
  const timerRef = useRef<number | null>(null);
  const [pending, setPending] = useState(false);
  const [transitionPending, startSearchTransition] = useTransition();

  useEffect(() => {
    onChangeRef.current = onChange;
  }, [onChange]);

  useEffect(() => {
    const resetSignalChanged = resetSignalRef.current !== resetSignal;
    resetSignalRef.current = resetSignal;
    if (!resetSignalChanged && value === committedValueRef.current) return;
    clearDebouncedSearchTimer(timerRef);
    setPending(false);
    composingRef.current = false;
    isPasteRef.current = false;
    committedValueRef.current = value;
    draftRef.current = value;
    if (inputRef.current && inputRef.current.value !== value) {
      inputRef.current.value = value;
    }
  }, [resetSignal, value]);

  useEffect(() => {
    return () => clearDebouncedSearchTimer(timerRef);
  }, []);

  function commitDraft(nextValue: string) {
    setPending(false);
    if (nextValue === committedValueRef.current) return;
    committedValueRef.current = nextValue;
    startSearchTransition(() => onChangeRef.current(nextValue));
  }

  function commitCurrentDraft() {
    clearDebouncedSearchTimer(timerRef);
    commitDraft(draftRef.current);
  }

  function scheduleCommit(nextValue: string) {
    clearDebouncedSearchTimer(timerRef);
    setPending(nextValue !== committedValueRef.current);
    timerRef.current = window.setTimeout(() => {
      timerRef.current = null;
      if (!composingRef.current) {
        commitDraft(nextValue);
      }
    }, commitDelayMs);
  }

  function handlePaste() {
    isPasteRef.current = true;
  }

  function handleChange(
    nextValue: string,
    event: ChangeEvent<HTMLInputElement>,
  ) {
    const prevLength = draftRef.current.length;
    draftRef.current = nextValue;
    if (composingRef.current || inputEventIsComposing(event)) {
      clearDebouncedSearchTimer(timerRef);
      return;
    }
    const isBulkOrPaste =
      isPasteRef.current || Math.abs(nextValue.length - prevLength) !== 1;
    isPasteRef.current = false;
    if (isBulkOrPaste && commitImmediatelyWhen?.(nextValue)) {
      clearDebouncedSearchTimer(timerRef);
      commitDraft(nextValue);
      return;
    }
    scheduleCommit(nextValue);
  }

  function handleCompositionStart() {
    composingRef.current = true;
    clearDebouncedSearchTimer(timerRef);
    setPending(false);
  }

  function handleCompositionEnd(event: CompositionEvent<HTMLInputElement>) {
    composingRef.current = false;
    const nextValue = event.currentTarget.value;
    draftRef.current = nextValue;
    scheduleCommit(nextValue);
  }

  function handleKeyDown(event: KeyboardEvent<HTMLInputElement>) {
    if (
      event.key !== "Enter" ||
      composingRef.current ||
      (event.nativeEvent as globalThis.KeyboardEvent).isComposing ||
      event.keyCode === 229
    ) {
      return;
    }
    event.preventDefault();
    commitCurrentDraft();
  }

  const showSearching = searching || pending || transitionPending;

  return (
    <ToolbarSearch
      ariaLabel={ariaLabel}
      className={className}
      defaultValue={value}
      inputRef={inputRef}
      onChange={handleChange}
      onClick={onClick}
      onCompositionEnd={handleCompositionEnd}
      onCompositionStart={handleCompositionStart}
      onFocus={onFocus}
      onKeyDown={handleKeyDown}
      onPaste={handlePaste}
      placeholder={placeholder}
      trailing={
        submitLabel ? (
          <button
            aria-label={submitLabel}
            className={toolbarIconRecipe({
              className:
                "size-7 shrink-0 text-on-surface-muted disabled:cursor-wait",
            })}
            disabled={searching}
            onClick={commitCurrentDraft}
            title={submitLabel}
            type="button"
          >
            {showSearching ? (
              <RefreshCw className="animate-spin" size={15} />
            ) : (
              <Search size={15} />
            )}
          </button>
        ) : undefined
      }
    />
  );
}

function clearDebouncedSearchTimer(timerRef: { current: number | null }) {
  if (timerRef.current === null) return;
  window.clearTimeout(timerRef.current);
  timerRef.current = null;
}

function inputEventIsComposing(event: ChangeEvent<HTMLInputElement>) {
  return Boolean((event.nativeEvent as InputEvent).isComposing);
}

export function ToolbarViewToggle<Value extends ToolbarViewMode>({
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
        <button
          aria-label={option.label}
          aria-pressed={value === option.value}
          className={toolbarIconRecipe({
            active: value === option.value,
            className: "size-8 text-on-surface-variant",
          })}
          key={option.value}
          onClick={() => onChange(option.value)}
          title={option.label}
          type="button"
        >
          {option.icon}
        </button>
      ))}
    </div>
  );
}

export function ToolbarActionButton({
  disabled = false,
  icon,
  label,
  onClick,
  primary = false,
  text,
}: {
  disabled?: boolean;
  icon: ReactNode;
  label: string;
  onClick?: () => void;
  primary?: boolean;
  text?: string;
}) {
  return (
    <button
      aria-label={label}
      className={toolbarSurfaceRecipe({
        tone: primary ? "primary" : "neutral",
        className: clsx(
          "h-10 gap-1.5",
          text ? "min-w-[5.25rem] px-2.5 text-body-sm font-semibold" : "w-9",
        ),
      })}
      disabled={disabled}
      data-toolbar-control="action"
      onClick={onClick}
      title={label}
      type="button"
    >
      {icon}
      {text && <span className="whitespace-nowrap">{text}</span>}
    </button>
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
                className="h-8 w-full rounded-xl px-2 text-left text-body-sm text-on-surface-variant transition-[background-color,color] duration-200 hover:bg-theme-control-hover hover:text-on-surface"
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
                  className="h-8 w-full rounded-xl px-2 text-left text-body-sm text-on-surface-variant transition-[background-color,color] duration-200 hover:bg-theme-control-hover hover:text-on-surface"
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
  ariaLabel,
  icon,
  onChange,
  options,
  value,
}: {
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
          active={open}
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
    <button
      aria-label={label}
      className={toolbarSurfaceRecipe({
        className: "h-10 w-9 px-0 text-body-sm font-semibold",
      })}
      data-toolbar-control="sort-direction"
      onClick={onClick}
      title={title}
      type="button"
    >
      {direction === "desc" ? "↓" : "↑"}
    </button>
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
      className="ui-menu z-30 w-64 rounded-2xl border border-theme-card-border/75 bg-theme-card/84 p-2 text-theme-control-fg shadow-[var(--theme-shadow-panel)] backdrop-blur-xl"
      collisionPadding={12}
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
