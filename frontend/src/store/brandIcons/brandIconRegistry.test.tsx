/* @vitest-environment jsdom */

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { render, renderHook, waitFor } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type {
  BrandIconEntry,
  BrandIconRegistryView,
} from "../../types/brandIcons";
import {
  BRAND_ICON_SNAPSHOT_KEY,
  BRAND_ICON_SNAPSHOT_VERSION,
} from "./brandIconSnapshot";

const mockListBrandIcons = vi.hoisted(() =>
  vi.fn<() => Promise<BrandIconRegistryView>>(),
);
const mockSetBrandIconOverride = vi.hoisted(() => vi.fn());
const mockResetBrandIconOverride = vi.hoisted(() => vi.fn());

vi.mock("../../services/brandIcons", () => ({
  listBrandIcons: mockListBrandIcons,
  setBrandIconOverride: mockSetBrandIconOverride,
  resetBrandIconOverride: mockResetBrandIconOverride,
}));

function remoteEntry(overrides: Partial<BrandIconEntry> = {}): BrandIconEntry {
  return {
    accentColor: "#0ea5e9",
    aliases: ["goose-acp"],
    brandKey: "goose",
    contentHash: "hash-1",
    customized: false,
    displayName: "Goose",
    legacyIcon: "G",
    source: "remote",
    sourceUrl: "https://cdn.example.com/goose.svg",
    svgContent:
      '<svg viewBox="0 0 24 24"><circle cx="12" cy="12" r="8"/></svg>',
    updatedAt: "2026-01-01T00:00:00Z",
    ...overrides,
  };
}

async function loadIconCenter() {
  vi.resetModules();
  const store = await import("./brandIconStore");
  const { BrandIconRegistrySync } = await import("./BrandIconRegistrySync");
  const queries = await import("../../app/query/brandIconQueries");
  const { useBrandIconRegistry } =
    await import("../../hooks/useBrandIconRegistry");
  return { BrandIconRegistrySync, queries, store, useBrandIconRegistry };
}

function createTestQueryClient() {
  return new QueryClient({
    defaultOptions: { queries: { retry: false }, mutations: { retry: false } },
  });
}

function createWrapper(client: QueryClient) {
  return function Wrapper({ children }: { children: ReactNode }) {
    return (
      <QueryClientProvider client={client}>{children}</QueryClientProvider>
    );
  };
}

function createMemoryStorage(): Storage {
  const store = new Map<string, string>();
  return {
    get length() {
      return store.size;
    },
    clear() {
      store.clear();
    },
    getItem(key: string) {
      return store.get(key) ?? null;
    },
    key(index: number) {
      return [...store.keys()][index] ?? null;
    },
    removeItem(key: string) {
      store.delete(key);
    },
    setItem(key: string, value: string) {
      store.set(key, String(value));
    },
  };
}

beforeEach(() => {
  vi.stubGlobal("localStorage", createMemoryStorage());
  mockListBrandIcons.mockReset();
  mockSetBrandIconOverride.mockReset();
  mockResetBrandIconOverride.mockReset();
});

afterEach(() => {
  vi.unstubAllGlobals();
  vi.resetModules();
});

