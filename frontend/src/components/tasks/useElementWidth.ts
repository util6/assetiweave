import { useEffect, useRef, useState } from "react";

export interface UseElementWidthResult<T extends HTMLElement> {
  /** 挂到被观测容器上。 */
  ref: React.RefObject<T | null>;
  /** 容器当前宽度（px）；未观测到时为 null。 */
  width: number | null;
}

/**
 * 观测容器宽度，用于「窄宽按优先级隐藏次要信息」。
 *
 * 仓库 Tailwind 3.4 未启用容器查询插件，因此用 ResizeObserver 实现，
 * 避免为此引入新依赖。
 */
export function useElementWidth<
  T extends HTMLElement,
>(): UseElementWidthResult<T> {
  const ref = useRef<T | null>(null);
  const [width, setWidth] = useState<number | null>(null);

  useEffect(() => {
    const element = ref.current;
    if (!element) return;

    setWidth(element.clientWidth || null);

    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver((entries) => {
      const entry = entries[0];
      if (!entry) return;
      const next = entry.contentRect.width || element.clientWidth || null;
      setWidth(next);
    });
    observer.observe(element);
    return () => observer.disconnect();
  }, []);

  return { ref, width };
}
