import { invoke } from "@tauri-apps/api/core";
import type {
  BrandIconOverrideInput,
  BrandIconRegistryView,
  IconRegistrySourceView,
} from "../types/brandIcons";
import type { TaskView } from "../types/taskCenter";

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

/** 读取远程图标清单源与上次同步摘要（零网络请求）。 */
export async function getIconRegistrySettings(): Promise<IconRegistrySourceView> {
  return invoke<IconRegistrySourceView>("get_icon_registry_settings");
}

/** 保存自定义远程图标清单 URL（后端校验 https / loopback http / file://）。 */
export async function setIconRegistrySource(
  source: string,
): Promise<IconRegistrySourceView> {
  return invoke<IconRegistrySourceView>("set_icon_registry_source", {
    source,
  });
}

/** 清空远程图标源设置，恢复静默默认状态。 */
export async function resetIconRegistrySource(): Promise<IconRegistrySourceView> {
  return invoke<IconRegistrySourceView>("reset_icon_registry_source");
}

/** 触发 ADR-0017 两阶段远程图标清单后台同步。 */
export async function syncIconRegistry(): Promise<TaskView> {
  return invoke<TaskView>("sync_icon_registry");
}
