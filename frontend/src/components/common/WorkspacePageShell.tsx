import {
  createContext,
  useContext,
  useMemo,
  useState,
  type CSSProperties,
  type ReactNode,
} from "react";
import { createPortal } from "react-dom";
import { cn } from "../../lib/utils";
import {
  CollapsibleHeader,
  CollapsibleHeaderProvider,
} from "./CollapsibleHeader";

const WorkspaceToolbarSlotContext = createContext<{
  inShell: boolean;
  host: HTMLDivElement | null;
}>({
  inShell: false,
  host: null,
});

export interface WorkspacePageShellProps {
  /** 可折叠顶栏内容（通常为 <PageHeader />） */
  header?: ReactNode;
  /** 顶栏是否允许随主滚动面折叠（默认 true） */
  collapsible?: boolean;
  /** 固定在顶栏下方、永不随内容滚走的操作区槽位（如 DataToolbar、AssetToolbar、筛选状态横幅等） */
  toolbar?: ReactNode;
  /** 主工作区自由内容区（单容器列表、网格或 ResizableColumns 均可） */
  children: ReactNode;
  className?: string;
  headerClassName?: string;
  style?: CSSProperties;
}

export function WorkspacePageShell({
  header,
  collapsible = true,
  toolbar,
  children,
  className,
  headerClassName,
  style,
}: WorkspacePageShellProps) {
  const [toolbarHost, setToolbarHost] = useState<HTMLDivElement | null>(null);
  const slotContextValue = useMemo(
    () => ({ inShell: true, host: toolbarHost }),
    [toolbarHost],
  );

  return (
    <CollapsibleHeaderProvider>
      <WorkspaceToolbarSlotContext.Provider value={slotContextValue}>
        <section
          className={cn(
            "app-bounded-route flex w-full flex-col gap-[var(--app-section-gap)] px-[var(--app-page-x)] py-[var(--app-page-y)]",
            className,
          )}
          style={style}
        >
          {header ? (
            collapsible ? (
              <CollapsibleHeader className={headerClassName}>
                {header}
              </CollapsibleHeader>
            ) : (
              <div className={cn("shrink-0", headerClassName)}>{header}</div>
            )
          ) : null}
          <div
            className="flex shrink-0 flex-col gap-[var(--app-section-gap)] empty:hidden"
            data-workspace-toolbar=""
            ref={setToolbarHost}
          >
            {toolbar}
          </div>
          {children}
        </section>
      </WorkspaceToolbarSlotContext.Provider>
    </CollapsibleHeaderProvider>
  );
}

/**
 * 供子工作区（如记忆近期工作视图）将专属工具栏与状态横幅投射到外层 WorkspacePageShell
 * 的标准工具栏槽位，避免在业务组件中泄漏 `data-workspace-toolbar` 壳层私有协议；
 * 当组件在单测中脱离 WorkspacePageShell 独立挂载时，自动回退为内联渲染。
 */
export function WorkspaceToolbarSlot({
  children,
  className,
}: {
  children: ReactNode;
  className?: string;
}) {
  const { inShell, host } = useContext(WorkspaceToolbarSlotContext);
  const content = (
    <div className={cn("flex shrink-0 flex-col gap-3", className)}>
      {children}
    </div>
  );

  if (!inShell) {
    return content;
  }
  return host ? createPortal(content, host) : null;
}
