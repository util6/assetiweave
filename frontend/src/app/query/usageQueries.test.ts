import { QueryClient } from "@tanstack/react-query";
import { afterEach, describe, expect, it, vi } from "vitest";
import { LOCAL_GC_TIME_MS, LOCAL_READ_STALE_TIME_MS } from "./cachePolicy";
import { usageDashboardQueryOptions, usageKeys } from "./usageQueries";

const getConversationUsageDashboardMock = vi.hoisted(() =>
  vi.fn(async () => ({ hero: { requestsCount: 1 } })),
);

vi.mock("../../services/usage", () => ({
  getConversationUsageDashboard: getConversationUsageDashboardMock,
}));

const scope = { tenantId: "tenant-1", epoch: 2 };
let client: QueryClient | null = null;

afterEach(() => {
  client?.clear();
  client = null;
  vi.clearAllMocks();
});

describe("usageKeys", () => {
  it("separates cache entries per filter dimension", () => {
    const base = usageKeys.dashboard(scope, { timeRange: "last_7_days" });
    expect(base).toEqual([
      "tenant",
      "tenant-1",
      2,
      "usage",
      "dashboard",
      "last_7_days",
      null,
      null,
      null,
      null,
      0,
    ]);
    expect(
      usageKeys.dashboard(scope, {
        endDate: "2026-11-20",
        projectPath: "proj-1",
        sourceId: "src-1",
        startDate: "2026-11-01",
        timeRange: "custom",
        timezoneOffsetMinutes: -480,
      }),
    ).toEqual([
      "tenant",
      "tenant-1",
      2,
      "usage",
      "dashboard",
      "custom",
      "2026-11-01",
      "2026-11-20",
      "src-1",
      "proj-1",
      -480,
    ]);
  });
});

describe("usageDashboardQueryOptions", () => {
  it("applies the local-first cache policy and keeps previous data while refiltering", () => {
    const options = usageDashboardQueryOptions(scope, {
      timeRange: "last_7_days",
    });
    expect(options.staleTime).toBe(LOCAL_READ_STALE_TIME_MS);
    expect(options.gcTime).toBe(LOCAL_GC_TIME_MS);
    expect(options.placeholderData).toBeTypeOf("function");
    expect(options.retry).toBe(false);
  });

  it("reuses the cached dashboard while the filter is unchanged", async () => {
    client = new QueryClient();
    const options = usageDashboardQueryOptions(scope, {
      timeRange: "last_7_days",
    });

    await client.fetchQuery(options);
    await client.fetchQuery(options);

    expect(getConversationUsageDashboardMock).toHaveBeenCalledTimes(1);
    expect(getConversationUsageDashboardMock).toHaveBeenCalledWith({
      timeRange: "last_7_days",
    });
  });
});
