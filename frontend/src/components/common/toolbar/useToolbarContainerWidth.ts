import {
  createContext,
  useContext,
  useLayoutEffect,
  useState,
  type RefObject,
} from "react";

export type ToolbarDensity = "wide" | "medium" | "compact";

export interface ToolbarLayoutContextValue {
  containerWidth: number | null;
  density: ToolbarDensity;
  inToolbar: boolean;
  responsive: boolean;
}

const DEFAULT_TOOLBAR_LAYOUT: ToolbarLayoutContextValue = {
  containerWidth: null,
  density: "wide",
  inToolbar: false,
  responsive: false,
};

export const ToolbarLayoutContext = createContext<ToolbarLayoutContextValue>(
  DEFAULT_TOOLBAR_LAYOUT,
);

export function useToolbarLayout(): ToolbarLayoutContextValue {
  return useContext(ToolbarLayoutContext);
}

export function resolveToolbarDensity(width: number | null): ToolbarDensity {
  if (width === null || width >= 1100) return "wide";
  if (width >= 860) return "medium";
  return "compact";
}

/**
 * Observes a toolbar container's rendered width via ResizeObserver.
 * Returns `null` when width cannot be measured (SSR / JSDOM `width <= 0`),
 * allowing callers to keep all controls expanded by default.
 */
export function useToolbarContainerWidth(
  ref: RefObject<HTMLElement | null>,
  overrideWidth?: number | null,
): number | null {
  const [measuredWidth, setMeasuredWidth] = useState<number | null>(null);
  const hasOverride =
    typeof overrideWidth === "number" &&
    Number.isFinite(overrideWidth) &&
    overrideWidth > 0;

  useLayoutEffect(() => {
    if (hasOverride) return undefined;
    const element = ref.current;
    if (!element) {
      setMeasuredWidth(null);
      return undefined;
    }

    const commitWidth = (rawWidth: number) => {
      if (!Number.isFinite(rawWidth) || rawWidth <= 0) {
        setMeasuredWidth((current) => (current === null ? current : null));
        return;
      }
      const nextWidth = Math.round(rawWidth);
      setMeasuredWidth((current) => {
        if (current !== null && Math.abs(current - nextWidth) < 2) {
          return current;
        }
        return nextWidth;
      });
    };

    commitWidth(element.getBoundingClientRect().width);

    if (typeof ResizeObserver === "undefined") {
      return undefined;
    }

    const observer = new ResizeObserver((entries) => {
      const entry = entries[0];
      const nextWidth =
        entry?.contentRect?.width ?? element.getBoundingClientRect().width;
      commitWidth(nextWidth);
    });
    observer.observe(element);
    return () => observer.disconnect();
  }, [hasOverride, ref]);

  return hasOverride ? Math.round(overrideWidth) : measuredWidth;
}

/**
 * Lightweight first-frame width estimate before DOM measurement settles.
 */
export function estimateTextWidthPx(text: string): number {
  let width = 0;
  for (const char of text) {
    const code = char.codePointAt(0) ?? 0;
    const isWide =
      (code >= 0x2e80 && code <= 0x9fff) ||
      (code >= 0xf900 && code <= 0xfaff) ||
      (code >= 0xfe30 && code <= 0xfe6f) ||
      (code >= 0xff00 && code <= 0xffef);
    width += isWide ? 13.5 : 7.5;
  }
  return Math.ceil(width);
}
