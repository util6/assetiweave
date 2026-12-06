import {
  createContext,
  useCallback,
  useContext,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { cn } from "../../lib/utils";

/**
 * 折叠头只关心滚动容器的偏移与可读几何，不依赖完整的 SyntheticEvent。
 */
export interface ScrollTopSource {
  currentTarget: {
    scrollTop: number;
    /**
     * 可选的可滚动几何。只有 `scrollHeight > clientHeight > 0` 时才会推导底部边界，
     * 因此只上报 `scrollTop` 的调用方（测试替身、jsdom 默认几何）行为保持不变。
     */
    scrollHeight?: number;
    clientHeight?: number;
  };
}

export interface CollapsibleHeaderContextValue {
  visible: boolean;
  setVisible: (visible: boolean) => void;
  /** 主滚动面滚动事件入口 */
  onScroll: (event: ScrollTopSource) => void;
  /**
   * 主滚动面挂载、保活视图重新激活或恢复历史 scrollTop 时调用：
   * 按目标容器当前几何同步页头状态（top <= topThreshold 或余量不足则展开，否则收起），
   * 并重置向下滚动比较锚点。
   */
  syncScrollSource: (source: ScrollTopSource["currentTarget"]) => void;
  /**
   * 主滚动面内容几何变化（如筛选缩短列表但未触发 scroll 事件）时调用：
   * 当余量跌入守卫区间或被钳制回顶部时立即自愈展开，不提前收起尚未达阈值的展开态。
   */
  reconcileScrollBounds?: (source: ScrollTopSource["currentTarget"]) => void;
  /**
   * 注册当前激活的主滚动面实例。返回卸载/失活清理函数：
   * 当最后一个激活主滚动面卸载（如进入空态、报错态或加载态）时，页头自动自愈恢复展开。
   */
  registerPrimarySource?: (source: HTMLElement) => () => void;
}

const CollapsibleHeaderContext =
  createContext<CollapsibleHeaderContextValue | null>(null);

export function useCollapsibleHeader() {
  return useContext(CollapsibleHeaderContext);
}

export interface UseCollapsibleHeaderOptions {
  /** 离开顶部后向下滚动累计达到多少像素才触发收起（默认 8px） */
  collapseThreshold?: number;
  /** 距离顶部多少像素以内视为触顶并强制展开（默认 10px） */
  topThreshold?: number;
  /** 可滚动总余量（scrollHeight - clientHeight）低于或等于该值时禁止收起并自愈展开（默认 128px） */
  minScrollableRange?: number;
  /** 初始是否展开（默认 true） */
  initialVisible?: boolean;
}

interface ScrollGeometry {
  /** 经过顶部负值与底部过冲钳制后的偏移 */
  top: number;
  /** 推导出的最大偏移；几何不可读时为 null */
  maxTop: number | null;
}

function readScrollGeometry(source: {
  scrollTop: number;
  scrollHeight?: number;
  clientHeight?: number;
}): ScrollGeometry {
  const rawTop = source.scrollTop;
  const clientHeight =
    typeof source.clientHeight === "number" &&
    Number.isFinite(source.clientHeight) &&
    source.clientHeight > 0
      ? source.clientHeight
      : null;
  const scrollHeight =
    typeof source.scrollHeight === "number" &&
    Number.isFinite(source.scrollHeight) &&
    source.scrollHeight > 0
      ? source.scrollHeight
      : null;

  if (clientHeight === null || scrollHeight === null) {
    // 几何不可读：不推导底部，只规避 Mac 触控板顶部弹性负值
    return { top: Math.max(0, rawTop), maxTop: null };
  }

  const maxTop = Math.max(0, scrollHeight - clientHeight);
  return { top: Math.min(Math.max(0, rawTop), maxTop), maxTop };
}

export function useCollapsibleHeaderState({
  collapseThreshold = 8,
  topThreshold = 10,
  minScrollableRange = 128,
  initialVisible = true,
}: UseCollapsibleHeaderOptions = {}) {
  const [visible, setVisibleState] = useState(initialVisible);
  /** 与 state 同步的可见性快照：唯一的切换入口据此判重 */
  const visibleRef = useRef(initialVisible);
  /** 展开态下向下滚动的比较锚点 */
  const anchorRef = useRef(0);
  /** 最近一次处理的主滚动目标，防止未显式隔离的多容器事件互相污染 */
  const lastTargetRef = useRef<ScrollTopSource["currentTarget"] | null>(null);
  /** 当前挂载且处于激活态的主滚动面集合：归零时自愈展开页头 */
  const activePrimarySourcesRef = useRef<Set<HTMLElement>>(new Set());

  const applyVisible = useCallback((next: boolean) => {
    if (next === visibleRef.current) {
      return;
    }
    visibleRef.current = next;
    setVisibleState(next);
  }, []);

  const setVisible = useCallback(
    (next: boolean) => {
      applyVisible(next);
    },
    [applyVisible],
  );

  const syncScrollSource = useCallback(
    (source: ScrollTopSource["currentTarget"]) => {
      if (!source) {
        return;
      }
      const { top, maxTop } = readScrollGeometry(source);
      if (typeof Element !== "undefined" && source instanceof Element) {
        lastTargetRef.current = source;
      }
      anchorRef.current = top;

      if (maxTop !== null && maxTop <= minScrollableRange) {
        applyVisible(true);
        return;
      }

      applyVisible(top <= topThreshold);
    },
    [applyVisible, minScrollableRange, topThreshold],
  );

  const reconcileScrollBounds = useCallback(
    (source: ScrollTopSource["currentTarget"]) => {
      if (!source) {
        return;
      }
      const { top, maxTop } = readScrollGeometry(source);
      if (
        (maxTop !== null && maxTop <= minScrollableRange) ||
        top <= topThreshold
      ) {
        applyVisible(true);
        anchorRef.current = top;
        return;
      }
      if (top < anchorRef.current) {
        anchorRef.current = top;
      }
    },
    [applyVisible, minScrollableRange, topThreshold],
  );

  const registerPrimarySource = useCallback(
    (source: HTMLElement) => {
      activePrimarySourcesRef.current.add(source);
      syncScrollSource(source);
      return () => {
        activePrimarySourcesRef.current.delete(source);
        if (lastTargetRef.current === source) {
          lastTargetRef.current = null;
        }
        if (activePrimarySourcesRef.current.size === 0) {
          anchorRef.current = 0;
          applyVisible(true);
        }
      };
    },
    [applyVisible, syncScrollSource],
  );

  const onScroll = useCallback(
    (e: ScrollTopSource) => {
      const target = e.currentTarget;
      const { top, maxTop } = readScrollGeometry(target);

      // 容器实例隔离：只有真实 DOM 元素才做目标比对，纯对象替身视为同一逻辑源
      const isElementTarget =
        typeof Element !== "undefined" && target instanceof Element;
      if (isElementTarget) {
        if (
          lastTargetRef.current !== null &&
          lastTargetRef.current !== target
        ) {
          lastTargetRef.current = target;
          anchorRef.current = top;
          return;
        }
        lastTargetRef.current = target;
      }

      // 1. 最小可滚动余量守卫：余量过小时禁止收起，并使已收起态自愈展开
      if (maxTop !== null && maxTop <= minScrollableRange) {
        applyVisible(true);
        anchorRef.current = top;
        return;
      }

      // 2. 触顶显露规则（唯一自动展开路径）
      if (top <= topThreshold) {
        applyVisible(true);
        anchorRef.current = top;
        return;
      }

      // 3. 已收起态保持规则：未回到顶部阈值内一律保持折叠
      if (!visibleRef.current) {
        anchorRef.current = top;
        return;
      }

      // 4. 展开态离顶下滑收起规则
      if (top < anchorRef.current) {
        anchorRef.current = top;
        return;
      }

      if (top - anchorRef.current >= collapseThreshold) {
        applyVisible(false);
        anchorRef.current = top;
      }
    },
    [applyVisible, collapseThreshold, minScrollableRange, topThreshold],
  );

  return {
    visible,
    setVisible,
    onScroll,
    syncScrollSource,
    reconcileScrollBounds,
    registerPrimarySource,
  };
}

export function CollapsibleHeaderProvider({
  children,
  ...options
}: {
  children: ReactNode;
} & UseCollapsibleHeaderOptions) {
  const state = useCollapsibleHeaderState(options);

  return (
    <CollapsibleHeaderContext.Provider value={state}>
      {children}
    </CollapsibleHeaderContext.Provider>
  );
}

export function CollapsibleHeader({
  children,
  className,
  visible: controlledVisible,
}: {
  children: ReactNode;
  className?: string;
  visible?: boolean;
}) {
  const context = useCollapsibleHeader();
  const visible = controlledVisible ?? context?.visible ?? true;

  return (
    <div
      className={cn("collapsible-header-shell shrink-0", className)}
      data-collapsed={!visible}
      aria-hidden={!visible}
    >
      <div className="min-h-0 overflow-hidden">{children}</div>
    </div>
  );
}
