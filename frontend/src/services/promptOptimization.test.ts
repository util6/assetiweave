import { invoke } from "@tauri-apps/api/core";
import { beforeEach, describe, expect, it, vi } from "vitest";
import {
  checkPromptOptimizationAvailability,
  optimizePromptContent,
} from "./promptOptimization";

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(),
}));

describe("promptOptimization", () => {
  beforeEach(() => {
    vi.mocked(invoke).mockReset();
  });

  it("sends raw text and optional customInstructions without client-side template splicing", async () => {
    vi.stubGlobal("window", { __TAURI_INTERNALS__: {} });
    vi.mocked(invoke).mockResolvedValueOnce({ optimized_text: "明确验收标准" });

    await expect(
      optimizePromptContent({
        text: "完善任务",
        customInstructions: "保持简洁",
        context: "CLI",
      }),
    ).resolves.toEqual({ optimized_text: "明确验收标准" });

    expect(invoke).toHaveBeenCalledWith("optimize_prompt", {
      params: {
        text: "完善任务",
        customInstructions: "保持简洁",
        context: "CLI",
      },
    });
  });

  it("checks the dedicated prompt optimization assignment", async () => {
    vi.stubGlobal("window", { __TAURI_INTERNALS__: {} });
    vi.mocked(invoke).mockResolvedValueOnce({
      available: true,
      agent_id: "opencode",
      installed: true,
      error: null,
      version: "1.0.0",
    });

    await expect(checkPromptOptimizationAvailability()).resolves.toEqual({
      available: true,
      agent_id: "opencode",
      installed: true,
      error: null,
      version: "1.0.0",
    });
    expect(invoke).toHaveBeenCalledWith(
      "check_prompt_optimization_availability",
    );
  });
});
