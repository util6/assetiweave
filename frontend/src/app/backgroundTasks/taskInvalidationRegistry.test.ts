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
    queryClient.setQueryData(accountKeys.list({ domain: "web" }), []);

    await taskInvalidationRegistry.trigger(
      makeTask({
        kind: "WebAccountFutureThing",
        category: "account/web_future_thing",
      }),
      queryClient,
    );

    expect(
      queryClient.getQueryState(accountKeys.list({ domain: "web" }))
        ?.isInvalidated,
    ).toBe(true);
  });

  it("keeps invalidating accounts for legacy web-sync aliases", async () => {
    const queryClient = new QueryClient();
    queryClient.setQueryData(accountKeys.list({ domain: "web" }), []);

    await taskInvalidationRegistry.trigger(
      makeTask({ kind: "websync", category: null }),
      queryClient,
    );

    expect(
      queryClient.getQueryState(accountKeys.list({ domain: "web" }))
        ?.isInvalidated,
    ).toBe(true);
  });

  it("invalidates account queries and web record queries on terminal account/web-sync tasks without touching local session queries", async () => {
    const queryClient = new QueryClient();
    const invalidateSpy = vi.spyOn(queryClient, "invalidateQueries");

    queryClient.setQueryData(accountKeys.list({ domain: "web" }), []);
    queryClient.setQueryData(
      conversationKeys.sessions("web", "", 1, 100, "src-1"),
      [],
    );
    queryClient.setQueryData(
      conversationKeys.sessions("session", "", 1, 100, null),
      [],
    );

    await taskInvalidationRegistry.trigger(makeTask(), queryClient);

    expect(invalidateSpy).toHaveBeenCalledTimes(1);
    const webAccountsState = queryClient.getQueryState(
      accountKeys.list({ domain: "web" }),
    );
    const webSessionsState = queryClient.getQueryState(
      conversationKeys.sessions("web", "", 1, 100, "src-1"),
    );
    const localSessionsState = queryClient.getQueryState(
      conversationKeys.sessions("session", "", 1, 100, null),
    );

    expect(webAccountsState?.isInvalidated).toBe(true);
    expect(webSessionsState?.isInvalidated).toBe(true);
    expect(localSessionsState?.isInvalidated).toBe(false);
  });

  it("invalidates local session catalog, usage and accounts for ConversationSync without touching catalog caches", async () => {
    const queryClient = new QueryClient();

    queryClient.setQueryData(
      conversationKeys.sessions("session", "", 1, 100, null),
      [],
    );
    queryClient.setQueryData(
      conversationKeys.detail("session", "session-1"),
      {},
    );
    queryClient.setQueryData(conversationKeys.skillInvocationStats(), {});
    queryClient.setQueryData(usageKeys.dashboard({}), {});
    queryClient.setQueryData(accountKeys.list({ domain: "web" }), []);
    queryClient.setQueryData(catalogKeys.assets("skill"), []);

    await taskInvalidationRegistry.trigger(
      makeTask({ kind: "ConversationSync", category: "conversation/sync" }),
      queryClient,
    );

    expect(
      queryClient.getQueryState(
        conversationKeys.sessions("session", "", 1, 100, null),
      )?.isInvalidated,
    ).toBe(true);
    expect(
      queryClient.getQueryState(
        conversationKeys.detail("session", "session-1"),
      )?.isInvalidated,
    ).toBe(true);
    expect(
      queryClient.getQueryState(conversationKeys.skillInvocationStats())
        ?.isInvalidated,
    ).toBe(true);
    expect(
      queryClient.getQueryState(usageKeys.dashboard({}))?.isInvalidated,
    ).toBe(true);
    expect(
      queryClient.getQueryState(accountKeys.list({ domain: "web" }))
        ?.isInvalidated,
    ).toBe(true);
    expect(
      queryClient.getQueryState(catalogKeys.assets("skill"))?.isInvalidated,
    ).toBe(false);
  });

  it("invalidates skill invocation caches for conversation/skill_backfill tasks", async () => {
    const queryClient = new QueryClient();
    queryClient.setQueryData(conversationKeys.skillInvocationStats(), {});
    queryClient.setQueryData(
      conversationKeys.skillInvocationOverview("", "all"),
      {},
    );
    queryClient.setQueryData(
      conversationKeys.detail("session", "session-1"),
      {},
    );

    await taskInvalidationRegistry.trigger(
      makeTask({
        kind: "ConversationDataMaintenance",
        category: "conversation/skill_backfill",
      }),
      queryClient,
    );

    expect(
      queryClient.getQueryState(conversationKeys.skillInvocationStats())
        ?.isInvalidated,
    ).toBe(true);
    expect(
      queryClient.getQueryState(
        conversationKeys.skillInvocationOverview("", "all"),
      )?.isInvalidated,
    ).toBe(true);
    expect(
      queryClient.getQueryState(
        conversationKeys.detail("session", "session-1"),
      )?.isInvalidated,
    ).toBe(true);
  });
});

