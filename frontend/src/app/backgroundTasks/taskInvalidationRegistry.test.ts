import { QueryClient } from "@tanstack/react-query";
import { describe, expect, it, vi } from "vitest";
import { accountKeys } from "../query/accountQueries";
import {
  brandIconRegistryKey,
  iconRegistrySettingsKey,
} from "../query/brandIconQueries";
import { catalogKeys } from "../query/catalogQueries";
import { conversationKeys } from "../query/conversationQueries";
import { memoryKeys } from "../query/memoryQueries";
import { providerKeys } from "../query/providerQueries";
import { usageKeys } from "../query/usageQueries";
import type { TaskView } from "../../types/taskCenter";
import { taskInvalidationRegistry } from "./taskInvalidationRegistry";

function makeTask(overrides: Partial<TaskView> = {}): TaskView {
  return {
    id: "task-1",
    kind: "WebAccountSync",
    category: "accounts/sync",
    title: "Sync web account",
    tenant_id: "default",
    state: "succeeded",
    outcome: "success",
    stages: [],
    metrics: [],
    failures: [],
    capabilities: {
      cancellable: false,
      retryable: false,
      clearable: true,
    },
    revision: 1,
    change_class: "structural",
    ...overrides,
  };
}

describe("taskInvalidationRegistry account & web sync invalidation", () => {
  it("invalidates account caches for a future account/web_* category without registering it", async () => {
    const queryClient = new QueryClient();
    const scope = { tenantId: "default", epoch: 1 };
    queryClient.setQueryData(accountKeys.list(scope, { domain: "web" }), []);

    await taskInvalidationRegistry.trigger(
      makeTask({
        kind: "WebAccountFutureThing",
        category: "account/web_future_thing",
      }),
      queryClient,
    );

    expect(
      queryClient.getQueryState(accountKeys.list(scope, { domain: "web" }))
        ?.isInvalidated,
    ).toBe(true);
  });

  it("keeps invalidating accounts for legacy web-sync aliases", async () => {
    const queryClient = new QueryClient();
    const scope = { tenantId: "default", epoch: 1 };
    queryClient.setQueryData(accountKeys.list(scope, { domain: "web" }), []);

    await taskInvalidationRegistry.trigger(
      makeTask({ kind: "websync", category: null }),
      queryClient,
    );

    expect(
      queryClient.getQueryState(accountKeys.list(scope, { domain: "web" }))
        ?.isInvalidated,
    ).toBe(true);
  });

  it("invalidates account queries and web record queries on terminal account/web-sync tasks without touching local session queries", async () => {
    const queryClient = new QueryClient();
    const invalidateSpy = vi.spyOn(queryClient, "invalidateQueries");
    const scope = { tenantId: "default", epoch: 1 };

    queryClient.setQueryData(accountKeys.list(scope, { domain: "web" }), []);
    queryClient.setQueryData(
      conversationKeys.sessions(scope, "web", "", 1, 100, "src-1"),
      [],
    );
    queryClient.setQueryData(
      conversationKeys.sessions(scope, "session", "", 1, 100, null),
      [],
    );

    await taskInvalidationRegistry.trigger(makeTask(), queryClient);

    expect(invalidateSpy).toHaveBeenCalledTimes(1);
    const webAccountsState = queryClient.getQueryState(
      accountKeys.list(scope, { domain: "web" }),
    );
    const webSessionsState = queryClient.getQueryState(
      conversationKeys.sessions(scope, "web", "", 1, 100, "src-1"),
    );
    const localSessionsState = queryClient.getQueryState(
      conversationKeys.sessions(scope, "session", "", 1, 100, null),
    );

    expect(webAccountsState?.isInvalidated).toBe(true);
    expect(webSessionsState?.isInvalidated).toBe(true);
    expect(localSessionsState?.isInvalidated).toBe(false);
  });

  it("scopes invalidation to the task tenant_id when provided", async () => {
    const queryClient = new QueryClient();
    const scopeA = { tenantId: "tenant-a", epoch: 1 };
    const scopeB = { tenantId: "tenant-b", epoch: 1 };

    queryClient.setQueryData(accountKeys.list(scopeA, { domain: "web" }), []);
    queryClient.setQueryData(accountKeys.list(scopeB, { domain: "web" }), []);

    await taskInvalidationRegistry.trigger(
      makeTask({
        tenant_id: "tenant-a",
        kind: "ConversationSync",
        category: "conversation/sync",
      }),
      queryClient,
    );

    expect(
      queryClient.getQueryState(accountKeys.list(scopeA, { domain: "web" }))
        ?.isInvalidated,
    ).toBe(true);
    expect(
      queryClient.getQueryState(accountKeys.list(scopeB, { domain: "web" }))
        ?.isInvalidated,
    ).toBe(false);
  });

  it("invalidates local session catalog, usage and accounts for ConversationSync without touching catalog caches", async () => {
    const queryClient = new QueryClient();
    const scope = { tenantId: "default", epoch: 1 };

    queryClient.setQueryData(
      conversationKeys.sessions(scope, "session", "", 1, 100, null),
      [],
    );
    queryClient.setQueryData(
      conversationKeys.detail(scope, "session", "session-1"),
      {},
    );
    queryClient.setQueryData(usageKeys.dashboard(scope, {}), {});
    queryClient.setQueryData(accountKeys.list(scope, { domain: "web" }), []);
    queryClient.setQueryData(catalogKeys.assets(scope, "skill"), []);

    await taskInvalidationRegistry.trigger(
      makeTask({ kind: "ConversationSync", category: "conversation/sync" }),
      queryClient,
    );

    expect(
      queryClient.getQueryState(
        conversationKeys.sessions(scope, "session", "", 1, 100, null),
      )?.isInvalidated,
    ).toBe(true);
    expect(
      queryClient.getQueryState(
        conversationKeys.detail(scope, "session", "session-1"),
      )?.isInvalidated,
    ).toBe(true);
    expect(
      queryClient.getQueryState(usageKeys.dashboard(scope, {}))?.isInvalidated,
    ).toBe(true);
    expect(
      queryClient.getQueryState(accountKeys.list(scope, { domain: "web" }))
        ?.isInvalidated,
    ).toBe(true);
    expect(
      queryClient.getQueryState(catalogKeys.assets(scope, "skill"))
        ?.isInvalidated,
    ).toBe(false);
  });
});

