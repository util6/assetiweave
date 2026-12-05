/* @vitest-environment jsdom */
import { act, render, waitFor } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import type { ReactNode } from "react";
import { describe, expect, it, vi, type Mock } from "vitest";
import {
  QueryScopeContext,
  tenantKeys,
  type QueryScopeContextValue,
} from "../query/QueryScopeProvider";
import { accountKeys } from "../query/accountQueries";
import { catalogKeys } from "../query/catalogQueries";
import { conversationKeys } from "../query/conversationQueries";
import type { QueryScope } from "../query/catalogQueries";
import { providerKeys } from "../query/providerQueries";
import { usageKeys } from "../query/usageQueries";
import { appSettingsKey } from "../../store/settings/settingsQueries";
import type { StateInvalidatedEvent } from "../../types/stateInvalidation";
import {
  StateInvalidationBridge,
  type StateInvalidatedSubscribe,
} from "./StateInvalidationBridge";

function makeScopeValue(scope: QueryScope | null): QueryScopeContextValue {
  return {
    scope,
    activeTenant: null,
    tenants: [],
    loading: false,
    tenantBusy: false,
    error: null,
    switchActiveTenant: vi.fn(),
    createLocalTenant: vi.fn(),
    reloadTenants: vi.fn(async () => {}),
  } as unknown as QueryScopeContextValue;
}

interface Harness {
  client: QueryClient;
  emit: (event: StateInvalidatedEvent) => Promise<void>;
  subscribe: Mock<StateInvalidatedSubscribe>;
  unlisten: Mock<() => void>;
}

function renderBridge(
  scope: QueryScope | null,
  existing?: Harness,
): { view: ReturnType<typeof render>; harness: Harness } {
  const client = existing?.client ?? new QueryClient();
  const listeners: Array<(event: StateInvalidatedEvent) => void> = [];
  const unlisten = existing?.unlisten ?? vi.fn<() => void>();
  const subscribe: Mock<StateInvalidatedSubscribe> =
    existing?.subscribe ??
    vi.fn<StateInvalidatedSubscribe>(async (listener) => {
      listeners.push(listener);
      return unlisten;
    });

  const tree = (): ReactNode => (
    <QueryClientProvider client={client}>
      <QueryScopeContext.Provider value={makeScopeValue(scope)}>
        <StateInvalidationBridge subscribe={subscribe} />
      </QueryScopeContext.Provider>
    </QueryClientProvider>
  );

  const view = render(tree());
  const emit = async (event: StateInvalidatedEvent) => {
    await act(async () => {
      for (const listener of listeners) {
        listener(event);
      }
      await Promise.resolve();
    });
  };
  return { view, harness: { client, emit, subscribe, unlisten } };
}

function seedCaches(client: QueryClient): Record<string, readonly unknown[]> {
  const scope = { tenantId: "tenant-a", epoch: 3 };
  const keys = {
    sessions: conversationKeys.sessions(scope, "session", "", 1, 100, null),
    usage: usageKeys.root(scope),
    adapters: conversationKeys.adapters(scope, "session"),
    adapterPackages: conversationKeys.adapterPackages(scope),
    accounts: accountKeys.list(scope, { domain: "web" }),
    catalog: catalogKeys.sources(scope),
    settings: appSettingsKey as readonly unknown[],
    tenants: tenantKeys.list() as readonly unknown[],
    providers: providerKeys.root() as readonly unknown[],
  };
  for (const key of Object.values(keys)) {
    client.setQueryData(key as unknown[], []);
  }
  return keys;
}

function invalidated(client: QueryClient, key: readonly unknown[]): boolean {
  return client.getQueryState(key)?.isInvalidated === true;
}

