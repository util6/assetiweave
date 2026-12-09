import type { BrandIconEntry } from "../../types/brandIcons";

/**
 * 带版本号的 `localStorage` 快照（#391 L0）。
 *
 * 快照只是首帧加速缓存：SQLite 才是运行时真相源，因此读写失败一律静默，
 * 照 `store/settings/settingsPersistence.ts` 的范式处理。
 */

export const BRAND_ICON_SNAPSHOT_KEY = "assetiweave.brandIcons.v1";
export const BRAND_ICON_SNAPSHOT_VERSION = 1;

export interface BrandIconSnapshot {
  icons: BrandIconEntry[];
  version: number;
}

export function readBrandIconSnapshot(): BrandIconEntry[] | null {
  try {
    if (typeof localStorage === "undefined") return null;
    const stored = localStorage.getItem(BRAND_ICON_SNAPSHOT_KEY);
    if (!stored) return null;
    const parsed = JSON.parse(stored) as Partial<BrandIconSnapshot> | null;
    if (!parsed || parsed.version !== BRAND_ICON_SNAPSHOT_VERSION) return null;
    if (!Array.isArray(parsed.icons)) return null;
    const icons = parsed.icons.filter(isBrandIconEntry);
    return icons.length > 0 ? icons : null;
  } catch {
    return null;
  }
}

export function writeBrandIconSnapshot(icons: readonly BrandIconEntry[]): void {
  try {
    if (typeof localStorage === "undefined") return;
    const snapshot: BrandIconSnapshot = {
      icons: [...icons],
      version: BRAND_ICON_SNAPSHOT_VERSION,
    };
    localStorage.setItem(BRAND_ICON_SNAPSHOT_KEY, JSON.stringify(snapshot));
  } catch {
    // The SQLite icon center is canonical; cache failures never block rendering.
  }
}

export function clearBrandIconSnapshot(): void {
  try {
    if (typeof localStorage === "undefined") return;
    localStorage.removeItem(BRAND_ICON_SNAPSHOT_KEY);
  } catch {
    // Ignore: the snapshot is a pure accelerator.
  }
}

function isBrandIconEntry(value: unknown): value is BrandIconEntry {
  if (!value || typeof value !== "object") return false;
  const entry = value as Partial<BrandIconEntry>;
  return (
    typeof entry.brandKey === "string" &&
    entry.brandKey.length > 0 &&
    typeof entry.displayName === "string" &&
    typeof entry.svgContent === "string" &&
    typeof entry.legacyIcon === "string" &&
    Array.isArray(entry.aliases)
  );
}
