/**
 * 跨端图标中心 DTO（#391）。字段命名与 Rust 侧序列化后的 camelCase 完全一致，
 * 后端命令：`list_brand_icons` / `set_brand_icon_override` / `reset_brand_icon_override`。
 */

export type BrandIconSource = "builtin" | "remote" | "acp_market" | "user";

export interface BrandIconEntry {
  /** 已规范化的品牌键（trim + lower + `_` → `-`）。 */
  brandKey: string;
  displayName: string;
  /** 已规范化的别名列表。 */
  aliases: string[];
  accentColor: string | null;
  /** 1-2 字符文字占位。 */
  legacyIcon: string;
  /** 已消毒的标准 SVG 字符串；没有则空串。 */
  svgContent: string;
  /** 生效层（user > remote > builtin > acp_market）。 */
  source: BrandIconSource;
  sourceUrl: string | null;
  contentHash: string;
  updatedAt: string;
  customized: boolean;
}

export interface BrandIconRegistryView {
  tenantId: string;
  icons: BrandIconEntry[];
}

/** `set_brand_icon_override` 的入参（camelCase）。省略的字段表示不改动。 */
export interface BrandIconOverrideInput {
  brandKey: string;
  svgContent?: string | null;
  displayIcon?: string | null;
  accentColor?: string | null;
}
