import type {
  BrandIconEntry,
  BrandIconRegistryView,
} from "../../types/brandIcons";
import { builtinBrandIconSeed } from "./brandIconSeed";
import {
  readBrandIconSnapshot,
  writeBrandIconSnapshot,
} from "./brandIconSnapshot";

/**
 * 模块级图标中心 store（#391 两级零闪烁缓存）。
 *
 * `useBrandIconRegistry()` 必须在**没有任何 React Provider** 的情况下被调用
 * （大量既有测试直接 `renderToStaticMarkup(<AppBrandBadge …/>)`），所以这里用
 * `useSyncExternalStore` + 模块级单例实现同步读取：
 * - L0：`localStorage` 快照 → 内置静态种子，首帧同步命中；
 * - L1：后台单次 IPC 拉取合并视图后经 `applyBrandIconRegistryView` 写回。
 *
 * 键归一化与 `config/appIdentity.ts normalizeKey` 完全一致。
 */

export function normalizeBrandKey(value: string): string {
  return value.trim().toLowerCase().replace(/_/g, "-");
}

export interface BrandIconRegistryIndex {
  /** 规范化 `brandKey` 与全部 `aliases` 的 O(1) 查找表。 */
  readonly byKey: ReadonlyMap<string, BrandIconEntry>;
  readonly icons: readonly BrandIconEntry[];
  readonly tenantId: string;
}

function buildIndex(
  icons: readonly BrandIconEntry[],
  tenantId: string,
): BrandIconRegistryIndex {
  const byKey = new Map<string, BrandIconEntry>();
  for (const entry of icons) {
    // 先出现者优先：数组顺序即优先级，避免别名互相覆盖。
    for (const key of [entry.brandKey, ...entry.aliases]) {
      if (!key) continue;
      const normalized = normalizeBrandKey(key);
      if (!byKey.has(normalized)) byKey.set(normalized, entry);
    }
  }
  return { byKey, icons, tenantId };
}

/**
 * L0 首帧数据：快照优先，内置种子补齐快照里缺失的品牌
 * （快照可能是旧版本写的，升级后新增的内置品牌不能因此消失）。
 */
function initialIcons(): readonly BrandIconEntry[] {
  const snapshot = readBrandIconSnapshot();
  if (!snapshot) return builtinBrandIconSeed();
  const covered = new Set(
    snapshot.flatMap((entry) =>
      [entry.brandKey, ...entry.aliases].map(normalizeBrandKey),
    ),
  );
  const missing = builtinBrandIconSeed().filter(
    (entry) =>
      !covered.has(normalizeBrandKey(entry.brandKey)) &&
      !entry.aliases.some((alias) => covered.has(normalizeBrandKey(alias))),
  );
  return [...snapshot, ...missing];
}

let current: BrandIconRegistryIndex = buildIndex(initialIcons(), "");

const listeners = new Set<() => void>();

export function getBrandIconRegistrySnapshot(): BrandIconRegistryIndex {
  return current;
}

export function subscribeBrandIconRegistry(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/** 解析任意品牌键 / 别名；未知键返回 `null`。 */
export function resolveBrandIcon(
  value: string | null | undefined,
  index: BrandIconRegistryIndex = current,
): BrandIconEntry | null {
  if (!value) return null;
  return index.byKey.get(normalizeBrandKey(value)) ?? null;
}

/**
 * 写入新的合并视图并通知订阅者。同一份数组重复写入会被短路，
 * 避免无意义重渲染。
 */
export function publishBrandIconRegistry(
  icons: readonly BrandIconEntry[],
  tenantId = "",
): void {
  if (icons === current.icons && tenantId === current.tenantId) return;
  current = buildIndex(icons, tenantId);
  for (const listener of [...listeners]) listener();
}

/** L1 成功后统一落盘快照 + 发布内存态。 */
export function applyBrandIconRegistryView(view: BrandIconRegistryView): void {
  writeBrandIconSnapshot(view.icons);
  publishBrandIconRegistry(view.icons, view.tenantId);
}

/** 仅供测试：清空订阅者并回到内置种子。 */
export function resetBrandIconRegistryForTests(): void {
  current = buildIndex(builtinBrandIconSeed(), "");
  for (const listener of [...listeners]) listener();
}
