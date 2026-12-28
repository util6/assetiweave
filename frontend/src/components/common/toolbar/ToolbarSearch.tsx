import { RefreshCw, Search, X } from "lucide-react";
import {
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
  useTransition,
  type ChangeEvent,
  type ClipboardEvent,
  type CompositionEvent,
  type KeyboardEvent,
  type ReactNode,
  type Ref,
} from "react";
import { createPortal } from "react-dom";
import { cn } from "../../../lib/utils";
import {
  toolbarIconRecipe,
  toolbarSurfaceRecipe,
} from "../../../theme/recipes";
import { LazyTooltip } from "../../ui/tooltip";
import { useAnchoredPopover } from "../useAnchoredPopover";
import type { ToolbarSearchMode } from "./toolbarLayoutSolver";

export interface ToolbarSearchLabels {
  activeTooltip?: (label: string, query: string) => string;
  clear?: string;
  popoverHint?: string;
}

const DEFAULT_SEARCH_LABELS: Required<ToolbarSearchLabels> = {
  activeTooltip: (label, query) => `${label}: ${query}`,
  clear: "清空",
  popoverHint: "Enter 搜索 · Esc 关闭",
};

const SEARCH_POPOVER_WIDTH = 320;

function assignInputRef(
  ref: Ref<HTMLInputElement> | undefined,
  node: HTMLInputElement | null,
) {
  if (!ref) return;
  if (typeof ref === "function") {
    ref(node);
  } else {
    (ref as { current: HTMLInputElement | null }).current = node;
  }
}

