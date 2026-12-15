import { describe, expect, it } from "vitest";
import { buildEffectiveContentVisibility } from "./conversationContentVisibility";

const sharedFileChange = {
  groupKey: "file-change",
  memberIds: ["claude.file_change", "codex.file-change"],
};

describe("buildEffectiveContentVisibility", () => {
  it("keeps every key visible when neither overrides nor defaults hide it", () => {
    expect(
      buildEffectiveContentVisibility({
        defaultVisibility: {},
        extraKeys: ["tool"],
        groups: [sharedFileChange],
        overrides: {},
      }),
    ).toEqual({
      answer: true,
      "file-change": true,
      tool: true,
    });
  });

  it("hides default-hidden keys immediately for types without explicit overrides", () => {
    expect(
      buildEffectiveContentVisibility({
        defaultVisibility: { answer: false, tool: false },
        extraKeys: ["tool", "prompt_envelope"],
        groups: [sharedFileChange],
        overrides: {},
      }),
    ).toEqual({
      answer: false,
      "file-change": true,
      prompt_envelope: true,
      tool: false,
    });
  });

  it("lets explicit overrides win over global defaults in both directions", () => {
    expect(
      buildEffectiveContentVisibility({
        defaultVisibility: { answer: false, tool: false },
        extraKeys: ["tool"],
        groups: [sharedFileChange],
        overrides: { answer: true, "file-change": false },
      }),
    ).toEqual({
      answer: true,
      "file-change": false,
      tool: false,
    });
  });

  it("resolves group defaults through member and legacy keys", () => {
    expect(
      buildEffectiveContentVisibility({
        defaultVisibility: { "claude.file_change": false },
        groups: [sharedFileChange],
        overrides: {},
      }),
    ).toEqual({
      answer: true,
      "file-change": false,
    });
    expect(
      buildEffectiveContentVisibility({
        defaultVisibility: { tool_call: false },
        extraKeys: ["codex.tool-call"],
        groups: [
          {
            groupKey: "tool-call",
            memberIds: ["codex.tool_call", "other.tool-call"],
          },
        ],
        overrides: {},
      }),
    ).toEqual({
      answer: true,
      "codex.tool-call": false,
      "tool-call": false,
    });
  });

  it("keeps explicit override keys that are not yet present in the current scope", () => {
    expect(
      buildEffectiveContentVisibility({
        defaultVisibility: { skill: false },
        extraKeys: [],
        groups: [],
        overrides: { skill: true },
      }),
    ).toEqual({ answer: true, skill: true });
  });
});
