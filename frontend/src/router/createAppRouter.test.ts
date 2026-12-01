/* @vitest-environment jsdom */
import type { QueryClient } from "@tanstack/react-query";
import { describe, expect, it, vi } from "vitest";
import { createAppRouter } from "./createAppRouter";

describe("createAppRouter", () => {
  it("工作区导航只改 memory history", async () => {
    const original = window.location.href;
    const router = createAppRouter("/skills/overview");
    await router.navigate({ to: "/skills/groups" });
    expect(router.state.location.pathname).toBe("/skills/groups");
    expect(window.location.href).toBe(original);
  });
});

describe("createAppRouter hover data preheat", () => {
  it("prefetches conversation adapters and sessions when preloading the sessions route", async () => {
    const prefetchQuery = vi.fn().mockResolvedValue(undefined);
    const router = createAppRouter("/skills/overview", {
      queryClient: { prefetchQuery } as unknown as QueryClient,
      getQueryScope: () => ({ tenantId: "tenant-1", epoch: 2 }),
    });

    await router.preloadRoute({ to: "/conversations/sessions" });

    const prefetchedKeys = prefetchQuery.mock.calls.map(
      (call) => (call[0] as { queryKey: readonly unknown[] }).queryKey,
    );
    expect(
      prefetchedKeys.some(
        (key) => key[3] === "conversations" && key[4] === "adapters",
      ),
    ).toBe(true);
    expect(
      prefetchedKeys.some(
        (key) => key[3] === "conversations" && key[4] === "sessions",
      ),
    ).toBe(true);
    // 作用域必须来自注入的 getQueryScope，而不是写死的 default 租户
    expect(
      prefetchedKeys.every((key) => key[1] === "tenant-1" && key[2] === 2),
    ).toBe(true);
  });

  it("prefetches the usage dashboard and memory recent snapshot on preload", async () => {
    const prefetchQuery = vi.fn().mockResolvedValue(undefined);
    const router = createAppRouter("/skills/overview", {
      queryClient: { prefetchQuery } as unknown as QueryClient,
      getQueryScope: () => ({ tenantId: "tenant-1", epoch: 1 }),
    });

    await router.preloadRoute({ to: "/conversations/usage" });
    await router.preloadRoute({ to: "/memory/recent" });

    const prefetchedKeys = prefetchQuery.mock.calls.map(
      (call) => (call[0] as { queryKey: readonly unknown[] }).queryKey,
    );
    expect(prefetchedKeys.some((key) => key[3] === "usage")).toBe(true);
    expect(
      prefetchedKeys.some((key) => key[3] === "memory" && key[4] === "recent"),
    ).toBe(true);
  });

  it("skips preheating when no query scope is available yet", async () => {
    const prefetchQuery = vi.fn().mockResolvedValue(undefined);
    const router = createAppRouter("/skills/overview", {
      queryClient: { prefetchQuery } as unknown as QueryClient,
      getQueryScope: () => null,
    });

    await router.preloadRoute({ to: "/conversations/sessions" });

    expect(prefetchQuery).not.toHaveBeenCalled();
  });

  it("creates a router without context for callers that only need route resolution", () => {
    const router = createAppRouter();
    expect(Object.keys(router.routesByPath)).toContain(
      "/conversations/sessions",
    );
  });
});
