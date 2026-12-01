import { QueryClient } from "@tanstack/react-query";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  CONVERSATION_DETAIL_STALE_TIME_MS,
  LOCAL_GC_TIME_MS,
  LOCAL_READ_STALE_TIME_MS,
} from "./cachePolicy";
import {
  memoryKeys,
  memoryProjectStateQueryOptions,
  memoryRecallSessionQueryOptions,
  memoryRecentSnapshotQueryOptions,
} from "./memoryQueries";

const getRecentMemorySnapshotMock = vi.hoisted(() =>
  vi.fn(async () => ({
    latestAttemptError: null,
    latestAttemptTaskId: null,
    snapshot: null,
    status: "empty",
  })),
);
const getMemoryProjectStateMock = vi.hoisted(() => vi.fn(async () => null));
const getMemoryRecallSessionMock = vi.hoisted(() => vi.fn(async () => null));

vi.mock("../../services/memory", () => ({
  getMemoryProjectState: getMemoryProjectStateMock,
  getMemoryRecallSession: getMemoryRecallSessionMock,
  getRecentMemorySnapshot: getRecentMemorySnapshotMock,
}));

const scope = { tenantId: "tenant-1", epoch: 3 };
let client: QueryClient | null = null;

afterEach(() => {
  client?.clear();
  client = null;
  vi.clearAllMocks();
});

describe("memoryKeys", () => {
  it("encodes the recent query params into the cache key", () => {
    expect(memoryKeys.recent(scope, { window: "48h", all: false })).toEqual([
      "tenant",
      "tenant-1",
      3,
      "memory",
      "recent",
      false,
      "48h",
      null,
      null,
    ]);
    expect(memoryKeys.recent(scope, { all: true })).toEqual([
      "tenant",
      "tenant-1",
      3,
      "memory",
      "recent",
      true,
      null,
      null,
      null,
    ]);
    expect(memoryKeys.projectState(scope, "assetiweave")).toEqual([
      "tenant",
      "tenant-1",
      3,
      "memory",
      "projectState",
      "assetiweave",
    ]);
    expect(memoryKeys.recallSession(scope, "recall-1")).toEqual([
      "tenant",
      "tenant-1",
      3,
      "memory",
      "recallSession",
      "recall-1",
    ]);
  });

  it("keeps prefixes scoped to the tenant epoch", () => {
    expect(memoryKeys.recentPrefix(scope)).toEqual([
      "tenant",
      "tenant-1",
      3,
      "memory",
      "recent",
    ]);
    expect(memoryKeys.projectStatePrefix(scope)).toEqual([
      "tenant",
      "tenant-1",
      3,
      "memory",
      "projectState",
    ]);
  });
});

describe("memory query options", () => {
  it("applies the local-first cache policy and keeps previous data while reslicing", () => {
    const recent = memoryRecentSnapshotQueryOptions(scope, { window: "48h" });
    expect(recent.staleTime).toBe(LOCAL_READ_STALE_TIME_MS);
    expect(recent.gcTime).toBe(LOCAL_GC_TIME_MS);
    expect(recent.placeholderData).toBeTypeOf("function");
    expect(recent.retry).toBe(false);
    expect(recent.networkMode).toBe("always");

    const projectState = memoryProjectStateQueryOptions(scope, "assetiweave");
    expect(projectState.staleTime).toBe(CONVERSATION_DETAIL_STALE_TIME_MS);
    expect(projectState.gcTime).toBe(LOCAL_GC_TIME_MS);
    expect(projectState.placeholderData).toBeUndefined();

    const recall = memoryRecallSessionQueryOptions(scope, "recall-1");
    expect(recall.staleTime).toBe(LOCAL_READ_STALE_TIME_MS);
    expect(recall.gcTime).toBe(LOCAL_GC_TIME_MS);
  });

  it("does not call the service again while the recent snapshot is still fresh", async () => {
    client = new QueryClient();
    const options = memoryRecentSnapshotQueryOptions(scope, { window: "48h" });

    await client.fetchQuery(options);
    await client.fetchQuery(options);

    expect(getRecentMemorySnapshotMock).toHaveBeenCalledTimes(1);
  });

  it("collapses an expired recall session to null so callers can create a new one", async () => {
    client = new QueryClient();
    const options = memoryRecallSessionQueryOptions(scope, "recall-expired");

    await expect(client.fetchQuery(options)).resolves.toBeNull();
    expect(getMemoryRecallSessionMock).toHaveBeenCalledWith("recall-expired");
  });
});
