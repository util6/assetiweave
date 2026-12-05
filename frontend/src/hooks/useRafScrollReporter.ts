import { useCallback, useEffect, useRef } from "react";

/**
 * 把高频滚动事件按 rAF 合并成一次状态上报，并在卸载时补报最后位置。
 *
 * 逐事件写入全局 Store 会让整页在滚动时按像素重渲染；
 * 逐事件丢弃又会丢掉卸载前的最终偏移，所以这里「合并 + 卸载补报」。
 */
export function useRafScrollReporter(
  onScrollTopChange?: (scrollTop: number) => void,
) {
  const frameRef = useRef<number | null>(null);
  const latestTopRef = useRef<number | null>(null);

  const reportScrollTop = useCallback(
    (scrollTop: number) => {
      if (!onScrollTopChange) return;
      latestTopRef.current = scrollTop;
      if (frameRef.current !== null) return;
      frameRef.current = window.requestAnimationFrame(() => {
        frameRef.current = null;
        if (latestTopRef.current !== null) {
          onScrollTopChange(latestTopRef.current);
        }
      });
    },
    [onScrollTopChange],
  );

  useEffect(
    () => () => {
      if (frameRef.current !== null) {
        window.cancelAnimationFrame(frameRef.current);
        frameRef.current = null;
      }
      // 卸载前补报最后位置，切走再回来才能恢复到真正离开时的偏移。
      if (latestTopRef.current !== null) {
        onScrollTopChange?.(latestTopRef.current);
      }
    },
    [onScrollTopChange],
  );

  return reportScrollTop;
}
