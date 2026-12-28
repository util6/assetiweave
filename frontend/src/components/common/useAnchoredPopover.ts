import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type Dispatch,
  type RefObject,
  type SetStateAction,
} from "react";

export const ANCHORED_POPOVER_VIEWPORT_PADDING = 12;
export const ANCHORED_POPOVER_SIDE_OFFSET = 8;

export interface AnchoredPopoverPosition {
  left: number;
  top: number;
  width: number;
}

export interface AnchoredPopoverOptions {
  /** Horizontal alignment relative to the trigger element (default "start"). */
  align?: "start" | "end";
  /** Preferred popover width in px, clamped to the viewport. */
  width: number;
  sideOffset?: number;
  viewportPadding?: number;
  /** Also dismiss on touchstart outside the popover (default true). */
  dismissOnTouchStart?: boolean;
  /** Ignore outside pointer events / Escape closing while matching elements are active. */
  ignoreOutsideSelector?: string;
  /** Ignore scroll events originating inside the popover (default false). */
  ignoreScrollInsidePopover?: boolean;
  /** Recompute the position when this key changes while open. */
  repositionKey?: unknown;
}

export interface AnchoredPopoverResult {
  open: boolean;
  position: AnchoredPopoverPosition;
  popoverRef: RefObject<HTMLDivElement | null>;
  setOpen: Dispatch<SetStateAction<boolean>>;
  toggle: () => void;
  triggerRef: RefObject<HTMLButtonElement | null>;
  updatePosition: () => void;
}

export function computeAnchoredPopoverPosition(
  triggerRect: Pick<DOMRect, "bottom" | "left" | "top"> & { right?: number },
  viewportWidth: number,
  viewportHeight: number,
  popoverHeight: number,
  options: {
    align?: "start" | "end";
    sideOffset?: number;
    viewportPadding?: number;
    width: number;
  },
): AnchoredPopoverPosition {
  const sideOffset = options.sideOffset ?? ANCHORED_POPOVER_SIDE_OFFSET;
  const viewportPadding =
    options.viewportPadding ?? ANCHORED_POPOVER_VIEWPORT_PADDING;
  const width = Math.min(
    options.width,
    Math.max(0, viewportWidth - viewportPadding * 2),
  );
  const maxLeft = Math.max(
    viewportPadding,
    viewportWidth - width - viewportPadding,
  );
  const rawLeft =
    options.align === "end"
      ? (triggerRect.right ?? triggerRect.left) - width
      : triggerRect.left;
  const left = Math.min(Math.max(viewportPadding, rawLeft), maxLeft);
  let top = Math.max(viewportPadding, triggerRect.bottom + sideOffset);
  if (
    popoverHeight > 0 &&
    top + popoverHeight > viewportHeight - viewportPadding &&
    triggerRect.top - sideOffset - popoverHeight >= viewportPadding
  ) {
    top = triggerRect.top - sideOffset - popoverHeight;
  }
  return { left, top, width };
}

/**
 * Shared anchored-popover positioning and dismissal behavior: fixed placement
 * against the trigger rect, outside pointer/Escape dismissal with focus return,
 * and viewport resize/scroll repositioning.
 */
export function useAnchoredPopover({
  align = "start",
  dismissOnTouchStart = true,
  ignoreOutsideSelector,
  ignoreScrollInsidePopover = false,
  repositionKey,
  sideOffset = ANCHORED_POPOVER_SIDE_OFFSET,
  viewportPadding = ANCHORED_POPOVER_VIEWPORT_PADDING,
  width,
}: AnchoredPopoverOptions): AnchoredPopoverResult {
  const [open, setOpen] = useState(false);
  const [position, setPosition] = useState<AnchoredPopoverPosition>({
    left: viewportPadding,
    top: viewportPadding,
    width,
  });
  const triggerRef = useRef<HTMLButtonElement | null>(null);
  const popoverRef = useRef<HTMLDivElement | null>(null);

  const updatePosition = useCallback(() => {
    if (!triggerRef.current || typeof window === "undefined") return;
    const rect = triggerRef.current.getBoundingClientRect();
    const popoverHeight =
      popoverRef.current?.getBoundingClientRect().height ?? 0;
    setPosition(
      computeAnchoredPopoverPosition(
        rect,
        window.innerWidth,
        window.innerHeight,
        popoverHeight,
        { align, sideOffset, viewportPadding, width },
      ),
    );
  }, [align, sideOffset, viewportPadding, width]);

  useLayoutEffect(() => {
    if (!open) return;
    updatePosition();
  }, [open, repositionKey, updatePosition]);

  useEffect(() => {
    if (!open) return undefined;
    const handleOutside = (event: MouseEvent | TouchEvent) => {
      const target = event.target as Node | null;
      if (!target) return;
      if (
        popoverRef.current?.contains(target) ||
        triggerRef.current?.contains(target)
      ) {
        return;
      }
      if (
        ignoreOutsideSelector &&
        target instanceof Element &&
        target.closest(ignoreOutsideSelector)
      ) {
        return;
      }
      setOpen(false);
    };
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      if (
        ignoreOutsideSelector &&
        typeof document !== "undefined" &&
        document.querySelector(ignoreOutsideSelector)
      ) {
        return;
      }
      setOpen(false);
      triggerRef.current?.focus();
    };
    const handleViewportChange = (event: Event) => {
      if (
        ignoreScrollInsidePopover &&
        event.type === "scroll" &&
        popoverRef.current &&
        event.target instanceof Node &&
        popoverRef.current.contains(event.target)
      ) {
        return;
      }
      updatePosition();
    };
    document.addEventListener("mousedown", handleOutside);
    if (dismissOnTouchStart) {
      document.addEventListener("touchstart", handleOutside);
    }
    document.addEventListener("keydown", handleKeyDown);
    window.addEventListener("resize", handleViewportChange);
    window.addEventListener("scroll", handleViewportChange, true);
    return () => {
      document.removeEventListener("mousedown", handleOutside);
      if (dismissOnTouchStart) {
        document.removeEventListener("touchstart", handleOutside);
      }
      document.removeEventListener("keydown", handleKeyDown);
      window.removeEventListener("resize", handleViewportChange);
      window.removeEventListener("scroll", handleViewportChange, true);
    };
  }, [
    dismissOnTouchStart,
    ignoreOutsideSelector,
    ignoreScrollInsidePopover,
    open,
    updatePosition,
  ]);

  const toggle = useCallback(() => setOpen((current) => !current), []);

  return {
    open,
    position,
    popoverRef,
    setOpen,
    toggle,
    triggerRef,
    updatePosition,
  };
}
