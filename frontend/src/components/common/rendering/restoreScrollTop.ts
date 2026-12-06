import {
  useEffect,
  useLayoutEffect,
  useRef,
  type RefObject,
} from "react";
import type { CollapsibleHeaderContextValue } from "../CollapsibleHeader";

const useIsomorphicLayoutEffect =
  typeof window === "undefined" ? useEffect : useLayoutEffect;

export interface UseRestoredScrollTopOptions {
  /** 当前滚动面是否处于前台激活态（默认 true） */
  active?: boolean;
  /** 外层可折叠页头上下文，恢复后立即同步折叠态 */
  collapsible?: CollapsibleHeaderContextValue | null;
  /** 数据是否已就绪可恢复 */
  ready: boolean;
  /** 作用域/租户标识变化时允许对新作用域重新恢复一次 */
  resetKey?: unknown;
  /** 主滚动容器引用 */
  scrollElementRef: RefObject<HTMLElement | null>;
  /** 需要恢复的目标偏移 */
  targetScrollTop: number;
  /** 当前列表是否启用了 VirtualizedCollection 虚拟化（需等待虚拟总高绑定后再赋值 scrollTop，避免首帧 0px 被浏览器钳制归零） */
  virtualized: boolean;
}

export function useRestoredScrollTop({
  active = true,
  collapsible,
  ready,
  resetKey,
  scrollElementRef,
  targetScrollTop,
  virtualized,
}: UseRestoredScrollTopOptions): void {
  const restoredRef = useRef(false);
  const prevResetKeyRef = useRef(resetKey);
  const syncScrollSource = collapsible?.syncScrollSource;

  useIsomorphicLayoutEffect(() => {
    if (!Object.is(prevResetKeyRef.current, resetKey)) {
      prevResetKeyRef.current = resetKey;
      restoredRef.current = false;
    }
    if (restoredRef.current || !ready) {
      return undefined;
    }
    const element = scrollElementRef.current;
    if (!element) {
      return undefined;
    }

    const tryRestore = (target: HTMLElement): boolean => {
      if (restoredRef.current) {
        return true;
      }
      if (targetScrollTop > 0 && virtualized) {
        const virtualRoot = target.querySelector<HTMLElement>(
          "[data-virtualized-collection]",
        );
        const totalHeight = virtualRoot
          ? Number.parseFloat(virtualRoot.style.height || "0")
          : 0;
        if (virtualRoot && !(totalHeight > 0)) {
          // 首帧 VirtualizedCollection 尚未绑定 scrollElement 时 style.height 为 0px；
          // 等待同一帧紧随其后的绑定重渲染提交真实总高后再设置 scrollTop。
          return false;
        }
      }

      if (targetScrollTop > 0 && target.scrollTop !== targetScrollTop) {
        target.scrollTop = targetScrollTop;
      }
      if (active) {
        syncScrollSource?.(target);
      }
      restoredRef.current = true;
      return true;
    };

    if (tryRestore(element)) {
      return undefined;
    }

    const virtualRoot = element.querySelector<HTMLElement>(
      "[data-virtualized-collection]",
    );
    let observer: MutationObserver | null = null;
    let rafId: number | null = null;

    const cleanup = () => {
      observer?.disconnect();
      observer = null;
      if (
        rafId !== null &&
        typeof window !== "undefined" &&
        typeof window.cancelAnimationFrame === "function"
      ) {
        window.cancelAnimationFrame(rafId);
        rafId = null;
      }
    };

    if (typeof MutationObserver === "function") {
      observer = new MutationObserver(() => {
        if (tryRestore(element)) {
          cleanup();
        }
      });
      if (virtualRoot) {
        observer.observe(virtualRoot, {
          attributes: true,
          attributeFilter: ["style"],
        });
      } else {
        observer.observe(element, {
          attributes: true,
          attributeFilter: ["style"],
          childList: true,
          subtree: true,
        });
      }
    }

    if (
      typeof window !== "undefined" &&
      typeof window.requestAnimationFrame === "function"
    ) {
      rafId = window.requestAnimationFrame(() => {
        rafId = null;
        if (tryRestore(element)) {
          cleanup();
        }
      });
    }

    return cleanup;
  });
}
