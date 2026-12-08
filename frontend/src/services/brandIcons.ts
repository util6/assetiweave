import { invoke } from "@tauri-apps/api/core";
import type {
  BrandIconOverrideInput,
  BrandIconRegistryView,
} from "../types/brandIcons";

/** 当前租户合并后的全部品牌图标（4 级优先级已在后端解析完毕）。 */
export async function listBrandIcons(): Promise<BrandIconRegistryView> {
  return invoke<BrandIconRegistryView>("list_brand_icons");
}

/** 设置 / 更新某个品牌的用户覆盖（省略字段表示保持不变）。 */
export async function setBrandIconOverride(
  input: BrandIconOverrideInput,
): Promise<BrandIconRegistryView> {
  const args: Record<string, unknown> = { brandKey: input.brandKey };
  if (input.svgContent !== undefined) args.svgContent = input.svgContent;
  if (input.displayIcon !== undefined) args.displayIcon = input.displayIcon;
  if (input.accentColor !== undefined) args.accentColor = input.accentColor;
  return invoke<BrandIconRegistryView>("set_brand_icon_override", args);
}

/** 一键恢复默认：删除用户覆盖并回落到下一优先级层。 */
export async function resetBrandIconOverride(
  brandKey: string,
): Promise<BrandIconRegistryView> {
  return invoke<BrandIconRegistryView>("reset_brand_icon_override", {
    brandKey,
  });
}