describe("taskInvalidationRegistry memory & pricing invalidation", () => {
  it("refreshes memory snapshot and project state but keeps the active recall session", async () => {
    const queryClient = new QueryClient();
    const scope = { tenantId: "default", epoch: 1 };

    queryClient.setQueryData(
      memoryKeys.recent(scope, { window: "48h", all: false }),
      {},
    );
    queryClient.setQueryData(memoryKeys.projectState(scope, "assetiweave"), {});
    queryClient.setQueryData(memoryKeys.recallSession(scope, "recall-1"), {});
    queryClient.setQueryData(
      conversationKeys.sessions(scope, "session", "", 1, 100, null),
      [],
    );

    await taskInvalidationRegistry.trigger(
      makeTask({ kind: "Memory", category: "memory/pipeline" }),
      queryClient,
    );

    expect(
      queryClient.getQueryState(
        memoryKeys.recent(scope, { window: "48h", all: false }),
      )?.isInvalidated,
    ).toBe(true);
    expect(
      queryClient.getQueryState(memoryKeys.projectState(scope, "assetiweave"))
        ?.isInvalidated,
    ).toBe(true);
    expect(
      queryClient.getQueryState(memoryKeys.recallSession(scope, "recall-1"))
        ?.isInvalidated,
    ).toBe(false);
    expect(
      queryClient.getQueryState(
        conversationKeys.sessions(scope, "session", "", 1, 100, null),
      )?.isInvalidated,
    ).toBe(false);
  });

  it("keeps memory invalidation scoped to the task tenant", async () => {
    const queryClient = new QueryClient();
    const scopeA = { tenantId: "tenant-a", epoch: 1 };
    const scopeB = { tenantId: "tenant-b", epoch: 1 };

    queryClient.setQueryData(
      memoryKeys.recent(scopeA, { window: "48h", all: false }),
      {},
    );
    queryClient.setQueryData(
      memoryKeys.recent(scopeB, { window: "48h", all: false }),
      {},
    );

    await taskInvalidationRegistry.trigger(
      makeTask({ tenant_id: "tenant-a", kind: "Memory" }),
      queryClient,
    );

    expect(
      queryClient.getQueryState(
        memoryKeys.recent(scopeA, { window: "48h", all: false }),
      )?.isInvalidated,
    ).toBe(true);
    expect(
      queryClient.getQueryState(
        memoryKeys.recent(scopeB, { window: "48h", all: false }),
      )?.isInvalidated,
    ).toBe(false);
  });

  it("invalidates only the usage dashboard after a pricing sync", async () => {
    const queryClient = new QueryClient();
    const scope = { tenantId: "default", epoch: 1 };

    queryClient.setQueryData(usageKeys.dashboard(scope, {}), {});
    queryClient.setQueryData(accountKeys.list(scope, { domain: "web" }), []);
    queryClient.setQueryData(
      memoryKeys.recent(scope, { window: "48h", all: false }),
      {},
    );

    await taskInvalidationRegistry.trigger(
      makeTask({ kind: "ModelPricingSync", category: "pricing/sync" }),
      queryClient,
    );

    expect(
      queryClient.getQueryState(usageKeys.dashboard(scope, {}))?.isInvalidated,
    ).toBe(true);
    expect(
      queryClient.getQueryState(accountKeys.list(scope, { domain: "web" }))
        ?.isInvalidated,
    ).toBe(false);
    expect(
      queryClient.getQueryState(
        memoryKeys.recent(scope, { window: "48h", all: false }),
      )?.isInvalidated,
    ).toBe(false);
  });

  it("invalidates global provider caches when a provider ops task finishes", async () => {
    const queryClient = new QueryClient();
    const scope = { tenantId: "default", epoch: 1 };

    queryClient.setQueryData(providerKeys.statuses(), []);
    queryClient.setQueryData(providerKeys.instances(), []);
    queryClient.setQueryData(providerKeys.runtimes(), []);
    queryClient.setQueryData(usageKeys.dashboard(scope, {}), {});

    await taskInvalidationRegistry.trigger(
      makeTask({ kind: "ProviderOps", category: "provider/ops" }),
      queryClient,
    );

    expect(
      queryClient.getQueryState(providerKeys.statuses())?.isInvalidated,
    ).toBe(true);
    expect(
      queryClient.getQueryState(providerKeys.instances())?.isInvalidated,
    ).toBe(true);
    expect(
      queryClient.getQueryState(providerKeys.runtimes())?.isInvalidated,
    ).toBe(true);
    expect(
      queryClient.getQueryState(usageKeys.dashboard(scope, {}))?.isInvalidated,
    ).toBe(false);
  });

  it("invalidates icon center registry and settings summary when BrandIconSync terminates", async () => {
    const queryClient = new QueryClient();
    const scope = { tenantId: "default", epoch: 1 };

    queryClient.setQueryData(brandIconRegistryKey, {
      tenantId: "default",
      icons: [],
    });
    queryClient.setQueryData(iconRegistrySettingsKey, {
      source: "",
      origin: "default",
    });
    queryClient.setQueryData(usageKeys.dashboard(scope, {}), {});

    await taskInvalidationRegistry.trigger(
      makeTask({ kind: "BrandIconSync", category: "system/brand_icons" }),
      queryClient,
    );

    expect(queryClient.getQueryState(brandIconRegistryKey)?.isInvalidated).toBe(
      true,
    );
    expect(
      queryClient.getQueryState(iconRegistrySettingsKey)?.isInvalidated,
    ).toBe(true);
    expect(
      queryClient.getQueryState(usageKeys.dashboard(scope, {}))?.isInvalidated,
    ).toBe(false);
  });
});