describe("StateInvalidationBridge", () => {
  it("invalidates only conversation caches for a conversations event", async () => {
    const { client, emit } = renderBridge({ tenantId: "tenant-a", epoch: 3 })
      .harness;
    const keys = seedCaches(client);

    await waitFor(() =>
      expect(client.getQueryState(keys.sessions)).toBeDefined(),
    );
    await emit({ tenantId: "tenant-a", domains: ["conversations"] });

    await waitFor(() => expect(invalidated(client, keys.sessions)).toBe(true));
    expect(invalidated(client, keys.usage)).toBe(true);
    expect(invalidated(client, keys.adapters)).toBe(false);
    expect(invalidated(client, keys.adapterPackages)).toBe(false);
    expect(invalidated(client, keys.accounts)).toBe(false);
    expect(invalidated(client, keys.catalog)).toBe(false);
    expect(invalidated(client, keys.settings)).toBe(false);
    expect(invalidated(client, keys.tenants)).toBe(false);
  });

  it("drops events for a tenant that is not active", async () => {
    const { client, emit } = renderBridge({ tenantId: "tenant-a", epoch: 3 })
      .harness;
    const keys = seedCaches(client);
    const invalidateSpy = vi.spyOn(client, "invalidateQueries");

    await emit({ tenantId: "tenant-b", domains: ["conversations"] });

    expect(invalidateSpy).not.toHaveBeenCalled();
    expect(invalidated(client, keys.sessions)).toBe(false);
    expect(invalidated(client, keys.settings)).toBe(false);
  });

  it("handles a multi-domain batch with exactly one invalidation per domain", async () => {
    const { client, emit } = renderBridge({ tenantId: "tenant-a", epoch: 3 })
      .harness;
    const keys = seedCaches(client);
    const invalidateSpy = vi.spyOn(client, "invalidateQueries");

    await emit({
      tenantId: "tenant-a",
      domains: ["conversations", "accounts", "settings"],
    });

    await waitFor(() => expect(invalidateSpy).toHaveBeenCalledTimes(3));
    await waitFor(() => expect(invalidated(client, keys.sessions)).toBe(true));
    expect(invalidated(client, keys.accounts)).toBe(true);
    expect(invalidated(client, keys.settings)).toBe(true);
    expect(invalidated(client, keys.adapters)).toBe(false);
    expect(invalidated(client, keys.catalog)).toBe(false);
    expect(invalidated(client, keys.tenants)).toBe(false);
  });

  it("invalidates adapters and adapterPackages on adapters event without touching catalog or sessions", async () => {
    const { client, emit } = renderBridge({ tenantId: "tenant-a", epoch: 3 })
      .harness;
    const keys = seedCaches(client);
    const invalidateSpy = vi.spyOn(client, "invalidateQueries");

    await emit({ tenantId: "tenant-a", domains: ["adapters"] });

    await waitFor(() => expect(invalidateSpy).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(invalidated(client, keys.adapters)).toBe(true));
    expect(invalidated(client, keys.adapterPackages)).toBe(true);
    expect(invalidated(client, keys.sessions)).toBe(false);
    expect(invalidated(client, keys.usage)).toBe(false);
    expect(invalidated(client, keys.catalog)).toBe(false);
    expect(invalidated(client, keys.accounts)).toBe(false);
    expect(invalidated(client, keys.settings)).toBe(false);
  });

  it("invalidates only the providers cache for a providers event", async () => {
    const { client, emit } = renderBridge({ tenantId: "tenant-a", epoch: 3 })
      .harness;
    const keys = seedCaches(client);
    const invalidateSpy = vi.spyOn(client, "invalidateQueries");

    await emit({ tenantId: "tenant-a", domains: ["providers"] });

    await waitFor(() => expect(invalidateSpy).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(invalidated(client, keys.providers)).toBe(true));
    expect(invalidated(client, keys.sessions)).toBe(false);
    expect(invalidated(client, keys.accounts)).toBe(false);
    expect(invalidated(client, keys.catalog)).toBe(false);
    expect(invalidated(client, keys.settings)).toBe(false);
    expect(invalidated(client, keys.tenants)).toBe(false);
  });

  it("ignores unknown domains without crashing and keeps serving later events", async () => {
    const { client, emit } = renderBridge({ tenantId: "tenant-a", epoch: 3 })
      .harness;
    const keys = seedCaches(client);
    const invalidateSpy = vi.spyOn(client, "invalidateQueries");

    await expect(
      emit({ tenantId: "tenant-a", domains: ["future_domain"] }),
    ).resolves.toBeUndefined();
    expect(invalidateSpy).not.toHaveBeenCalled();

    await emit({ tenantId: "tenant-a", domains: ["accounts"] });
    await waitFor(() => expect(invalidated(client, keys.accounts)).toBe(true));
  });

  it("subscribes once and re-reads the active tenant after a switch", async () => {
    const first = renderBridge({ tenantId: "tenant-a", epoch: 3 });
    const { client, subscribe, emit } = first.harness;
    const keys = seedCaches(client);

    first.view.rerender(
      <QueryClientProvider client={client}>
        <QueryScopeContext.Provider
          value={makeScopeValue({ tenantId: "tenant-b", epoch: 4 })}
        >
          <StateInvalidationBridge subscribe={subscribe} />
        </QueryScopeContext.Provider>
      </QueryClientProvider>,
    );

    expect(subscribe).toHaveBeenCalledTimes(1);

    // 事件按当前活跃租户判定：旧租户的迟到事件必须被丢弃。
    await emit({ tenantId: "tenant-a", domains: ["conversations"] });
    expect(invalidated(client, keys.sessions)).toBe(false);

    const scopeB = { tenantId: "tenant-b", epoch: 4 };
    const sessionsB = conversationKeys.sessions(
      scopeB,
      "session",
      "",
      1,
      100,
      null,
    );
    client.setQueryData(sessionsB, []);
    await emit({ tenantId: "tenant-b", domains: ["conversations"] });
    await waitFor(() => expect(invalidated(client, sessionsB)).toBe(true));
  });

  it("releases the subscription on unmount", async () => {
    const { view, harness } = renderBridge({ tenantId: "tenant-a", epoch: 3 });
    await waitFor(() => expect(harness.subscribe).toHaveBeenCalledTimes(1));
    view.unmount();
    await waitFor(() => expect(harness.unlisten).toHaveBeenCalledTimes(1));
  });
});
