import { useEffect, type RefObject } from "react";

export const SCROLL_WAIT_FOR_TARGET_MS = 1200;
export const SCROLL_STABILIZE_WINDOW_MS = 600;

const SCROLL_INTERRUPT_KEYS = new Set([
  "ArrowUp",
  "ArrowDown",
  "PageUp",
  "PageDown",
  "Home",
  "End",
  " ",
  "Spacebar",
]);

function alignTargetElement(
  target: HTMLElement,
  scrollContainer: HTMLElement | null,
  shouldFocusContainer: boolean,
): void {
  target.scrollIntoView?.({ behavior: "auto", block: "center" });
  if (shouldFocusContainer && scrollContainer) {
    try {
      scrollContainer.focus({ preventScroll: true });
    } catch {
      scrollContainer.focus?.();
    }
  }
}

/**
 * 右侧正文滚动收敛器：
 * 1. 目标 DOM 尚未挂载（如折叠展开或超过 12 组渲染上限）时，通过 rAF + MutationObserver 有界等待；
 * 2. 命中后将目标居中滚入视口，并把键盘焦点落在滚动容器（`preventScroll: true`）；
 * 3. 随后在稳定窗口内监听内容高度变化做重校正；
 * 4. 一旦检测到用户滚轮 / 触摸 / 按下滚动键，立即停止后续校正，绝不抢滚动条。
 */
export function useTurnPreviewScrollConvergence({
  active = true,
  contentRef,
  scrollContainerRef,
  targetDomId,
  txId,
}: {
  active?: boolean;
  contentRef: RefObject<HTMLElement | null>;
  scrollContainerRef: RefObject<HTMLElement | null>;
  targetDomId: string | null;
  txId: number | null;
}): void {
  useEffect(() => {
    if (!active || !targetDomId || txId === null) return;

    let cancelled = false;
    let interrupted = false;
    let alignedOnce = false;
    let pendingFrame: number | null = null;
    let waitTimer: ReturnType<typeof setTimeout> | null = null;
    let stabilizeTimer: ReturnType<typeof setTimeout> | null = null;
    let mutationObserver: MutationObserver | null = null;
    let resizeObserver: ResizeObserver | null = null;
    const scrollContainer = scrollContainerRef.current;

    const cleanupObservers = () => {
      if (pendingFrame !== null) {
        window.cancelAnimationFrame(pendingFrame);
        pendingFrame = null;
      }
      if (waitTimer !== null) {
        clearTimeout(waitTimer);
        waitTimer = null;
      }
      if (stabilizeTimer !== null) {
        clearTimeout(stabilizeTimer);
        stabilizeTimer = null;
      }
      mutationObserver?.disconnect();
      mutationObserver = null;
      resizeObserver?.disconnect();
      resizeObserver = null;
    };

    const handleInterrupt = () => {
      if (interrupted) return;
      interrupted = true;
      cleanupObservers();
    };

    const handleKeyDown = (event: KeyboardEvent) => {
      if (SCROLL_INTERRUPT_KEYS.has(event.key)) {
        handleInterrupt();
      }
    };

    const tryAlign = (): boolean => {
      if (cancelled || interrupted) return false;
      const target = document.getElementById(targetDomId);
      if (!target) return false;
      const isFirstAlign = !alignedOnce;
      alignedOnce = true;
      alignTargetElement(target, scrollContainerRef.current, isFirstAlign);
      return true;
    };

    const startStabilizeWindow = () => {
      if (cancelled || interrupted) return;
      if (waitTimer !== null) {
        clearTimeout(waitTimer);
        waitTimer = null;
      }
      mutationObserver?.disconnect();
      mutationObserver = null;

      const observedContent = contentRef.current;
      if (observedContent && typeof ResizeObserver === "function") {
        resizeObserver = new ResizeObserver(() => {
          if (cancelled || interrupted || stabilizeTimer === null) return;
          if (pendingFrame !== null) window.cancelAnimationFrame(pendingFrame);
          pendingFrame = window.requestAnimationFrame(() => {
            pendingFrame = null;
            tryAlign();
          });
        });
        resizeObserver.observe(observedContent);
      }

      stabilizeTimer = setTimeout(() => {
        stabilizeTimer = null;
        if (pendingFrame !== null) {
          window.cancelAnimationFrame(pendingFrame);
          pendingFrame = null;
        }
        resizeObserver?.disconnect();
        resizeObserver = null;
      }, SCROLL_STABILIZE_WINDOW_MS);
    };

    const attemptOrWait = () => {
      if (cancelled || interrupted) return;
      if (tryAlign()) {
        startStabilizeWindow();
        return;
      }

      const rootToObserve =
        contentRef.current ?? scrollContainerRef.current ?? document.body;
      if (typeof MutationObserver === "function" && rootToObserve) {
        mutationObserver = new MutationObserver(() => {
          if (cancelled || interrupted) return;
          if (pendingFrame !== null) return;
          pendingFrame = window.requestAnimationFrame(() => {
            pendingFrame = null;
            if (tryAlign()) {
              startStabilizeWindow();
            }
          });
        });
        mutationObserver.observe(rootToObserve, {
          childList: true,
          subtree: true,
        });
      }

      waitTimer = setTimeout(() => {
        waitTimer = null;
        cleanupObservers();
      }, SCROLL_WAIT_FOR_TARGET_MS);
    };

    if (scrollContainer) {
      scrollContainer.addEventListener("wheel", handleInterrupt, {
        passive: true,
      });
      scrollContainer.addEventListener("touchstart", handleInterrupt, {
        passive: true,
      });
      scrollContainer.addEventListener("pointerdown", handleInterrupt, {
        passive: true,
      });
      scrollContainer.addEventListener("keydown", handleKeyDown);
    }

    pendingFrame = window.requestAnimationFrame(() => {
      pendingFrame = null;
      attemptOrWait();
    });

    return () => {
      cancelled = true;
      cleanupObservers();
      if (scrollContainer) {
        scrollContainer.removeEventListener("wheel", handleInterrupt);
        scrollContainer.removeEventListener("touchstart", handleInterrupt);
        scrollContainer.removeEventListener("pointerdown", handleInterrupt);
        scrollContainer.removeEventListener("keydown", handleKeyDown);
      }
    };
  }, [active, contentRef, scrollContainerRef, targetDomId, txId]);
}