export function ToolbarSearch({
  ariaLabel,
  className,
  defaultValue,
  hasActiveValue,
  inputRef,
  labels,
  mode = "full",
  onChange,
  onClick,
  onCompositionEnd,
  onCompositionStart,
  onFocus,
  onKeyDown,
  onPaste,
  onPopoverClear,
  onPopoverCloseCommit,
  onPopoverEnterClose,
  placeholder,
  searching = false,
  trailing,
  value,
}: {
  ariaLabel?: string;
  className?: string;
  defaultValue?: string;
  hasActiveValue?: boolean;
  inputRef?: Ref<HTMLInputElement>;
  labels?: ToolbarSearchLabels;
  mode?: ToolbarSearchMode;
  onChange: (value: string, event: ChangeEvent<HTMLInputElement>) => void;
  onClick?: (event: React.MouseEvent<HTMLInputElement>) => void;
  onCompositionEnd?: (event: CompositionEvent<HTMLInputElement>) => void;
  onCompositionStart?: (event: CompositionEvent<HTMLInputElement>) => void;
  onFocus?: (event: React.FocusEvent<HTMLInputElement>) => void;
  onKeyDown?: (event: KeyboardEvent<HTMLInputElement>) => void;
  onPaste?: (event: ClipboardEvent<HTMLInputElement>) => void;
  onPopoverClear?: () => void;
  onPopoverCloseCommit?: () => void;
  onPopoverEnterClose?: boolean;
  placeholder: string;
  searching?: boolean;
  trailing?: ReactNode;
  value?: string;
}) {
  const localInputRef = useRef<HTMLInputElement | null>(null);
  const popoverId = useId();
  const { open, position, popoverRef, setOpen, toggle, triggerRef } =
    useAnchoredPopover({
      ignoreScrollInsidePopover: true,
      width: SEARCH_POPOVER_WIDTH,
    });
  const wasOpenRef = useRef(false);
  const closeReasonRef = useRef<"escape" | "enter" | "clear" | null>(null);
  const resolvedLabels = { ...DEFAULT_SEARCH_LABELS, ...labels };
  const controlLabel = ariaLabel ?? placeholder;
  const currentValue = value ?? defaultValue ?? "";
  const isActive = hasActiveValue ?? currentValue.trim().length > 0;

  useEffect(() => {
    if (mode !== "button" && open) {
      setOpen(false);
    }
  }, [mode, open, setOpen]);

  useEffect(() => {
    if (wasOpenRef.current && !open) {
      const reason = closeReasonRef.current;
      closeReasonRef.current = null;
      if (reason === null) {
        onPopoverCloseCommit?.();
      }
    }
    wasOpenRef.current = open;
  }, [onPopoverCloseCommit, open]);

  useLayoutEffect(() => {
    if (mode !== "button" || !open) return;
    const input = localInputRef.current;
    if (!input) return;
    input.focus();
    const len = input.value.length;
    try {
      input.setSelectionRange(len, len);
    } catch {
      // Ignore input types without selection range support.
    }
  }, [mode, open]);

  const handleInputKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    onKeyDown?.(event);
    if (
      mode === "button" &&
      onPopoverEnterClose &&
      event.key === "Enter" &&
      !(event.nativeEvent as globalThis.KeyboardEvent).isComposing &&
      event.keyCode !== 229
    ) {
      closeReasonRef.current = "enter";
      setOpen(false);
      triggerRef.current?.focus();
    }
  };

  const renderInput = (extraClassName?: string) => (
    <input
      aria-label={controlLabel}
      className={cn(
        "min-w-0 flex-1 whitespace-nowrap border-0 bg-transparent text-body-sm text-on-surface outline-none placeholder:text-outline",
        extraClassName,
      )}
      defaultValue={defaultValue}
      onChange={(event) => onChange(event.target.value, event)}
      onClick={onClick}
      onCompositionEnd={onCompositionEnd}
      onCompositionStart={onCompositionStart}
      onFocus={onFocus}
      onKeyDown={handleInputKeyDown}
      onPaste={onPaste}
      placeholder={placeholder}
      ref={(node) => {
        localInputRef.current = node;
        assignInputRef(inputRef, node);
      }}
      type="search"
      value={value}
    />
  );

  if (mode === "button") {
    const tooltipText = isActive
      ? resolvedLabels.activeTooltip(controlLabel, currentValue)
      : controlLabel;

    return (
      <>
        <LazyTooltip content={tooltipText} disabled={open} side="bottom">
          <button
            aria-controls={open ? popoverId : undefined}
            aria-expanded={open}
            aria-haspopup="dialog"
            aria-label={controlLabel}
            className={cn(
              toolbarSurfaceRecipe({
                tone: isActive || open ? "active" : "neutral",
                className: "relative h-10 w-10 shrink-0 px-0",
              }),
              className,
            )}
            data-search-active={isActive ? "true" : undefined}
            data-toolbar-control="search-trigger"
            data-toolbar-search-mode="button"
            onClick={toggle}
            ref={triggerRef}
            type="button"
          >
            {searching ? (
              <RefreshCw
                aria-hidden="true"
                className="animate-spin"
                size={16}
              />
            ) : (
              <Search aria-hidden="true" size={16} />
            )}
            {isActive ? (
              <span
                aria-hidden="true"
                className="absolute right-1.5 top-1.5 size-2 rounded-full border border-theme-card bg-primary shadow-[0_0_6px_rgb(var(--theme-glow)/0.45)]"
                data-toolbar-search-active-dot=""
              />
            ) : null}
          </button>
        </LazyTooltip>

        {open && typeof document !== "undefined"
          ? createPortal(
              <div
                aria-label={controlLabel}
                className="fixed z-[95] rounded-2xl border border-theme-card-border/80 bg-theme-card/95 p-2.5 text-on-surface shadow-[var(--theme-shadow-modal),0_0_26px_rgb(var(--theme-glow)/0.12),inset_0_1px_0_rgb(var(--theme-inset-highlight)/0.18)] backdrop-blur-xl"
                data-toolbar-search-popover=""
                id={popoverId}
                onKeyDownCapture={(event) => {
                  if (event.key === "Escape") {
                    closeReasonRef.current = "escape";
                  }
                }}
                ref={popoverRef}
                role="dialog"
                style={{
                  left: position.left,
                  top: position.top,
                  width: position.width,
                }}
              >
                <div
                  className={toolbarSurfaceRecipe({
                    tone: "container",
                    className:
                      "flex h-10 w-full items-center gap-2 px-3 text-outline focus-within:border-primary/60 focus-within:text-primary focus-within:shadow-[0_0_20px_rgb(var(--theme-glow)/0.13)]",
                  })}
                >
                  <Search aria-hidden="true" className="shrink-0" size={16} />
                  {renderInput()}
                  {onPopoverClear && isActive ? (
                    <LazyTooltip content={resolvedLabels.clear} side="top">
                      <button
                        aria-label={resolvedLabels.clear}
                        className={toolbarIconRecipe({
                          className: "size-7 shrink-0 text-on-surface-muted",
                        })}
                        onClick={() => {
                          closeReasonRef.current = "clear";
                          onPopoverClear();
                          localInputRef.current?.focus();
                        }}
                        type="button"
                      >
                        <X size={14} />
                      </button>
                    </LazyTooltip>
                  ) : null}
                  {trailing}
                </div>
                <div className="mt-2 flex items-center justify-between gap-2 px-1 text-caption text-on-surface-variant">
                  <span>{resolvedLabels.popoverHint}</span>
                  {onPopoverClear && isActive ? (
                    <button
                      className="rounded-full px-2 py-0.5 text-caption font-medium text-on-surface-variant transition-colors hover:bg-theme-control-hover hover:text-on-surface"
                      onClick={() => {
                        closeReasonRef.current = "clear";
                        onPopoverClear();
                        setOpen(false);
                        triggerRef.current?.focus();
                      }}
                      type="button"
                    >
                      {resolvedLabels.clear}
                    </button>
                  ) : null}
                </div>
              </div>,
              document.body,
            )
          : null}
      </>
    );
  }

  return (
    <div
      className={cn(
        "flex h-10 shrink-0 items-center gap-2 whitespace-nowrap px-3 text-outline focus-within:border-primary/60 focus-within:text-primary focus-within:shadow-[0_0_20px_rgb(var(--theme-glow)/0.13)]",
        mode === "compact" ? "w-[9.75rem] min-w-[9.75rem]" : "min-w-[16rem]",
        toolbarSurfaceRecipe({ tone: "container", className: "" }),
        className,
      )}
      data-toolbar-control="search"
      data-toolbar-search-mode={mode}
    >
      <Search aria-hidden="true" className="shrink-0" size={17} />
      {renderInput()}
      {trailing}
    </div>
  );
}

