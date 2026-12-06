import {
  forwardRef,
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
} from "react";
import type { HTMLAttributes, ReactNode, UIEvent } from "react";
import { cn } from "../../../lib/utils";
import { useCollapsibleHeader } from "../CollapsibleHeader";

const useIsomorphicLayoutEffect =
  typeof window === "undefined" ? useEffect : useLayoutEffect;

export interface RenderSafeScrollSurfaceProps extends HTMLAttributes<HTMLDivElement> {
  children: ReactNode;
  /**
   * "primary": 主内容滚动面，驱动外层 WorkspacePageShell 页头折叠与状态同步；
   * "local" (默认): 局部/侧栏滚动面，仅提供不透明安全合成层，绝不触发页头变化。
   */
  scrollRole?: "primary" | "local";
  /**
   * 仅在 scrollRole="primary" 时生效（默认 true）。
   * 用于保活隐藏视图（如对话记录 browser/detail 双视图并存）：
   * 从 false -> true 或挂载为 true 时自动调用 syncScrollSource 同步当前 scrollTop；
   * 为 false 时忽略后台容器滚动事件。
   */
  active?: boolean;
}

export const RenderSafeScrollSurface = forwardRef<
  HTMLDivElement,
  RenderSafeScrollSurfaceProps
>(function RenderSafeScrollSurface(
  {
    children,
    className,
    onScroll,
    scrollRole = "local",
    active = true,
    ...props
  },
  ref,
) {
  const collapsible = useCollapsibleHeader();
  const registerPrimarySource = collapsible?.registerPrimarySource;
  const syncScrollSource = collapsible?.syncScrollSource;
  const reconcileScrollBounds = collapsible?.reconcileScrollBounds;
  const internalRef = useRef<HTMLDivElement | null>(null);
  const isPrimaryActive = scrollRole === "primary" && active;

  const setRefs = useCallback(
    (node: HTMLDivElement | null) => {
      internalRef.current = node;
      if (typeof ref === "function") {
        ref(node);
      } else if (ref) {
        ref.current = node;
      }
    },
    [ref],
  );

  // 注册激活的主滚动面：挂载/激活时同步当前偏移，卸载或失活归零时自愈展开页头。
  useIsomorphicLayoutEffect(() => {
    const element = internalRef.current;
    if (!isPrimaryActive || !element) {
      return undefined;
    }
    if (registerPrimarySource) {
      return registerPrimarySource(element);
    }
    syncScrollSource?.(element);
    return undefined;
  }, [isPrimaryActive, registerPrimarySource, syncScrollSource]);

  // 当主滚动面保持挂载但子内容因筛选等原因缩短至余量守卫内且未触发 scroll 事件时，自愈展开页头。
  useIsomorphicLayoutEffect(() => {
    const element = internalRef.current;
    if (!isPrimaryActive || !element || !reconcileScrollBounds) {
      return;
    }
    reconcileScrollBounds(element);
  });

  useIsomorphicLayoutEffect(() => {
    const element = internalRef.current;
    if (
      !isPrimaryActive ||
      !element ||
      !reconcileScrollBounds ||
      typeof ResizeObserver !== "function"
    ) {
      return undefined;
    }
    const reconcile = () => {
      if (internalRef.current) {
        reconcileScrollBounds(internalRef.current);
      }
    };
    const observer = new ResizeObserver(reconcile);
    observer.observe(element);
    if (element.firstElementChild) {
      observer.observe(element.firstElementChild);
    }
    return () => observer.disconnect();
  }, [isPrimaryActive, reconcileScrollBounds]);

  const handleScroll = (event: UIEvent<HTMLDivElement>) => {
    onScroll?.(event);
    if (isPrimaryActive) {
      collapsible?.onScroll(event);
    }
  };

  return (
    <div
      {...props}
      className={cn("render-safe-scroll-surface", className)}
      data-render-safe-scroll-surface=""
      data-scroll-role={scrollRole}
      onScroll={onScroll || isPrimaryActive ? handleScroll : undefined}
      ref={setRefs}
    >
      {children}
    </div>
  );
});
