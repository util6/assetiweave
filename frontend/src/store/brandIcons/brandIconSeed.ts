import { appIdentityCatalog } from "../../config/appIdentity";
import type { BrandIconEntry } from "../../types/brandIcons";

/**
 * 内置静态种子（#391 L0 兜底）：无 `localStorage` 快照时首帧同步回退到这里，
 * 保证应用启动零白屏闪烁。种子与 `builtin-assets/app-registry.json` 同源。
 */

let cached: readonly BrandIconEntry[] | null = null;

export function builtinBrandIconSeed(): readonly BrandIconEntry[] {
  if (cached) return cached;
  cached = appIdentityCatalog.map((identity) => ({
    accentColor: identity.accentColor,
    aliases: [...identity.aliases],
    brandKey: identity.id,
    contentHash: stableContentHash(identity.svg),
    customized: false,
    displayName: identity.displayName,
    legacyIcon: identity.legacyIcon,
    source: "builtin" as const,
    sourceUrl: null,
    svgContent: identity.svg,
    updatedAt: "",
  }));
  return cached;
}

/** 稳定的 32 位 FNV-1a 摘要，仅用于前端种子内容比对。 */
export function stableContentHash(value: string): string {
  let hash = 0x811c9dc5;
  for (let index = 0; index < value.length; index += 1) {
    hash ^= value.charCodeAt(index);
    hash = Math.imul(hash, 0x01000193) >>> 0;
  }
  return hash.toString(16).padStart(8, "0");
}
