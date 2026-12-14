import { describe, expect, it } from "vitest";

import type { TaskView } from "../../types/taskCenter";
import {
  parseVerificationResult,
  probeKey,
  readVerifyTaskMeta,
  verifyKey,
} from "./accountVerification";

function task(overrides: Partial<TaskView> = {}): TaskView {
  return {
    id: "task-1",
    state: "succeeded",
    ...overrides,
  } as TaskView;
}

describe("accountVerification keys", () => {
  it("namespaces probe and verify busy locks per instance", () => {
    expect(probeKey("claude-work")).toBe("probe:claude-work");
    expect(verifyKey("claude-work")).toBe("verify:claude-work");
  });
});

describe("readVerifyTaskMeta", () => {
  it("falls back to the first stage metadata when the root has none", () => {
    expect(
      readVerifyTaskMeta(
        task({
          stages: [
            {
              id: "stage-1",
              name: "verify",
              status: "running",
              metrics: [],
              failures: [],
              metadata: {
                action: "verify_model",
                instanceId: "claude-work",
                model: "sonnet",
              },
            },
          ],
        }),
      ),
    ).toEqual({
      action: "verify_model",
      instanceId: "claude-work",
      model: "sonnet",
    });
  });
});

describe("parseVerificationResult", () => {
  it("restores the structured result of a terminal verification task", () => {
    const parsed = parseVerificationResult(
      task({
        result: {
          verified: true,
          instanceId: "claude-work",
          requestedModel: "sonnet",
          elapsedMs: 420,
          responsePreview: "OK",
          sessionDeleted: true,
          errorCode: null,
          diagnostic: null,
        },
      }),
      "claude-work",
    );
    expect(parsed).toMatchObject({
      verified: true,
      requestedModel: "sonnet",
      elapsedMs: 420,
      responsePreview: "OK",
      sessionDeleted: true,
    });
  });

  it("synthesises a failure result from a failed task without structured output", () => {
    const parsed = parseVerificationResult(
      task({
        state: "failed",
        metadata: {
          action: "verify_model",
          instanceId: "claude-work",
          model: "opus",
        },
        errorSummary: "上游拒绝",
        failures: [
          {
            code: "upstream_denied",
            message: "上游拒绝",
            stage: "verify",
            retryable: false,
            timestamp: "2026-12-13T00:00:00Z",
          },
        ],
      }),
      "claude-work",
    );
    expect(parsed).toMatchObject({
      verified: false,
      requestedModel: "opus",
      errorCode: "upstream_denied",
      diagnostic: "上游拒绝",
    });
  });

  it("never turns a running task or another instance's task into a result", () => {
    expect(
      parseVerificationResult(
        task({
          state: "running",
          metadata: { action: "verify_model", instanceId: "claude-work" },
        }),
        "claude-work",
      ),
    ).toBeNull();
    expect(
      parseVerificationResult(
        task({
          result: {
            verified: true,
            instanceId: "claude",
            requestedModel: "sonnet",
          },
        }),
        "claude-work",
      ),
    ).toBeNull();
  });
});
