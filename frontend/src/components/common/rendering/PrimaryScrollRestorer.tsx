import type { RefObject } from "react";
import { useCollapsibleHeader } from "../CollapsibleHeader";
import { useRestoredScrollTop } from "./restoreScrollTop";

/**
 * 供使用 WorkspacePageShell 的页面在壳层内部挂载，
 * 以正确读取 CollapsibleHeaderContext 并在数据就绪后恢复主滚动位置。
 */
export function PrimaryScrollRestorer({
  active = true,
  ready,
  resetKey,
  scrollElementRef,
  targetScrollTop,
  virtualized = false,
}: {
  active?: boolean;
  ready: boolean;
  resetKey?: unknown;
  scrollElementRef: RefObject<HTMLElement | null>;
  targetScrollTop: number;
  virtualized?: boolean;
}): null {
  const collapsible = useCollapsibleHeader();
  useRestoredScrollTop({
    active,
    collapsible,
    ready,
    resetKey,
    scrollElementRef,
    targetScrollTop,
    virtualized,
  });
  return null;
}