describe("图标中心两级零闪烁缓存", () => {
  it("无快照时首帧同步回退内置静态种子", async () => {
    const { store, useBrandIconRegistry } = await loadIconCenter();

    const { result } = renderHook(() => useBrandIconRegistry());

    const entry = result.current.resolve("claude-code");
    expect(entry?.brandKey).toBe("claude");
    expect(entry?.source).toBe("builtin");
    expect(entry?.svgContent).toContain("M4.709 15.955");
    expect(store.resolveBrandIcon("CLAUDE_CODE")?.brandKey).toBe("claude");
    expect(store.resolveBrandIcon("mystery-app")).toBeNull();
  });

  it("首帧同步命中带版本号的 localStorage 快照", async () => {
    localStorage.setItem(
      BRAND_ICON_SNAPSHOT_KEY,
      JSON.stringify({
        icons: [remoteEntry({ customized: true, source: "user" })],
        version: BRAND_ICON_SNAPSHOT_VERSION,
      }),
    );

    const { store } = await loadIconCenter();

    expect(store.resolveBrandIcon("goose")?.displayName).toBe("Goose");
    expect(store.resolveBrandIcon("goose-acp")?.source).toBe("user");
    // 快照是增量加速器：未覆盖的内置品牌依然必须可用
    expect(store.resolveBrandIcon("claude")?.brandKey).toBe("claude");
  });

  it("版本号不匹配或内容损坏的快照被静默丢弃", async () => {
    localStorage.setItem(
      BRAND_ICON_SNAPSHOT_KEY,
      JSON.stringify({ icons: [remoteEntry()], version: 999 }),
    );
    expect((await loadIconCenter()).store.resolveBrandIcon("goose")).toBeNull();

    localStorage.setItem(BRAND_ICON_SNAPSHOT_KEY, "{not json");
    expect(
      (await loadIconCenter()).store.resolveBrandIcon("claude")?.brandKey,
    ).toBe("claude");
  });

  it("后台单次拉取成功后刷新快照并发布内存态", async () => {
    const { BrandIconRegistrySync, store } = await loadIconCenter();
    const view: BrandIconRegistryView = {
      icons: [remoteEntry(), remoteEntry({ aliases: [], brandKey: "cline" })],
      tenantId: "tenant-a",
    };
    mockListBrandIcons.mockResolvedValue(view);
    const client = createTestQueryClient();

    render(
      <QueryClientProvider client={client}>
        <BrandIconRegistrySync />
      </QueryClientProvider>,
    );

    await waitFor(() =>
      expect(store.resolveBrandIcon("goose")?.source).toBe("remote"),
    );
    expect(mockListBrandIcons).toHaveBeenCalledTimes(1);
    expect(store.getBrandIconRegistrySnapshot().tenantId).toBe("tenant-a");
    expect(store.resolveBrandIcon("cline")?.brandKey).toBe("cline");

    const stored = JSON.parse(
      localStorage.getItem(BRAND_ICON_SNAPSHOT_KEY) ?? "null",
    ) as { icons: BrandIconEntry[]; version: number } | null;
    expect(stored?.version).toBe(BRAND_ICON_SNAPSHOT_VERSION);
    expect(stored?.icons.map((icon) => icon.brandKey)).toEqual([
      "goose",
      "cline",
    ]);
  });

  it("useBrandIconRegistry 在没有任何 Provider 时也能同步读取", async () => {
    const { useBrandIconRegistry } = await loadIconCenter();

    const { result } = renderHook(() => useBrandIconRegistry());

    expect(result.current.icons.length).toBeGreaterThan(0);
    expect(result.current.resolve("kiro")?.brandKey).toBe("kiro");
  });

  it("写覆盖成功后立即同步内存态与快照", async () => {
    const { queries, store } = await loadIconCenter();
    const view: BrandIconRegistryView = {
      icons: [remoteEntry({ customized: true, source: "user" })],
      tenantId: "tenant-a",
    };
    mockSetBrandIconOverride.mockResolvedValue(view);
    const client = createTestQueryClient();

    const { result } = renderHook(() => queries.useSetBrandIconOverride(), {
      wrapper: createWrapper(client),
    });

    await result.current.mutateAsync({
      accentColor: "#0ea5e9",
      brandKey: "goose",
    });

    expect(store.resolveBrandIcon("goose")?.source).toBe("user");
    expect(
      JSON.parse(localStorage.getItem(BRAND_ICON_SNAPSHOT_KEY) ?? "{}").icons,
    ).toHaveLength(1);
  });
});

describe("图标中心接入既有 settings 状态域", () => {
  it("把图标中心查询键登记进 settings 域前缀集合", async () => {
    vi.resetModules();
    const { brandIconRegistryKey } =
      await import("../../app/query/brandIconQueries");
    const { STATE_DOMAIN_PREFIXES, stateDomainOfQueryKey } =
      await import("../../app/query/stateDomains");
    const scope = { epoch: 3, tenantId: "tenant-a" };

    expect(STATE_DOMAIN_PREFIXES.settings(scope).prefixes).toContainEqual(
      brandIconRegistryKey,
    );
    expect(stateDomainOfQueryKey(brandIconRegistryKey)).toBe("settings");
    expect(stateDomainOfQueryKey(["brand-icon-registry-other"])).toBeNull();
  });

  it("收到 state-invalidated(settings) 时精准失效图标中心而不波及会话缓存", async () => {
    vi.resetModules();
    const { brandIconRegistryKey } =
      await import("../../app/query/brandIconQueries");
    const { conversationKeys } =
      await import("../../app/query/conversationQueries");
    const { QueryScopeContext } =
      await import("../../app/query/QueryScopeProvider");
    const { StateInvalidationBridge } =
      await import("../../app/state/StateInvalidationBridge");
    const { accountKeys } = await import("../../app/query/accountQueries");

    const client = createTestQueryClient();
    const scope = { epoch: 3, tenantId: "tenant-a" };
    const sessionsKey = conversationKeys.sessions(
      scope,
      "session",
      "",
      1,
      100,
      null,
    );
    const accountsKey = accountKeys.list(scope, { domain: "web" });
    client.setQueryData(brandIconRegistryKey, {
      icons: [],
      tenantId: "tenant-a",
    });
    client.setQueryData(sessionsKey, []);
    client.setQueryData(accountsKey, []);

    const listeners: Array<
      (event: { domains: string[]; tenantId: string }) => void
    > = [];
    render(
      <QueryClientProvider client={client}>
        <QueryScopeContext.Provider
          value={
            { scope } as unknown as React.ContextType<typeof QueryScopeContext>
          }
        >
          <StateInvalidationBridge
            subscribe={async (listener) => {
              listeners.push(listener as never);
              return () => undefined;
            }}
          />
        </QueryScopeContext.Provider>
      </QueryClientProvider>,
    );

    await waitFor(() => expect(listeners).toHaveLength(1));
    const invalidateSpy = vi.spyOn(client, "invalidateQueries");
    listeners[0]({ domains: ["settings"], tenantId: "tenant-a" });

    await waitFor(() =>
      expect(client.getQueryState(brandIconRegistryKey)?.isInvalidated).toBe(
        true,
      ),
    );
    expect(invalidateSpy).toHaveBeenCalledTimes(1);
    expect(client.getQueryState(sessionsKey)?.isInvalidated).toBe(false);
    expect(client.getQueryState(accountsKey)?.isInvalidated).toBe(false);
  });
});