export function DebouncedToolbarSearch({
  ariaLabel,
  className,
  commitDelayMs,
  commitImmediatelyWhen,
  labels,
  mode = "full",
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
  labels?: ToolbarSearchLabels;
  mode?: ToolbarSearchMode;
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

  function clearAndCommit() {
    clearDebouncedSearchTimer(timerRef);
    composingRef.current = false;
    isPasteRef.current = false;
    draftRef.current = "";
    if (inputRef.current) {
      inputRef.current.value = "";
    }
    commitDraft("");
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
  const displayDraft = draftRef.current;

  return (
    <ToolbarSearch
      ariaLabel={ariaLabel}
      className={className}
      defaultValue={displayDraft}
      hasActiveValue={displayDraft.trim().length > 0}
      inputRef={inputRef}
      labels={labels}
      mode={mode}
      onChange={handleChange}
      onClick={onClick}
      onCompositionEnd={handleCompositionEnd}
      onCompositionStart={handleCompositionStart}
      onFocus={onFocus}
      onKeyDown={handleKeyDown}
      onPaste={handlePaste}
      onPopoverClear={clearAndCommit}
      onPopoverCloseCommit={() => {
        if (pending && !composingRef.current) {
          commitCurrentDraft();
        }
      }}
      onPopoverEnterClose
      placeholder={placeholder}
      searching={showSearching}
      trailing={
        submitLabel ? (
          <LazyTooltip content={submitLabel} side="bottom">
            <button
              aria-label={submitLabel}
              className={toolbarIconRecipe({
                className:
                  "size-7 shrink-0 text-on-surface-muted disabled:cursor-wait",
              })}
              disabled={searching}
              onClick={commitCurrentDraft}
              type="button"
            >
              {showSearching ? (
                <RefreshCw className="animate-spin" size={15} />
              ) : (
                <Search size={15} />
              )}
            </button>
          </LazyTooltip>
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
