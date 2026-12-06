import * as TooltipPrimitive from "@radix-ui/react-tooltip";
import * as React from "react";
import { createPortal } from "react-dom";

import { cn } from "@/lib/utils";

export const DEFAULT_TOOLTIP_DELAY_MS = 300;
export const DEFAULT_TOOLTIP_SKIP_DELAY_MS = 150;

interface TooltipTimingContextValue {
  delayDuration: number;
  getOpenDelay: () => number;
  hasProvider: boolean;
  notifyClosed: () => void;
  skipDelayDuration: number;
}

export function resolveOpenDelay(
  lastClosedAt: number | null,
  delayDuration: number,
  skipDelayDuration: number,
): number {
  if (skipDelayDuration <= 0 || lastClosedAt === null) {
    return delayDuration;
  }
  return Date.now() - lastClosedAt <= skipDelayDuration ? 0 : delayDuration;
}

const fallbackLastClosedAt = { current: null as number | null };

const defaultTimingContext: TooltipTimingContextValue = {
  delayDuration: DEFAULT_TOOLTIP_DELAY_MS,
  skipDelayDuration: DEFAULT_TOOLTIP_SKIP_DELAY_MS,
  hasProvider: false,
  getOpenDelay: () =>
    resolveOpenDelay(
      fallbackLastClosedAt.current,
      DEFAULT_TOOLTIP_DELAY_MS,
      DEFAULT_TOOLTIP_SKIP_DELAY_MS,
    ),
  notifyClosed: () => {
    fallbackLastClosedAt.current = Date.now();
  },
};

const TooltipTimingContext =
  React.createContext<TooltipTimingContextValue>(defaultTimingContext);

export function useTooltipTiming(): TooltipTimingContextValue {
  return React.useContext(TooltipTimingContext);
}

export type TooltipProviderProps = React.ComponentPropsWithoutRef<
  typeof TooltipPrimitive.Provider
>;

const TooltipProvider: React.FC<TooltipProviderProps> = ({
  children,
  delayDuration = DEFAULT_TOOLTIP_DELAY_MS,
  skipDelayDuration = DEFAULT_TOOLTIP_SKIP_DELAY_MS,
  ...props
}) => {
  const lastClosedAtRef = React.useRef<number | null>(null);

  const contextValue = React.useMemo<TooltipTimingContextValue>(
    () => ({
      delayDuration,
      skipDelayDuration,
      hasProvider: true,
      getOpenDelay: () =>
        resolveOpenDelay(
          lastClosedAtRef.current,
          delayDuration,
          skipDelayDuration,
        ),
      notifyClosed: () => {
        lastClosedAtRef.current = Date.now();
      },
    }),
    [delayDuration, skipDelayDuration],
  );

  return (
    <TooltipTimingContext.Provider value={contextValue}>
      <TooltipPrimitive.Provider
        delayDuration={delayDuration}
        skipDelayDuration={skipDelayDuration}
        {...props}
      >
        {children}
      </TooltipPrimitive.Provider>
    </TooltipTimingContext.Provider>
  );
};
TooltipProvider.displayName = "TooltipProvider";

export type TooltipProps = React.ComponentPropsWithoutRef<
  typeof TooltipPrimitive.Root
>;

const Tooltip: React.FC<TooltipProps> = ({ onOpenChange, ...props }) => {
  const { hasProvider, notifyClosed } = useTooltipTiming();

  const handleOpenChange = React.useCallback(
    (nextOpen: boolean) => {
      if (!nextOpen) {
        notifyClosed();
      }
      onOpenChange?.(nextOpen);
    },
    [notifyClosed, onOpenChange],
  );

  const root = (
    <TooltipPrimitive.Root onOpenChange={handleOpenChange} {...props} />
  );

  if (hasProvider) {
    return root;
  }

  return <TooltipProvider>{root}</TooltipProvider>;
};
Tooltip.displayName = "Tooltip";

const TooltipTrigger = TooltipPrimitive.Trigger;
const TooltipPortal = TooltipPrimitive.Portal;
const TooltipArrow = TooltipPrimitive.Arrow;

