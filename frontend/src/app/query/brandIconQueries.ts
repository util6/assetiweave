import {
  queryOptions,
  useMutation,
  useQueryClient,
} from "@tanstack/react-query";
import {
  getIconRegistrySettings,
  listBrandIcons,
  resetBrandIconOverride,
  resetIconRegistrySource,
  setBrandIconOverride,
  setIconRegistrySource,
  syncIconRegistry,
} from "../../services/brandIcons";
import { applyBrandIconRegistryView } from "../../store/brandIcons/brandIconStore";
import type {
  BrandIconOverrideInput,
  BrandIconRegistryView,
  IconRegistrySourceView,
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
export const iconRegistrySettingsKey = ["icon-registry-settings"] as const;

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

export function iconRegistrySettingsQueryOptions() {
  return queryOptions<IconRegistrySourceView>({
    queryKey: iconRegistrySettingsKey,
    networkMode: "always",
    staleTime: Infinity,
    queryFn: () => getIconRegistrySettings(),
  });
}

export function useSetBrandIconOverride() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationKey: [...brandIconRegistryKey, "set-override"],
    networkMode: "always",
    mutationFn: async (input: BrandIconOverrideInput) =>
      await setBrandIconOverride(input),
    onSuccess: (view) => {
      applyBrandIconRegistryView(view);
      queryClient.setQueryData(brandIconRegistryKey, view);
    },
  });
}

export function useResetBrandIconOverride() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationKey: [...brandIconRegistryKey, "reset-override"],
    networkMode: "always",
    mutationFn: async (brandKey: string) =>
      await resetBrandIconOverride(brandKey),
    onSuccess: (view) => {
      applyBrandIconRegistryView(view);
      queryClient.setQueryData(brandIconRegistryKey, view);
    },
  });
}

export function useSetIconRegistrySource() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationKey: [...iconRegistrySettingsKey, "set-source"],
    networkMode: "always",
    mutationFn: async (source: string) => await setIconRegistrySource(source),
    onSuccess: (view) => {
      queryClient.setQueryData(iconRegistrySettingsKey, view);
    },
  });
}

export function useResetIconRegistrySource() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationKey: [...iconRegistrySettingsKey, "reset-source"],
    networkMode: "always",
    mutationFn: async () => await resetIconRegistrySource(),
    onSuccess: (view) => {
      queryClient.setQueryData(iconRegistrySettingsKey, view);
    },
  });
}

export function useSyncIconRegistry() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationKey: [...iconRegistrySettingsKey, "sync"],
    networkMode: "always",
    mutationFn: async () => await syncIconRegistry(),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: iconRegistrySettingsKey });
    },
  });
}
