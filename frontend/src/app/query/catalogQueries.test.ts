import { QueryClient } from "@tanstack/react-query";
import { afterEach, expect, it, vi } from "vitest";
import { assetsQueryOptions, catalogKeys } from "./catalogQueries";

const listAssets = vi.hoisted(() => vi.fn(async () => []));
vi.mock("../../services/catalog", () => ({ listAssets }));

afterEach(() => vi.clearAllMocks());

it("同 key 的并发 Catalog 读取只有一个请求", async () => {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  const options = assetsQueryOptions("skill");
  await Promise.all([client.fetchQuery(options), client.fetchQuery(options)]);
  expect(listAssets).toHaveBeenCalledTimes(1);
  expect(client.getQueryData(options.queryKey)).toEqual([]);
  client.clear();
});

it("catalogKeys 构造准确的多级资源键", () => {
  expect(catalogKeys.root()).toEqual(["catalog"]);
  expect(catalogKeys.assets("skill")).toEqual([
    "catalog",
    "assets",
    "skill",
  ]);
  expect(catalogKeys.assets()).toEqual(["catalog", "assets", "all"]);
  expect(catalogKeys.sources()).toEqual(["catalog", "sources"]);
  expect(catalogKeys.profiles()).toEqual(["catalog", "profiles"]);
  expect(catalogKeys.overview()).toEqual(["catalog", "overview"]);
  expect(catalogKeys.shortcuts()).toEqual(["catalog", "shortcuts"]);
  expect(catalogKeys.mountStatuses()).toEqual(["catalog", "mountStatuses"]);
  expect(catalogKeys.navigation()).toEqual(["catalog", "navigation"]);
});
