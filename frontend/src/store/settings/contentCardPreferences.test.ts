import { describe, expect, it } from "vitest";
import {
  effectiveConversationCardVisibility,
  mergeConversationCardOrder,
  orderConversationCardGroups,
  resolveConversationCardDefaultVisibility,
  setConversationCardDefaultVisibility,
} from "./contentCardPreferences";

const groups = [
  { groupKey: "zeta", kind: "scoped" as const },
  { groupKey: "file-change", kind: "shared" as const },
  { groupKey: "answer", kind: "scoped" as const },
  { groupKey: "alpha", kind: "scoped" as const },
  { groupKey: "command", kind: "shared" as const },
];

describe("conversation card preference ordering", () => {
  it("orders by default as answer skeleton, shared cards, scoped cards, each alphabetical", () => {
    expect(
      orderConversationCardGroups(groups, []).map((group) => group.groupKey),
    ).toEqual(["answer", "command", "file-change", "alpha", "zeta"]);
  });

  it("puts saved custom order first and appends new types after it by default order", () => {
    expect(
      orderConversationCardGroups(groups, [
        " Zeta ",
        "command",
        "legacy.removed",
        "ZETA",
      ]).map((group) => group.groupKey),
    ).toEqual(["zeta", "command", "answer", "file-change", "alpha"]);
  });

  it("preserves saved unregistered legacy aggregate keys when reordering visible cards", () => {
    expect(
      mergeConversationCardOrder(
        ["command", "legacy_trace", "answer", "old.adapter.tool"],
        [" answer ", "command", "answer", "Invalid Key"],
        ["answer", "command", "file-change"],
      ),
    ).toEqual(["answer", "command", "legacy-trace", "old.adapter.tool"]);
  });
});

describe("conversation card default visibility resolution", () => {
  const sharedFileChange = {
    groupKey: "file-change",
    memberIds: ["claude.file_change", "codex.file-change"],
  };

  it("resolves explicit group key values before member key values and preserves false", () => {
    expect(
      resolveConversationCardDefaultVisibility(
        "claude.file_change",
        {
          file_change: true,
          "claude.file-change": false,
        },
        sharedFileChange,
      ),
    ).toBe(true);
    expect(
      resolveConversationCardDefaultVisibility(
        "file-change",
        { file_change: false },
        sharedFileChange,
      ),
    ).toBe(false);
  });

  it("inherits from shared member keys when the aggregate key is unset", () => {
    expect(
      resolveConversationCardDefaultVisibility(
        "tool-call",
        { "host.tool_call": false },
        {
          groupKey: "tool-call",
          memberIds: ["host.tool_call", "other.tool-call"],
        },
      ),
    ).toBe(false);
  });

  it("inherits from adapter-stripped legacy leaf keys", () => {
    expect(
      resolveConversationCardDefaultVisibility(
        "custom",
        { leaf_name: false },
        { groupKey: "custom", memberIds: ["adapter.leaf_name"] },
      ),
    ).toBe(false);
  });

  it("resolves normalized legacy stored keys without a group", () => {
    expect(
      resolveConversationCardDefaultVisibility("file-change", {
        file_change: false,
      }),
    ).toBe(false);
    expect(
      resolveConversationCardDefaultVisibility("command", { command: true }),
    ).toBe(true);
    expect(
      resolveConversationCardDefaultVisibility("command", {
        command: "no",
      } as unknown as Record<string, boolean>),
    ).toBeUndefined();
  });

  it("preserves saved unregistered default visibility keys when toggling a visible card", () => {
    expect(
      setConversationCardDefaultVisibility(
        {
          "legacy.adapter.tool": false,
          command: true,
        },
        "command",
        false,
      ),
    ).toEqual({
      "legacy.adapter.tool": false,
      command: false,
    });
  });

  it("overlays session overrides on defaults and falls back to visible", () => {
    const defaults = { "file-change": false, command: true };
    expect(
      effectiveConversationCardVisibility(
        "file-change",
        {},
        defaults,
        sharedFileChange,
      ),
    ).toBe(false);
    expect(
      effectiveConversationCardVisibility(
        "file-change",
        { "file-change": true },
        defaults,
        sharedFileChange,
      ),
    ).toBe(true);
    expect(
      effectiveConversationCardVisibility(
        "command",
        { command: false },
        defaults,
      ),
    ).toBe(false);
    expect(
      effectiveConversationCardVisibility("unknown-kind", {}, {}, null),
    ).toBe(true);
    expect(
      effectiveConversationCardVisibility(
        "prompt_envelope",
        { "prompt-envelope": false },
        {},
        null,
      ),
    ).toBe(false);
    expect(
      effectiveConversationCardVisibility(
        "file-change",
        { file_change: false },
        { "file-change": true },
        sharedFileChange,
      ),
    ).toBe(false);
  });
});
