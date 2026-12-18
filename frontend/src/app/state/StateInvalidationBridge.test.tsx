/* @vitest-environment jsdom */
import { act, render, waitFor } from "@testing-library/react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import type { ReactNode } from "react";
import { describe, expect, it, vi, type Mock } from "vitest";
import { accountKeys } from "../query/accountQueries";
import { catalogKeys } from "../query/catalogQueries";
import { conversationKeys } from "../query/conversationQueries";
import { providerKeys } from "../query/providerQueries";
import { usageKeys } from "../query/usageQueries";
import { appSettingsKey } from "../../store/settings/settingsQueries";
import type { StateInvalidatedEvent } from "../../types/stateInvalidation";
import {
  StateInvalidationBridge,
  type StateInvalidatedSubscribe,
} from "./StateInvalidationBridge";

interface Harness {
  client: QueryClient;
  emit: (event: StateInvalidatedEvent) => Promise<void>;
  subscribe: Mock<StateInvalidatedSubscribe>;
  unlisten: Mock<() => void>;
}

function renderBridge(existing?: Harness): {
  view: ReturnType<typeof render>;
  harness: Harness;
} {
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
      <StateInvalidationBridge subscribe={subscribe} />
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
  const keys = {
    sessions: conversationKeys.sessions("session", "", 1, 100, null),
    usage: usageKeys.root(),
    adapters: conversationKeys.adapters("session"),
    adapterPackages: conversationKeys.adapterPackages(),
    accounts: accountKeys.list({ domain: "web" }),
    catalog: catalogKeys.sources(),
    settings: appSettingsKey as readonly unknown[],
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
    const { client, emit } = renderBridge().harness;
    const keys = seedCaches(client);

    await waitFor(() =>
      expect(client.getQueryState(keys.sessions)).toBeDefined(),
    );
    await emit({ domains: ["conversations"] });

    await waitFor(() => expect(invalidated(client, keys.sessions)).toBe(true));
    expect(invalidated(client, keys.usage)).toBe(true);
    expect(invalidated(client, keys.adapters)).toBe(false);
    expect(invalidated(client, keys.adapterPackages)).toBe(false);
    expect(invalidated(client, keys.accounts)).toBe(false);
    expect(invalidated(client, keys.catalog)).toBe(false);
    expect(invalidated(client, keys.settings)).toBe(false);
  });

  it("handles a multi-domain batch with exactly one invalidation per domain", async () => {
    const { client, emit } = renderBridge().harness;
    const keys = seedCaches(client);
    const invalidateSpy = vi.spyOn(client, "invalidateQueries");

    await emit({
      domains: ["conversations", "accounts", "settings"],
    });

    await waitFor(() => expect(invalidateSpy).toHaveBeenCalledTimes(3));
    await waitFor(() => expect(invalidated(client, keys.sessions)).toBe(true));
    expect(invalidated(client, keys.accounts)).toBe(true);
    expect(invalidated(client, keys.settings)).toBe(true);
    expect(invalidated(client, keys.adapters)).toBe(false);
    expect(invalidated(client, keys.catalog)).toBe(false);
  });

  it("invalidates adapters and adapterPackages on adapters event without touching catalog or sessions", async () => {
    const { client, emit } = renderBridge().harness;
    const keys = seedCaches(client);
    const invalidateSpy = vi.spyOn(client, "invalidateQueries");

    await emit({ domains: ["adapters"] });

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
    const { client, emit } = renderBridge().harness;
    const keys = seedCaches(client);
    const invalidateSpy = vi.spyOn(client, "invalidateQueries");

    await emit({ domains: ["providers"] });

    await waitFor(() => expect(invalidateSpy).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(invalidated(client, keys.providers)).toBe(true));
    expect(invalidated(client, keys.sessions)).toBe(false);
    expect(invalidated(client, keys.accounts)).toBe(false);
    expect(invalidated(client, keys.catalog)).toBe(false);
    expect(invalidated(client, keys.settings)).toBe(false);
  });

  it("invalidates only the skills/catalog cache for a skills event", async () => {
    const { client, emit } = renderBridge().harness;
    const keys = seedCaches(client);
    const invalidateSpy = vi.spyOn(client, "invalidateQueries");

    await emit({ domains: ["skills"] });

    await waitFor(() => expect(invalidateSpy).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(invalidated(client, keys.catalog)).toBe(true));
    expect(invalidated(client, keys.sessions)).toBe(false);
    expect(invalidated(client, keys.usage)).toBe(false);
    expect(invalidated(client, keys.adapters)).toBe(false);
    expect(invalidated(client, keys.adapterPackages)).toBe(false);
    expect(invalidated(client, keys.accounts)).toBe(false);
    expect(invalidated(client, keys.settings)).toBe(false);
    expect(invalidated(client, keys.providers)).toBe(false);
  });

  it("ignores unknown domains without crashing and keeps serving later events", async () => {
    const { client, emit } = renderBridge().harness;
    const keys = seedCaches(client);
    const invalidateSpy = vi.spyOn(client, "invalidateQueries");

    await expect(emit({ domains: ["future_domain"] })).resolves.toBeUndefined();
    expect(invalidateSpy).not.toHaveBeenCalled();

    await emit({ domains: ["accounts"] });
    await waitFor(() => expect(invalidated(client, keys.accounts)).toBe(true));
  });

  it("releases the subscription on unmount", async () => {
    const { view, harness } = renderBridge();
    await waitFor(() => expect(harness.subscribe).toHaveBeenCalledTimes(1));
    view.unmount();
    await waitFor(() => expect(harness.unlisten).toHaveBeenCalledTimes(1));
  });
});