export interface TooltipContentProps extends React.ComponentPropsWithoutRef<
  typeof TooltipPrimitive.Content
> {
  portalContainer?: HTMLElement | null;
}

const TooltipContent = React.forwardRef<
  React.ElementRef<typeof TooltipPrimitive.Content>,
  TooltipContentProps
>(
  (
    {
      align = "start",
      children,
      className,
      collisionPadding = 12,
      portalContainer,
      side = "top",
      sideOffset = 8,
      ...props
    },
    ref,
  ) => (
    <TooltipPrimitive.Portal container={portalContainer}>
      <TooltipPrimitive.Content
        align={align}
        className={cn(
          "ui-tooltip pointer-events-auto z-[110] max-w-[min(24rem,calc(100vw-2rem))] [overflow-wrap:anywhere] text-on-surface",
          className,
        )}
        collisionPadding={collisionPadding}
        ref={ref}
        side={side}
        sideOffset={sideOffset}
        {...props}
      >
        <div className="ui-tooltip-scroll">{children}</div>
        <span aria-hidden="true" className="ui-tooltip-arrow" />
      </TooltipPrimitive.Content>
    </TooltipPrimitive.Portal>
  ),
);
TooltipContent.displayName = TooltipPrimitive.Content.displayName;

export interface TooltipAnchorRect {
  height: number;
  left: number;
  top: number;
  width: number;
}

export function measureTooltipAnchorRect(
  element: HTMLElement | null,
): TooltipAnchorRect | null {
  if (!element) {
    return null;
  }
  const rect = element.getBoundingClientRect();
  return {
    top: rect.top,
    left: rect.left,
    width: rect.width,
    height: rect.height,
  };
}

export function isSameTooltipAnchorRect(
  prev: TooltipAnchorRect | null,
  next: TooltipAnchorRect | null,
): boolean {
  if (prev === next) {
    return true;
  }
  if (!prev || !next) {
    return false;
  }
  return (
    Math.abs(prev.top - next.top) <= 0.5 &&
    Math.abs(prev.left - next.left) <= 0.5 &&
    Math.abs(prev.width - next.width) <= 0.5 &&
    Math.abs(prev.height - next.height) <= 0.5
  );
}

export interface AnchoredTooltipPortalProps {
  align?: TooltipContentProps["align"];
  anchorDataAttr?: Record<string, string>;
  anchorRect: TooltipAnchorRect | null;
  ariaDescribedbyId?: string;
  children: React.ReactNode;
  className?: string;
  onContentMouseEnter?: React.MouseEventHandler<HTMLDivElement>;
  onContentMouseLeave?: React.MouseEventHandler<HTMLDivElement>;
  onContentPointerEnter?: React.PointerEventHandler<HTMLDivElement>;
  onContentPointerLeave?: React.PointerEventHandler<HTMLDivElement>;
  onOpenChange: (open: boolean) => void;
  open: boolean;
  side?: TooltipContentProps["side"];
}

/**
 * Portals a floating Tooltip + fixed anchor to document.body so ancestors using
 * `contain: layout paint` or CSS `transform` cannot trap fixed positioning.
 */
const AnchoredTooltipPortal: React.FC<AnchoredTooltipPortalProps> = ({
  align = "start",
  anchorDataAttr,
  anchorRect,
  ariaDescribedbyId,
  children,
  className,
  onContentMouseEnter,
  onContentMouseLeave,
  onContentPointerEnter,
  onContentPointerLeave,
  onOpenChange,
  open,
  side = "top",
}) => {
  const node = (
    <Tooltip disableHoverableContent onOpenChange={onOpenChange} open={open}>
      <TooltipTrigger asChild>
        <span
          aria-hidden="true"
          className="pointer-events-none fixed"
          {...anchorDataAttr}
          style={
            anchorRect
              ? {
                  top: anchorRect.top,
                  left: anchorRect.left,
                  width: anchorRect.width,
                  height: anchorRect.height,
                }
              : undefined
          }
        />
      </TooltipTrigger>
      <TooltipContent
        align={align}
        className={className}
        id={ariaDescribedbyId}
        onMouseEnter={onContentMouseEnter}
        onMouseLeave={onContentMouseLeave}
        onPointerEnter={onContentPointerEnter}
        onPointerLeave={onContentPointerLeave}
        side={side}
      >
        {children}
      </TooltipContent>
    </Tooltip>
  );

  if (typeof document !== "undefined") {
    return createPortal(node, document.body);
  }
  return node;
};