describe("taskInvalidationRegistry memory & pricing invalidation", () => {
  it("refreshes memory snapshot and project state but keeps the active recall session", async () => {
    const queryClient = new QueryClient();

    queryClient.setQueryData(
      memoryKeys.recent({ window: "48h", all: false }),
      {},
    );
    queryClient.setQueryData(memoryKeys.projectState("assetiweave"), {});
    queryClient.setQueryData(memoryKeys.recallSession("recall-1"), {});
    queryClient.setQueryData(
      conversationKeys.sessions("session", "", 1, 100, null),
      [],
    );

    await taskInvalidationRegistry.trigger(
      makeTask({ kind: "Memory", category: "memory/pipeline" }),
      queryClient,
    );

    expect(
      queryClient.getQueryState(
        memoryKeys.recent({ window: "48h", all: false }),
      )?.isInvalidated,
    ).toBe(true);
    expect(
      queryClient.getQueryState(memoryKeys.projectState("assetiweave"))
        ?.isInvalidated,
    ).toBe(true);
    expect(
      queryClient.getQueryState(memoryKeys.recallSession("recall-1"))
        ?.isInvalidated,
    ).toBe(false);
    expect(
      queryClient.getQueryState(
        conversationKeys.sessions("session", "", 1, 100, null),
      )?.isInvalidated,
    ).toBe(false);
  });

  it("invalidates only the usage dashboard after a pricing sync", async () => {
    const queryClient = new QueryClient();

    queryClient.setQueryData(usageKeys.dashboard({}), {});
    queryClient.setQueryData(accountKeys.list({ domain: "web" }), []);
    queryClient.setQueryData(
      memoryKeys.recent({ window: "48h", all: false }),
      {},
    );

    await taskInvalidationRegistry.trigger(
      makeTask({ kind: "ModelPricingSync", category: "pricing/sync" }),
      queryClient,
    );

    expect(
      queryClient.getQueryState(usageKeys.dashboard({}))?.isInvalidated,
    ).toBe(true);
    expect(
      queryClient.getQueryState(accountKeys.list({ domain: "web" }))
        ?.isInvalidated,
    ).toBe(false);
    expect(
      queryClient.getQueryState(
        memoryKeys.recent({ window: "48h", all: false }),
      )?.isInvalidated,
    ).toBe(false);
  });

  it("invalidates global provider caches when a provider ops task finishes", async () => {
    const queryClient = new QueryClient();

    queryClient.setQueryData(providerKeys.statuses(), []);
    queryClient.setQueryData(providerKeys.instances(), []);
    queryClient.setQueryData(providerKeys.runtimes(), []);
    queryClient.setQueryData(usageKeys.dashboard({}), {});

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
      queryClient.getQueryState(usageKeys.dashboard({}))?.isInvalidated,
    ).toBe(false);
  });

  it("invalidates icon center registry and settings summary when BrandIconSync terminates", async () => {
    const queryClient = new QueryClient();

    queryClient.setQueryData(brandIconRegistryKey, {
      icons: [],
    });
    queryClient.setQueryData(iconRegistrySettingsKey, {
      source: "",
      origin: "default",
    });
    queryClient.setQueryData(usageKeys.dashboard({}), {});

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
      queryClient.getQueryState(usageKeys.dashboard({}))?.isInvalidated,
    ).toBe(false);
  });
});
