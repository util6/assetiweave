import { useEffect, useRef } from "react";
import {
  useMutation,
  useQueryClient,
  type QueryClient,
  type UseMutationResult,
} from "@tanstack/react-query";
import type { NavigationModel } from "../../router/types";
import {
  updateAppShortcuts,
  updateAssetDescription,
  updateNavigationModel,
} from "../../services/catalog";
import type { AppShortcut, Asset } from "../../types";
import { catalogKeys } from "./catalogQueries";

export type CatalogInvalidation =
  | "assets"
  | "sources"
  | "profiles"
  | "overview"
  | "mountStatuses"
  | "shortcuts"
  | "groups"
  | "skillSources"
  | "skillAssets";

export async function invalidateCatalog(
  client: QueryClient,
  resources: readonly CatalogInvalidation[],
): Promise<void> {
  const uniqueResources = new Set(resources);
  const tasks: Promise<void>[] = [];

  for (const resource of uniqueResources) {
    switch (resource) {
      case "assets":
        tasks.push(
          client.invalidateQueries({
            queryKey: catalogKeys.assetsPrefix(),
          }),
        );
        break;
      case "sources":
        tasks.push(
          client.invalidateQueries({ queryKey: catalogKeys.sources() }),
        );
        break;
      case "profiles":
        tasks.push(
          client.invalidateQueries({ queryKey: catalogKeys.profiles() }),
        );
        break;
      case "overview":
        tasks.push(
          client.invalidateQueries({ queryKey: catalogKeys.overview() }),
        );
        break;
      case "mountStatuses":
        tasks.push(
          client.invalidateQueries({
            queryKey: catalogKeys.mountStatuses(),
          }),
        );
        break;
      case "shortcuts":
        tasks.push(
          client.invalidateQueries({ queryKey: catalogKeys.shortcuts() }),
        );
        break;
      case "groups":
        tasks.push(
          client.invalidateQueries({ queryKey: catalogKeys.groups() }),
        );
        break;
      case "skillSources":
        tasks.push(
          client.invalidateQueries({
            queryKey: catalogKeys.skillSources(),
          }),
        );
        break;
      case "skillAssets":
        tasks.push(
          client.invalidateQueries({
            queryKey: catalogKeys.skillAssets(),
          }),
        );
        break;
    }
  }

  await Promise.all(tasks);
}

export function useUpdateAssetDescription(): UseMutationResult<
  Asset,
  Error,
  { assetId: string; description: string | null }
> {
  const queryClient = useQueryClient();
  return useMutation({
    networkMode: "always",
    mutationFn: ({
      assetId,
      description,
    }: {
      assetId: string;
      description: string | null;
    }) => updateAssetDescription(assetId, description),
    onSuccess: (updatedAsset) => {
      queryClient.setQueriesData<Asset[]>(
        { queryKey: catalogKeys.assetsPrefix() },
        (current) =>
          current?.map((asset) =>
            asset.id === updatedAsset.id ? updatedAsset : asset,
          ),
      );
    },
  });
}

export function useSaveNavigation(options?: {
  onSettled?: (result: { success: boolean; model: NavigationModel }) => void;
}): {
  save(model: NavigationModel): Promise<NavigationModel>;
  schedule(model: NavigationModel): void;
} {
  const queryClient = useQueryClient();
  const sequenceRef = useRef(0);
  const timerRef = useRef<ReturnType<typeof setTimeout> | null>(null);

  const mutation = useMutation({
    mutationKey: catalogKeys.navigation(),
    networkMode: "always",
    scope: { id: JSON.stringify(catalogKeys.navigation()) },
    mutationFn: async ({
      model,
      sequence,
    }: {
      model: NavigationModel;
      sequence: number;
    }) => {
      const saved = await updateNavigationModel(model);
      return { saved, sequence };
    },
    onSuccess: ({ saved, sequence }) => {
      if (sequenceRef.current === sequence) {
        queryClient.setQueryData(catalogKeys.navigation(), saved);
      }
    },
    onSettled: (data, error, variables) => {
      options?.onSettled?.({
        success: !error,
        model: data?.saved ?? variables.model,
      });
    },
  });

  useEffect(() => {
    return () => {
      if (timerRef.current !== null) {
        clearTimeout(timerRef.current);
        timerRef.current = null;
      }
    };
  }, []);

  function schedule(model: NavigationModel) {
    const sequence = ++sequenceRef.current;
    queryClient.setQueryData(catalogKeys.navigation(), model);
    if (timerRef.current !== null) {
      clearTimeout(timerRef.current);
    }
    timerRef.current = setTimeout(() => {
      timerRef.current = null;
      mutation.mutate({ model, sequence });
    }, 120);
  }

  async function save(model: NavigationModel): Promise<NavigationModel> {
    if (timerRef.current !== null) {
      clearTimeout(timerRef.current);
      timerRef.current = null;
    }
    const sequence = ++sequenceRef.current;
    queryClient.setQueryData(catalogKeys.navigation(), model);
    const { saved } = await mutation.mutateAsync({ model, sequence });
    return saved;
  }

  return { save, schedule };
}

export function useSaveAppShortcuts() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationKey: catalogKeys.shortcuts(),
    networkMode: "always",
    mutationFn: async (shortcuts: AppShortcut[]) => {
      queryClient.setQueryData(catalogKeys.shortcuts(), shortcuts);
      return await updateAppShortcuts(shortcuts);
    },
    onSuccess: (savedShortcuts) => {
      queryClient.setQueryData(catalogKeys.shortcuts(), savedShortcuts);
    },
  });
}
