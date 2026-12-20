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
    const prefetchInfiniteQuery = vi.fn().mockResolvedValue(undefined);
    const router = createAppRouter("/skills/overview", {
      queryClient: {
        prefetchQuery,
        prefetchInfiniteQuery,
      } as unknown as QueryClient,
    });

    await router.preloadRoute({ to: "/conversations/sessions" });

    const prefetchedKeys = [
      ...prefetchQuery.mock.calls,
      ...prefetchInfiniteQuery.mock.calls,
    ].map((call) => (call[0] as { queryKey: readonly unknown[] }).queryKey);
    expect(
      prefetchedKeys.some(
        (key) => key[0] === "conversations" && key[1] === "adapters",
      ),
    ).toBe(true);
    expect(
      prefetchedKeys.some(
        (key) => key[0] === "conversations" && key[1] === "sessions",
      ),
    ).toBe(true);
  });

  it("prefetches the usage dashboard and memory recent snapshot on preload", async () => {
    const prefetchQuery = vi.fn().mockResolvedValue(undefined);
    const router = createAppRouter("/skills/overview", {
      queryClient: { prefetchQuery } as unknown as QueryClient,
    });

    await router.preloadRoute({ to: "/conversations/usage" });
    await router.preloadRoute({ to: "/memory/recent" });

    const prefetchedKeys = prefetchQuery.mock.calls.map(
      (call) => (call[0] as { queryKey: readonly unknown[] }).queryKey,
    );
    expect(prefetchedKeys.some((key) => key[0] === "usage")).toBe(true);
    expect(
      prefetchedKeys.some((key) => key[0] === "memory" && key[1] === "recent"),
    ).toBe(true);
  });

  it("creates a router without context for callers that only need route resolution", () => {
    const router = createAppRouter();
    expect(Object.keys(router.routesByPath)).toContain(
      "/conversations/sessions",
    );
  });
});
