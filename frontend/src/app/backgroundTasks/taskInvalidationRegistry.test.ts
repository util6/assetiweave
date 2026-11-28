import { QueryClient } from "@tanstack/react-query";
import { describe, expect, it, vi } from "vitest";
import { accountKeys } from "../query/accountQueries";
import { conversationKeys } from "../query/conversationQueries";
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
});
