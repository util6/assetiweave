import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  cancelOrchestrationRun,
  getOrchestrationRun,
  listOrchestrationRuns,
} from "./orchestration";

const invokeMock = vi.hoisted(() => vi.fn());
vi.mock("@tauri-apps/api/core", () => ({ invoke: invokeMock }));

describe("orchestration service", () => {
  beforeEach(() => invokeMock.mockReset());
  afterEach(() => vi.unstubAllGlobals());

  it("returns safe empty values in browser preview", async () => {
    vi.stubGlobal("window", {});
    await expect(listOrchestrationRuns()).resolves.toEqual([]);
    await expect(getOrchestrationRun("run-1")).resolves.toBeNull();
    expect(invokeMock).not.toHaveBeenCalled();
  });

  it("keeps run cancellation desktop-only", async () => {
    vi.stubGlobal("window", {});
    await expect(cancelOrchestrationRun("run-1")).rejects.toThrow(
      "desktop application",
    );
    expect(invokeMock).not.toHaveBeenCalled();
  });

  it("forwards run queries and cancel commands in desktop runtime", async () => {
    vi.stubGlobal("window", { __TAURI_INTERNALS__: {} });
    invokeMock.mockResolvedValueOnce([]);
    await listOrchestrationRuns({
      capabilityId: "memory.cognition",
      limit: 20,
    });
    expect(invokeMock).toHaveBeenCalledWith("list_orchestration_runs", {
      params: {
        capabilityId: "memory.cognition",
        status: null,
        limit: 20,
        offset: null,
      },
    });

    invokeMock.mockResolvedValueOnce({ run: { id: "run-1" } });
    await getOrchestrationRun("run-1");
    expect(invokeMock).toHaveBeenCalledWith("get_orchestration_run", {
      params: { runId: "run-1" },
    });

    invokeMock.mockResolvedValueOnce({ id: "run-1", status: "cancelled" });
    await cancelOrchestrationRun("run-1");
    expect(invokeMock).toHaveBeenCalledWith("cancel_orchestration_run", {
      params: { runId: "run-1" },
    });
  });
});
