import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  createMemoryRecallSession,
  getMemoryCognitionBacklog,
  getRecentMemorySnapshot,
  listMemoryPublicTasks,
  retryFailedMemoryCognitionRun,
  retryMemoryCognitionSession,
} from "./memory";

const invokeMock = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke: invokeMock }));

describe("memory service", () => {
  beforeEach(() => invokeMock.mockReset());
  afterEach(() => vi.unstubAllGlobals());

  it("does not simulate recent Memory in browser preview", async () => {
    vi.stubGlobal("window", {});
    await expect(getRecentMemorySnapshot()).resolves.toEqual({
      status: "empty",
      snapshot: null,
      latestAttemptTaskId: null,
      latestAttemptError: null,
    });
    expect(invokeMock).not.toHaveBeenCalled();
  });

  it("keeps Recall session creation desktop-only", async () => {
    vi.stubGlobal("window", {});
    await expect(createMemoryRecallSession()).rejects.toThrow(
      "desktop application",
    );
    expect(invokeMock).not.toHaveBeenCalled();
  });

  it("validates the public TaskRuntime list at the desktop boundary", async () => {
    vi.stubGlobal("window", { __TAURI_INTERNALS__: {} });
    invokeMock.mockResolvedValueOnce([]);
    await expect(listMemoryPublicTasks(true)).resolves.toEqual([]);
    expect(invokeMock).toHaveBeenCalledWith("list_memory_public_tasks", {
      params: { active_only: true },
    });
  });

  it("handles backlog preview safely in browser and wires retry commands in desktop", async () => {
    vi.stubGlobal("window", {});
    await expect(getMemoryCognitionBacklog()).resolves.toEqual({
      totalPendingSessions: 0,
      totalPendingProjects: 0,
      projects: [],
    });
    await expect(retryMemoryCognitionSession("sess-1")).rejects.toThrow(
      "desktop application",
    );
    await expect(retryFailedMemoryCognitionRun("run-1")).rejects.toThrow(
      "desktop application",
    );
    expect(invokeMock).not.toHaveBeenCalled();

    vi.stubGlobal("window", { __TAURI_INTERNALS__: {} });
    invokeMock.mockResolvedValueOnce({
      totalPendingSessions: 2,
      totalPendingProjects: 1,
      projects: [],
    });
    await getMemoryCognitionBacklog("assetiweave");
    expect(invokeMock).toHaveBeenCalledWith("get_memory_cognition_backlog", {
      params: { project_slug: "assetiweave" },
    });

    invokeMock.mockResolvedValueOnce({
      accepted: true,
      scheduledTaskIds: ["t1"],
      targetWatermark: null,
      reused: false,
    });
    await retryMemoryCognitionSession("sess-1", { noSync: true });
    expect(invokeMock).toHaveBeenCalledWith("retry_memory_cognition_session", {
      params: { session_id: "sess-1", no_sync: true },
    });

    invokeMock.mockResolvedValueOnce({
      accepted: true,
      scheduledTaskIds: ["t2"],
      targetWatermark: null,
      reused: false,
    });
    await retryFailedMemoryCognitionRun("run-9");
    expect(invokeMock).toHaveBeenCalledWith(
      "retry_failed_memory_cognition_run",
      { params: { run_id: "run-9" } },
    );
  });
});
