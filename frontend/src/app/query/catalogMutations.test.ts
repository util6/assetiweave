/* @vitest-environment jsdom */

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";

import { act, renderHook, waitFor } from "@testing-library/react";
import { createElement, type ReactNode } from "react";

import { describe, expect, it, vi } from "vitest";
import {
  invalidateCatalog,
  useUpdateAssetDescription,
} from "./catalogMutations";
import { catalogKeys } from "./catalogQueries";
import type { Asset } from "../../types";

const updateAssetDescriptionMock = vi.hoisted(() => vi.fn());

vi.mock("../../services/catalog", () => ({
  updateAssetDescription: updateAssetDescriptionMock,
  updateNavigationModel: vi.fn(),
  updateAppShortcuts: vi.fn(),
}));

describe("catalogMutations", () => {
  it("批量完成每个资源只失效一次", async () => {
    const client = new QueryClient();
    const invalidate = vi
      .spyOn(client, "invalidateQueries")
      .mockResolvedValue();
    await invalidateCatalog(client, [
      "mountStatuses",
      "overview",
      "mountStatuses",
    ]);
    expect(invalidate).toHaveBeenCalledTimes(2);
    expect(invalidate).toHaveBeenCalledWith({
      queryKey: catalogKeys.mountStatuses(),
    });
    expect(invalidate).toHaveBeenCalledWith({
      queryKey: catalogKeys.overview(),
    });
    client.clear();
  });

  it("写失败不伪造成功并保留错误状态", async () => {
    const client = new QueryClient({
      defaultOptions: { mutations: { retry: false } },
    });
    updateAssetDescriptionMock.mockRejectedValueOnce(
      new Error("IPC failed to update description"),
    );

    const wrapper = ({ children }: { children: ReactNode }) =>
      createElement(QueryClientProvider, { client }, children);

    const { result } = renderHook(() => useUpdateAssetDescription(), {
      wrapper,
    });

    await act(async () => {
      await expect(
        result.current.mutateAsync({
          assetId: "asset-1",
          description: "New description",
        }),
      ).rejects.toThrow("IPC failed to update description");
    });

    await waitFor(() => {
      expect(result.current.isError).toBe(true);
    });
    expect(result.current.error?.message).toBe(
      "IPC failed to update description",
    );
  });

  it("mutation 成功时更新本地资产缓存", async () => {
    const client = new QueryClient({
      defaultOptions: { mutations: { retry: false } },
    });

    const asset: Asset = {
      id: "asset-1",
      name: "Skill 1",
      kind: "skill",
      format: "directory",
      relative_path: "skills/skill-1",
      stored_path: "/test/skills/skill-1",
      description: "Old description",
      source_id: "src-1",
      discovered_at: "2026-01-01T00:00:00Z",
      updated_at: "2026-01-01T00:00:00Z",
    };

    client.setQueryData(catalogKeys.assets("skill"), [asset]);

    const updated: Asset = {
      ...asset,
      description: "Updated description",
    };
    updateAssetDescriptionMock.mockResolvedValueOnce(updated);

    const wrapper = ({ children }: { children: ReactNode }) =>
      createElement(QueryClientProvider, { client }, children);

    const { result } = renderHook(() => useUpdateAssetDescription(), {
      wrapper,
    });

    await act(async () => {
      await result.current.mutateAsync({
        assetId: "asset-1",
        description: "Updated description",
      });
    });

    const data = client.getQueryData<Asset[]>(catalogKeys.assets("skill"));
    expect(data?.[0].description).toBe("Updated description");
  });
});
