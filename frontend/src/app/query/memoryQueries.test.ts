import { QueryClient } from "@tanstack/react-query";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  CONVERSATION_DETAIL_STALE_TIME_MS,
  HEAVY_QUERY_GC_TIME_MS,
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

let client: QueryClient | null = null;

afterEach(() => {
  client?.clear();
  client = null;
  vi.clearAllMocks();
});

describe("memoryKeys", () => {
  it("encodes the recent query params into the cache key", () => {
    expect(memoryKeys.recent({ window: "48h", all: false })).toEqual([
      "memory",
      "recent",
      false,
      "48h",
      null,
      null,
    ]);
    expect(memoryKeys.recent({ all: true })).toEqual([
      "memory",
      "recent",
      true,
      null,
      null,
      null,
    ]);
    expect(memoryKeys.projectState("assetiweave")).toEqual([
      "memory",
      "projectState",
      "assetiweave",
    ]);
    expect(memoryKeys.recallSession("recall-1")).toEqual([
      "memory",
      "recallSession",
      "recall-1",
    ]);
  });

  it("constructs stable memory key prefixes", () => {
    expect(memoryKeys.recentPrefix()).toEqual(["memory", "recent"]);
    expect(memoryKeys.projectStatePrefix()).toEqual(["memory", "projectState"]);
  });
});

describe("memory query options", () => {
  it("applies the local-first cache policy and keeps previous data while reslicing", () => {
    const recent = memoryRecentSnapshotQueryOptions({ window: "48h" });
    expect(recent.staleTime).toBe(LOCAL_READ_STALE_TIME_MS);
    expect(HEAVY_QUERY_GC_TIME_MS).toBe(5 * 60 * 1000);
    expect(recent.gcTime).toBe(HEAVY_QUERY_GC_TIME_MS);
    expect(recent.placeholderData).toBeTypeOf("function");
    expect(recent.retry).toBe(false);
    expect(recent.networkMode).toBe("always");

    const projectState = memoryProjectStateQueryOptions("assetiweave");
    expect(projectState.staleTime).toBe(CONVERSATION_DETAIL_STALE_TIME_MS);
    expect(projectState.gcTime).toBe(HEAVY_QUERY_GC_TIME_MS);
    expect(projectState.placeholderData).toBeUndefined();

    const recall = memoryRecallSessionQueryOptions("recall-1");
    expect(recall.staleTime).toBe(LOCAL_READ_STALE_TIME_MS);
    expect(recall.gcTime).toBe(HEAVY_QUERY_GC_TIME_MS);
  });

  it("does not call the service again while the recent snapshot is still fresh", async () => {
    client = new QueryClient();
    const options = memoryRecentSnapshotQueryOptions({ window: "48h" });

    await client.fetchQuery(options);
    await client.fetchQuery(options);

    expect(getRecentMemorySnapshotMock).toHaveBeenCalledTimes(1);
  });

  it("collapses an expired recall session to null so callers can create a new one", async () => {
    client = new QueryClient();
    const options = memoryRecallSessionQueryOptions("recall-expired");

    await expect(client.fetchQuery(options)).resolves.toBeNull();
    expect(getMemoryRecallSessionMock).toHaveBeenCalledWith("recall-expired");
  });
});
