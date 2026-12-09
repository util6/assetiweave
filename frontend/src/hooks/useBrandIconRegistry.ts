import { useSyncExternalStore } from "react";
import {
  getBrandIconRegistrySnapshot,
  resolveBrandIcon,
  subscribeBrandIconRegistry,
  type BrandIconRegistryIndex,
} from "../store/brandIcons/brandIconStore";
import type { BrandIconEntry } from "../types/brandIcons";

export interface BrandIconRegistryHandle extends BrandIconRegistryIndex {
  /** 按规范化 `brandKey` 或任一别名做 O(1) 查找。 */
  resolve: (value: string | null | undefined) => BrandIconEntry | null;
}

/**
 * 统一图标中心读取入口（#391）。
 *
 * 同步返回 L0 首帧数据（`localStorage` 快照或内置静态种子），因此
 * **不需要任何 React Provider**——既有 `renderToStaticMarkup(<AppBrandBadge/>)`
 * 类测试可以零改造继续工作。L1 后台拉取由 `BrandIconRegistrySync` 写入 store。
 */
export function useBrandIconRegistry(): BrandIconRegistryHandle {
  const index = useSyncExternalStore(
    subscribeBrandIconRegistry,
    getBrandIconRegistrySnapshot,
    getBrandIconRegistrySnapshot,
  );

  return {
    ...index,
    resolve: (value) => resolveBrandIcon(value, index),
  };
}
