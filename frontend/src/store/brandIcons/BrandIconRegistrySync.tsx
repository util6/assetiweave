import { useEffect } from "react";
import { useQuery } from "@tanstack/react-query";
import { brandIconRegistryQueryOptions } from "../../app/query/brandIconQueries";
import { applyBrandIconRegistryView } from "./brandIconStore";

/**
 * L1 后台拉取驱动（#391）。
 *
 * 挂在 `AppProviders` 里：单次 IPC 拉取合并视图，成功后刷新 `localStorage`
 * 快照并发布到模块级 store。所有读取方（`useBrandIconRegistry`）无需 Provider。
 */
export function BrandIconRegistrySync(): null {
  const { data } = useQuery(brandIconRegistryQueryOptions());

  useEffect(() => {
    if (!data) return;
    applyBrandIconRegistryView(data);
  }, [data]);

  return null;
}
