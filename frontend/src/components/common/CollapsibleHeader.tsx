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
 * 折叠头只关心“滚动主体当前的偏移”。上层容器在 capture 阶段可能还没有更新
 * `currentTarget`，因此这里只依赖结构而非完整的 SyntheticEvent。
 */
export interface ScrollTopSource {
  currentTarget: {
    scrollTop: number;
    /**
     * 可选的可滚动几何。只有 `scrollHeight > clientHeight > 0` 时才会推导底部边界，
     * 因此只上报 `scrollTop` 的调用方（旧测试替身、jsdom 默认几何）行为保持不变。
     */
    scrollHeight?: number;
    clientHeight?: number;
  };
}

export interface CollapsibleHeaderContextValue {
  visible: boolean;
  setVisible: (visible: boolean) => void;
  onScroll: (event: ScrollTopSource) => void;
  /**
   * 展开头部并把滚动基线设回指定位置。视图切换后重新可见时必须传入
   * 当前滚动容器的 `scrollTop`，否则下一次小幅向上滚动会被误判为向下折叠。
   */
  reset: (baselineScrollTop?: number) => void;
}

const CollapsibleHeaderContext =
  createContext<CollapsibleHeaderContextValue | null>(null);

export function useCollapsibleHeader() {
  return useContext(CollapsibleHeaderContext);
}

export interface UseCollapsibleHeaderOptions {
  /** 滚动距离达到多少像素时触发折叠或展开 (默认 8px) */
  threshold?: number;
  /** 距离顶部多少像素以内强制保持展开状态 (默认 10px) */
  topThreshold?: number;
  /** 距离底部多少像素以内视为贴底，只同步基线、绝不展开 (默认 16px) */
  bottomThreshold?: number;
  /** 可滚动余量低于该值时禁止折叠，≈页头释放高度 + 外边距上限 (默认 128px) */
  minScrollableRange?: number;
  /** 可见性翻转后的布局过渡冷却期，期间忽略负向差值 (默认 300ms) */
  layoutTransitionMs?: number;
  /** 初始是否展开 (默认 true) */
  initialVisible?: boolean;
}

interface ScrollGeometry {
  /** 经过顶部负值与底部过冲钳制后的偏移 */
  top: number;
  /** 推导出的最大偏移；几何不可读时为 null */
  maxTop: number | null;
  /** 可读的视口高度；不可读时为 null */
  clientHeight: number | null;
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
    Number.isFinite(source.scrollHeight)
      ? source.scrollHeight
      : null;

  if (
    clientHeight === null ||
    scrollHeight === null ||
    scrollHeight <= clientHeight
  ) {
    // 几何不可读：不推导底部，只规避 Mac 触控板顶部弹性负值
    return { top: Math.max(0, rawTop), maxTop: null, clientHeight };
  }

  const maxTop = Math.max(0, scrollHeight - clientHeight);
  return { top: Math.min(Math.max(0, rawTop), maxTop), maxTop, clientHeight };
}