export interface LazyTooltipProps {
  align?: TooltipContentProps["align"];
  children: React.ReactElement<Record<string, unknown>>;
  className?: string;
  content: React.ReactNode;
  delayDuration?: number;
  disabled?: boolean;
  side?: TooltipContentProps["side"];
}

/**
 * 按需挂载 Tooltip：未悬停/聚焦时不渲染 Radix Trigger / Portal / FocusScope，
 * 用于虚拟列表与高频卡片场景降低每行挂载开销。
 */
const LazyTooltip: React.FC<LazyTooltipProps> = ({
  align = "start",
  children,
  className,
  content,
  delayDuration,
  disabled = false,
  side = "top",
}) => {
  const { getOpenDelay, notifyClosed } = useTooltipTiming();
  const [open, setOpen] = React.useState(false);
  const [anchorRect, setAnchorRect] = React.useState<TooltipAnchorRect | null>(
    null,
  );
  const tooltipId = React.useId();
  const hostRef = React.useRef<HTMLElement | null>(null);
  const openRef = React.useRef(false);
  const timerRef = React.useRef<number | null>(null);

  const childProps = children.props;
  const effectiveDisabled = Boolean(disabled || childProps.disabled);

  const clearTimer = React.useCallback(() => {
    if (timerRef.current !== null && typeof window !== "undefined") {
      window.clearTimeout(timerRef.current);
      timerRef.current = null;
    }
  }, []);

  const syncAnchorRect = React.useCallback(() => {
    const next = measureTooltipAnchorRect(hostRef.current);
    if (!next) {
      return;
    }
    setAnchorRect((prev) =>
      isSameTooltipAnchorRect(prev, next) ? prev : next,
    );
  }, []);

  const closeImmediately = React.useCallback(() => {
    clearTimer();
    if (openRef.current) {
      openRef.current = false;
      notifyClosed();
    }
    setOpen(false);
  }, [clearTimer, notifyClosed]);

  React.useEffect(() => () => clearTimer(), [clearTimer]);

  React.useEffect(() => {
    if (
      (effectiveDisabled || !content) &&
      (openRef.current || timerRef.current !== null)
    ) {
      closeImmediately();
    }
  }, [closeImmediately, content, effectiveDisabled]);

  React.useEffect(() => {
    if (!open || typeof window === "undefined") {
      return undefined;
    }
    syncAnchorRect();

    const handleScroll = (event: Event) => {
      if (
        !hostRef.current ||
        !hostRef.current.isConnected ||
        event.target === document ||
        event.target === window ||
        event.target === event.currentTarget ||
        (event.target instanceof Node && event.target.contains(hostRef.current))
      ) {
        closeImmediately();
      }
    };
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        closeImmediately();
      }
    };
    const handleResize = () => syncAnchorRect();

    window.addEventListener("scroll", handleScroll, { capture: true });
    window.addEventListener("keydown", handleKeyDown);
    window.addEventListener("resize", handleResize);
    return () => {
      window.removeEventListener("scroll", handleScroll, { capture: true });
      window.removeEventListener("keydown", handleKeyDown);
      window.removeEventListener("resize", handleResize);
    };
  }, [closeImmediately, open, syncAnchorRect]);

  const openNow = React.useCallback(() => {
    clearTimer();
    if (!hostRef.current || !hostRef.current.isConnected) {
      return;
    }
    syncAnchorRect();
    openRef.current = true;
    setOpen(true);
  }, [clearTimer, syncAnchorRect]);

  const handlePointerEnter = React.useCallback(
    (target: HTMLElement | null) => {
      if (effectiveDisabled || !content || !target) return;
      hostRef.current = target;
      syncAnchorRect();
      if (openRef.current || timerRef.current !== null) {
        return;
      }
      const waitMs =
        typeof delayDuration === "number" ? delayDuration : getOpenDelay();
      if (waitMs <= 0 || typeof window === "undefined") {
        openNow();
        return;
      }
      timerRef.current = window.setTimeout(() => {
        timerRef.current = null;
        openNow();
      }, waitMs);
    },
    [
      content,
      delayDuration,
      effectiveDisabled,
      getOpenDelay,
      openNow,
      syncAnchorRect,
    ],
  );

  const handleFocus = React.useCallback(
    (target: HTMLElement | null) => {
      if (effectiveDisabled || !content || !target) return;
      hostRef.current = target;
      openNow();
    },
    [content, effectiveDisabled, openNow],
  );

  const existingDescribedBy =
    typeof childProps["aria-describedby"] === "string"
      ? childProps["aria-describedby"]
      : undefined;
  const mergedDescribedBy =
    open && !effectiveDisabled && Boolean(content)
      ? existingDescribedBy
        ? `${existingDescribedBy} ${tooltipId}`
        : tooltipId
      : existingDescribedBy;

  const triggerElement = React.cloneElement(children, {
    ...(mergedDescribedBy ? { "aria-describedby": mergedDescribedBy } : {}),
    onPointerEnter: (event: React.PointerEvent<HTMLElement>) => {
      (
        childProps.onPointerEnter as
          | ((event: React.PointerEvent<HTMLElement>) => void)
          | undefined
      )?.(event);
      handlePointerEnter(event.currentTarget);
    },
    onMouseEnter: (event: React.MouseEvent<HTMLElement>) => {
      (
        childProps.onMouseEnter as
          | ((event: React.MouseEvent<HTMLElement>) => void)
          | undefined
      )?.(event);
      handlePointerEnter(event.currentTarget);
    },
    onPointerLeave: (event: React.PointerEvent<HTMLElement>) => {
      (
        childProps.onPointerLeave as
          | ((event: React.PointerEvent<HTMLElement>) => void)
          | undefined
      )?.(event);
      closeImmediately();
    },
    onMouseLeave: (event: React.MouseEvent<HTMLElement>) => {
      (
        childProps.onMouseLeave as
          | ((event: React.MouseEvent<HTMLElement>) => void)
          | undefined
      )?.(event);
      closeImmediately();
    },
    onPointerDown: (event: React.PointerEvent<HTMLElement>) => {
      (
        childProps.onPointerDown as
          | ((event: React.PointerEvent<HTMLElement>) => void)
          | undefined
      )?.(event);
      closeImmediately();
    },
    onKeyDown: (event: React.KeyboardEvent<HTMLElement>) => {
      (
        childProps.onKeyDown as
          | ((event: React.KeyboardEvent<HTMLElement>) => void)
          | undefined
      )?.(event);
      if (event.key === "Escape") {
        closeImmediately();
      }
    },
    onFocus: (event: React.FocusEvent<HTMLElement>) => {
      (
        childProps.onFocus as
          | ((event: React.FocusEvent<HTMLElement>) => void)
          | undefined
      )?.(event);
      handleFocus(event.currentTarget);
    },
    onBlur: (event: React.FocusEvent<HTMLElement>) => {
      (
        childProps.onBlur as
          | ((event: React.FocusEvent<HTMLElement>) => void)
          | undefined
      )?.(event);
      closeImmediately();
    },
  });

  if (effectiveDisabled || !content || !open) {
    return triggerElement;
  }

  return (
    <>
      {triggerElement}
      <AnchoredTooltipPortal
        align={align}
        anchorRect={anchorRect}
        ariaDescribedbyId={tooltipId}
        className={className}
        onOpenChange={(nextOpen) => {
          if (!nextOpen) {
            closeImmediately();
          }
        }}
        open={open}
        side={side}
      >
        {content}
      </AnchoredTooltipPortal>
    </>
  );
};
LazyTooltip.displayName = "LazyTooltip";

export {
  AnchoredTooltipPortal,
  LazyTooltip,
  Tooltip,
  TooltipArrow,
  TooltipContent,
  TooltipPortal,
  TooltipProvider,
  TooltipTrigger,
};
