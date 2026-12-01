import { QueryClient, QueryObserver } from "@tanstack/react-query";
import { afterEach, describe, expect, it } from "vitest";
import {
  CONVERSATION_DETAIL_MAX_CACHED,
  LOCAL_GC_TIME_MS,
} from "./cachePolicy";
import { conversationKeys } from "./conversationQueries";
import {
  attachConversationDetailLru,
  createAppQueryClient,
} from "./queryClient";

const scope = { tenantId: "tenant-1", epoch: 1 };

let activeClient: QueryClient | null = null;

afterEach(() => {
  activeClient?.clear();
  activeClient = null;
});

describe("createAppQueryClient local-first cache policy", () => {
  it("keeps cached reads long enough for workspace switches", () => {
    activeClient = createAppQueryClient();
    const defaults = activeClient.getDefaultOptions().queries;
    expect(defaults?.gcTime).toBe(LOCAL_GC_TIME_MS);
    expect(defaults?.refetchOnWindowFocus).toBe(false);
    expect(defaults?.retry).toBe(false);
  });

  it("caps inactive conversation detail caches with an LRU eviction", () => {
    activeClient = createAppQueryClient();
    const client = activeClient;

    for (
      let index = 0;
      index < CONVERSATION_DETAIL_MAX_CACHED + 6;
      index += 1
    ) {
      client.setQueryData(
        conversationKeys.detail(scope, "session", `session-${index}`),
        { index },
      );
    }

    const detailKeys = client
      .getQueryCache()
      .getAll()
      .map((query) => query.queryKey)
      .filter((key) => key[3] === "conversations" && key[4] === "detail");

    expect(detailKeys.length).toBe(CONVERSATION_DETAIL_MAX_CACHED);
    // 最旧的 6 条被淘汰，最新一条仍在。
    expect(
      client.getQueryData(
        conversationKeys.detail(scope, "session", "session-0"),
      ),
    ).toBeUndefined();
    expect(
      client.getQueryData(
        conversationKeys.detail(
          scope,
          "session",
          `session-${CONVERSATION_DETAIL_MAX_CACHED + 5}`,
        ),
      ),
    ).toEqual({ index: CONVERSATION_DETAIL_MAX_CACHED + 5 });
  });

  it("never evicts a detail cache that is still observed", () => {
    activeClient = createAppQueryClient();
    const client = activeClient;
    const observedKey = conversationKeys.detail(scope, "session", "observed");

    const observer = new QueryObserver(client, { queryKey: observedKey });
    const unsubscribe = observer.subscribe(() => undefined);
    client.setQueryData(observedKey, { open: true });

    for (
      let index = 0;
      index < CONVERSATION_DETAIL_MAX_CACHED + 10;
      index += 1
    ) {
      client.setQueryData(
        conversationKeys.detail(scope, "session", `other-${index}`),
        { index },
      );
    }

    expect(client.getQueryData(observedKey)).toEqual({ open: true });
    unsubscribe();
  });

  it("keeps the cap scoped to conversation detail queries only", () => {
    activeClient = createAppQueryClient();
    const client = activeClient;
    attachConversationDetailLru(client, 2);

    const otherKey = ["tenant", "tenant-1", 1, "catalog", "assets", "skill"];
    for (let index = 0; index < 5; index += 1) {
      client.setQueryData(otherKey, [{ index }]);
      client.setQueryData(
        conversationKeys.detail(scope, "session", `scoped-${index}`),
        { index },
      );
    }

    expect(client.getQueryData(otherKey)).toEqual([{ index: 4 }]);
    expect(
      client
        .getQueryCache()
        .getAll()
        .filter((query) => query.queryKey[4] === "detail").length,
    ).toBe(2);
  });
});