export function useCollapsibleHeaderState({
  threshold = 8,
  topThreshold = 10,
  bottomThreshold = 16,
  minScrollableRange = 128,
  layoutTransitionMs = 300,
  initialVisible = true,
}: UseCollapsibleHeaderOptions = {}) {
  const [visible, setVisibleState] = useState(initialVisible);
  /** 与 state 同步的可见性快照：唯一的切换入口据此判重 */
  const visibleRef = useRef(initialVisible);
  /** 同向滚动的比较锚点：方向反转即清零重计 */
  const anchorRef = useRef(0);
  /** 当前累计方向：1 向下、-1 向上、0 未确定 */
  const directionRef = useRef(0);
  /** 最近一次可见性翻转的时刻，用于布局过渡冷却 */
  const lastTransitionAtRef = useRef(0);
  /** 翻转前的视口高度，供布局过渡判断参考 */
  const transitionClientHeightRef = useRef<number | null>(null);
  /** 最近一次处理的滚动目标，用于多栏布局下的容器隔离 */
  const lastTargetRef = useRef<ScrollTopSource["currentTarget"] | null>(null);

  const applyVisible = useCallback(
    (next: boolean, clientHeight: number | null) => {
      if (next === visibleRef.current) {
        return;
      }

      visibleRef.current = next;
      lastTransitionAtRef.current = Date.now();
      transitionClientHeightRef.current = clientHeight;
      setVisibleState(next);
    },
    [],
  );

  const setVisible = useCallback(
    (next: boolean) => {
      applyVisible(next, null);
    },
    [applyVisible],
  );

  const reset = useCallback(
    (baselineScrollTop = 0) => {
      applyVisible(true, null);
      anchorRef.current = baselineScrollTop;
      directionRef.current = 0;
      // 清掉冷却，保活视图返回后的小幅回滚要立刻生效
      lastTransitionAtRef.current = 0;
    },
    [applyVisible],
  );

  const onScroll = useCallback(
    (e: ScrollTopSource) => {
      const target = e.currentTarget;
      const { top, maxTop, clientHeight } = readScrollGeometry(target);

      // 0. 滚动容器隔离：多栏布局里不同容器共享同一基线会互相污染。
      //    只有真实 DOM 元素才做实例隔离；只给 scrollTop 的纯对象替身视为同一逻辑源
      const isElementTarget =
        typeof Element !== "undefined" && target instanceof Element;
      if (isElementTarget) {
        if (
          lastTargetRef.current !== null &&
          lastTargetRef.current !== target
        ) {
          lastTargetRef.current = target;
          anchorRef.current = top;
          directionRef.current = 0;
          transitionClientHeightRef.current = clientHeight;
          return;
        }
        lastTargetRef.current = target;
      }

      // 1. 最小可滚动余量守卫：余量太小时收起页头会把自己逼到无处可滚，
      //    随后又被迫弹回，形成震荡；这里强制展开，也是“已收起但余量归零”的自愈路径。
      //    必须排在冷却之前：收起页头让视口变高后，浏览器会把 scrollTop 钳制到 0，
      //    这一帧若是被冷却吞掉，可滚动余量已归零就再也不会产生 scroll 事件，页头将永久卡死。
      if (maxTop !== null && maxTop <= minScrollableRange) {
        applyVisible(true, clientHeight);
        anchorRef.current = top;
        directionRef.current = 0;
        return;
      }

      // 2. 顶部安全区：强制保持展开
      if (top <= topThreshold) {
        applyVisible(true, clientHeight);
        anchorRef.current = top;
        directionRef.current = 0;
        return;
      }

      // 3. 触底保护带：过冲被钳制到 maxTop，天然落在带内；只同步基线
      if (maxTop !== null && top >= maxTop - bottomThreshold) {
        anchorRef.current = top;
        directionRef.current = 0;
        return;
      }

      // 4. 布局过渡防反馈：页头收起 → 有界视口变高 → 浏览器把 scrollTop 钳制下降，
      //    这段负向差值不是“用户向上滚动”的意图，只同步基线。
      //    两个来源都算反馈：翻转后的动画窗口内，或本次观测到视口比翻转时更高。
      //    仅在几何可读时生效：内容已经装得下视口（maxTop 不可推导）时无冷却可言，
      //    否则会把「钳制到顶」这一帧也吞掉，页头卡在收起态再也滚不动。
      if (maxTop !== null && clientHeight !== null && top < anchorRef.current) {
        const viewportGrew =
          transitionClientHeightRef.current !== null &&
          clientHeight > transitionClientHeightRef.current;
        const withinTransition =
          Date.now() - lastTransitionAtRef.current < layoutTransitionMs;
        if (viewportGrew || withinTransition) {
          if (viewportGrew) {
            // 视口增高只消费一次：之后交给动画窗口兜底，避免长期抑制向上展开
            transitionClientHeightRef.current = clientHeight;
          }
          anchorRef.current = top;
          directionRef.current = 0;
          return;
        }
      }

      // 5. 同向累计滞回：方向反转清零重计，累计达到阈值才翻转可见性
      const delta = top - anchorRef.current;
      if (delta === 0) {
        return;
      }

      const nextDirection = delta > 0 ? 1 : -1;
      const reversed =
        directionRef.current !== 0 && nextDirection !== directionRef.current;
      if (reversed) {
        anchorRef.current = top;
        directionRef.current = nextDirection;
        return;
      }

      directionRef.current = nextDirection;
      if (Math.abs(delta) < threshold) {
        return;
      }

      applyVisible(nextDirection < 0, clientHeight);
      anchorRef.current = top;
      directionRef.current = 0;
    },
    [
      applyVisible,
      threshold,
      topThreshold,
      bottomThreshold,
      minScrollableRange,
      layoutTransitionMs,
    ],
  );

  return {
    visible,
    setVisible,
    onScroll,
    reset,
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
