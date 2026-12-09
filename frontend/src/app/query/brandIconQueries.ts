import { queryOptions, useMutation } from "@tanstack/react-query";
import {
  listBrandIcons,
  resetBrandIconOverride,
  setBrandIconOverride,
} from "../../services/brandIcons";
import { applyBrandIconRegistryView } from "../../store/brandIcons/brandIconStore";
import type {
  BrandIconOverrideInput,
  BrandIconRegistryView,
} from "../../types/brandIcons";

/**
 * 图标中心查询（#391 L1）。
 *
 * - 首帧由模块级 store 的 L0 数据承担，这里**不设 `initialData`**，避免把
 *   种子伪装成新鲜数据；
 * - `staleTime: Infinity`：合并视图只在写入后变化，由 `settings` 状态域的
 *   `state-invalidated` 事件精准失效驱动刷新（ADR-0025），绝不全量刷新。
 */
export const brandIconRegistryKey = ["brand-icon-registry"] as const;

export function brandIconRegistryQueryOptions() {
  return queryOptions<BrandIconRegistryView>({
    queryKey: brandIconRegistryKey,
    networkMode: "always",
    staleTime: Infinity,
    queryFn: async () => {
      const view = await listBrandIcons();
      applyBrandIconRegistryView(view);
      return view;
    },
  });
}

export function useSetBrandIconOverride() {
  return useMutation({
    mutationKey: [...brandIconRegistryKey, "set-override"],
    networkMode: "always",
    mutationFn: async (input: BrandIconOverrideInput) =>
      await setBrandIconOverride(input),
    onSuccess: (view) => applyBrandIconRegistryView(view),
  });
}

export function useResetBrandIconOverride() {
  return useMutation({
    mutationKey: [...brandIconRegistryKey, "reset-override"],
    networkMode: "always",
    mutationFn: async (brandKey: string) =>
      await resetBrandIconOverride(brandKey),
    onSuccess: (view) => applyBrandIconRegistryView(view),
  });
}
