import { describe, expect, it } from "vitest";
import type {
  ConversationCardKindDefinition,
  ConversationCardRenderer,
} from "../../types";
import {
  ANSWER_CONVERSATION_CARD,
  buildConversationCardRegistry,
  derivedConversationCardColor,
  normalizeConversationCardGroupKey,
  resolveConversationCardColor,
  type ConversationCardKindAdapterSource,
} from "./ConversationCardKindRegistry";

function definition(
  id: string,
  semanticRole: string | null,
  label: string,
  renderer: ConversationCardRenderer,
  extra: Partial<ConversationCardKindDefinition> = {},
): ConversationCardKindDefinition {
  return {
    id,
    semantic_role: semanticRole,
    label,
    default_renderer: renderer,
    allowed_renderers: [renderer],
    ...extra,
  };
}

function adapter(
  id: string,
  name: string,
  cardKinds: ConversationCardKindDefinition[],
): ConversationCardKindAdapterSource {
  return { id, name, card_kinds: cardKinds };
}

const antigravity = adapter("antigravity", "Antigravity", [
  definition("antigravity.answer", "answer", "Answer", "markdown"),
  definition("antigravity.tool", "tool", "Tool", "plain"),
  definition("antigravity.file-change", "file-change", "文件更改", "diff"),
  definition("antigravity.mcp", "mcp", "MCP", "json"),
]);

const codex = adapter("codex", "Codex", [
  definition("codex.answer", "answer", "Answer", "markdown"),
  definition("codex.tool", "tool", "Tool", "plain"),
  definition("codex.file-change", "file-change", "文件更改", "diff"),
  definition("codex.skill", "skill", "Skill", "path"),
  definition("codex.skill-content", "skill", "Skill 内容", "markdown"),
]);

function groupOf(
  registry: ReturnType<typeof buildConversationCardRegistry>,
  groupKey: string,
) {
  const group = registry.groups.find((entry) => entry.groupKey === groupKey);
  expect(group, `group ${groupKey} should exist`).toBeTruthy();
  return group!;
}

describe("card kind aggregation", () => {
  it("merges the same semantic key across two adapters into one shared control", () => {
    const registry = buildConversationCardRegistry([antigravity, codex]);
    const shared = registry.groups.filter(
      (group) => group.groupKey === "file-change",
    );

    expect(shared).toHaveLength(1);
    expect(shared[0].kind).toBe("shared");
    expect(shared[0].adapterCount).toBe(2);
    expect(shared[0].adapterIds).toEqual(["antigravity", "codex"]);
    expect(shared[0].memberIds).toEqual([
      "antigravity.file-change",
      "codex.file-change",
    ]);
  });

  it("keeps a single-adapter key as its own scoped control named after the host", () => {
    const registry = buildConversationCardRegistry([antigravity, codex]);
    const scoped = groupOf(registry, "mcp");

    expect(scoped.kind).toBe("scoped");
    expect(scoped.adapterCount).toBe(1);
    expect(scoped.displayLabel).toBe("Antigravity · MCP");
    expect(scoped.memberIds).toEqual(["antigravity.mcp"]);
  });

  it("merges sibling sub-cards of one adapter while keeping per-id renderers", () => {
    const registry = buildConversationCardRegistry([antigravity, codex]);
    const skill = groupOf(registry, "skill");

    expect(skill.kind).toBe("scoped");
    expect(skill.memberIds).toEqual(["codex.skill", "codex.skill-content"]);
    expect(registry.definitions.get("codex.skill")?.default_renderer).toBe(
      "path",
    );
    expect(
      registry.definitions.get("codex.skill-content")?.default_renderer,
    ).toBe("markdown");
  });

  it("normalizes underscores and case so spelling drift still aggregates", () => {
    expect(normalizeConversationCardGroupKey("File_Change")).toBe(
      "file-change",
    );

    const drifted = adapter("drifted", "Drifted", [
      definition("drifted.file_change", "file_change", "文件更改", "diff"),
    ]);
    const registry = buildConversationCardRegistry([antigravity, drifted]);
    const shared = groupOf(registry, "file-change");

    expect(shared.adapterCount).toBe(2);
    expect(shared.memberIds).toContain("drifted.file_change");
  });

  it("excludes answer cards from every process control and exposes a fixed skeleton", () => {
    const registry = buildConversationCardRegistry([antigravity, codex]);

    expect(registry.groups.some((group) => group.groupKey === "answer")).toBe(
      false,
    );
    expect(
      registry.groups.some((group) =>
        group.memberIds.some((id) => id === "answer" || id.endsWith(".answer")),
      ),
    ).toBe(false);
    expect(registry.definitions.get("antigravity.answer")).toBeTruthy();
    expect(ANSWER_CONVERSATION_CARD.groupKey).toBe("answer");
    expect(ANSWER_CONVERSATION_CARD.renderer).toBe("markdown");
  });
});

describe("label and icon election", () => {
  const localized = [
    adapter("antigravity", "Antigravity", [
      definition("antigravity.file-change", "file-change", "文件更改", "diff", {
        labels: { zh: "文件更改", en: "File changes" },
        icon_hint: "diff",
      }),
      definition("antigravity.plan", "plan", "任务列表", "markdown", {
        labels: { zh: "任务列表", en: "Plan" },
        icon_hint: "book-open",
      }),
    ]),
    adapter("codex", "Codex", [
      definition("codex.file-change", "file-change", "文件更改", "diff", {
        labels: { zh: "文件更改", en: "File changes" },
        icon_hint: "diff",
      }),
      definition("codex.plan", "plan", "任务列表", "markdown", {
        labels: { zh: "任务列表", en: "Plan" },
        icon_hint: "brain",
      }),
    ]),
  ];

  it("elects the mode label for the active locale", () => {
    const zhPlan = groupOf(
      buildConversationCardRegistry(localized, { locale: "zh" }),
      "plan",
    );
    expect(zhPlan.label).toBe("任务列表");
    expect(zhPlan.displayLabel).toBe("任务列表");

    const enPlan = groupOf(
      buildConversationCardRegistry(localized, { locale: "en" }),
      "plan",
    );
    expect(enPlan.label).toBe("Plan");
    expect(enPlan.displayLabel).toBe("Plan");

    const scopedOnly = buildConversationCardRegistry(
      [
        adapter("antigravity", "Antigravity", [
          definition("antigravity.mcp", "mcp", "MCP", "json", {
            labels: { zh: "MCP 工具", en: "MCP Tools" },
          }),
        ]),
      ],
      { locale: "zh" },
    );
    const scopedGroup = groupOf(scopedOnly, "mcp");
    expect(scopedGroup.label).toBe("MCP 工具");
    expect(scopedGroup.displayLabel).toBe("Antigravity · MCP 工具");
  });

  it("falls back to the plain label mode and then to the lexicographic first", () => {
    const mixed = [
      adapter("one", "One", [definition("one.mcp", "mcp", "Zulu", "json")]),
      adapter("two", "Two", [definition("two.mcp", "mcp", "Alpha", "json")]),
    ];

    expect(
      groupOf(buildConversationCardRegistry(mixed, { locale: "zh" }), "mcp")
        .displayLabel,
    ).toBe("Alpha");
  });

  it("elects the icon hint mode and falls back to the primary renderer icon", () => {
    const registry = buildConversationCardRegistry(localized, { locale: "zh" });
    expect(groupOf(registry, "file-change").iconHint).toBe("diff");
    expect(groupOf(registry, "plan").iconHint).toBe("book-open");

    const bare = buildConversationCardRegistry([
      adapter("bare", "Bare", [
        definition("bare.subagent", "subagent", "子代理", "subagent_tree"),
      ]),
    ]);
    const group = groupOf(bare, "subagent");
    expect(group.iconHint).toBeNull();
    expect(group.primaryRenderer).toBe("subagent_tree");
  });
});

describe("default color derivation", () => {
  it("derives a stable color per group key", () => {
    expect(derivedConversationCardColor("diff", "file-change")).toBe(
      derivedConversationCardColor("diff", "file-change"),
    );
    expect(derivedConversationCardColor("json", "mcp")).toBe(
      derivedConversationCardColor("json", "mcp"),
    );
  });

  it("keeps different keys visually distinguishable", () => {
    const keys = ["file-change", "mcp", "skill", "plan", "ambient", "subagent"];
    const colors = keys.map((key) =>
      derivedConversationCardColor("markdown", key),
    );
    expect(new Set(colors).size).toBeGreaterThanOrEqual(3);
  });

  it("prefers the group key color, then member id colors, then the derived color", () => {
    const registry = buildConversationCardRegistry([antigravity, codex]);
    const group = groupOf(registry, "file-change");

    expect(
      resolveConversationCardColor(
        "file-change",
        { "file-change": "#112233" },
        group,
      ),
    ).toBe("#112233");
    expect(
      resolveConversationCardColor(
        "file-change",
        { "codex.file-change": "#445566" },
        group,
      ),
    ).toBe("#445566");
    expect(resolveConversationCardColor("file-change", {}, group)).toBe(
      derivedConversationCardColor(group.primaryRenderer, "file-change"),
    );
  });

  it("inherits the scoped color when a second adapter promotes the group", () => {
    const scopedRegistry = buildConversationCardRegistry([antigravity]);
    const scoped = groupOf(scopedRegistry, "mcp");
    expect(scoped.kind).toBe("scoped");

    const customColors = { mcp: "#123456" };
    expect(resolveConversationCardColor("mcp", customColors, scoped)).toBe(
      "#123456",
    );

    const promotedRegistry = buildConversationCardRegistry([
      antigravity,
      adapter("codex", "Codex", [
        definition("codex.mcp", "mcp", "MCP", "json"),
      ]),
    ]);
    const promoted = groupOf(promotedRegistry, "mcp");

    expect(promoted.kind).toBe("shared");
    expect(promoted.adapterCount).toBe(2);
    expect(promoted.memberIds).toEqual(["antigravity.mcp", "codex.mcp"]);
    expect(resolveConversationCardColor("mcp", customColors, promoted)).toBe(
      "#123456",
    );
    expect(
      resolveConversationCardColor(
        "mcp",
        { "antigravity.mcp": "#654321" },
        promoted,
      ),
    ).toBe("#654321");
  });

  it("inherits legacy underscore keys and member ids regardless of hyphenation", () => {
    const registry = buildConversationCardRegistry([antigravity, codex]);
    const group = groupOf(registry, "file-change");

    expect(
      resolveConversationCardColor(
        "file-change",
        { file_change: "#224466" },
        group,
      ),
    ).toBe("#224466");
    expect(
      resolveConversationCardColor(
        "file-change",
        { "codex.file_change": "#335577" },
        group,
      ),
    ).toBe("#335577");
  });

  it("prefers the aggregate groupKey color over legacy member ids or underscore aliases", () => {
    const registry = buildConversationCardRegistry([antigravity, codex]);
    const group = groupOf(registry, "file-change");

    expect(
      resolveConversationCardColor(
        "codex.file-change",
        {
          "codex.file-change": "#445566",
          "file-change": "#112233",
        },
        group,
      ),
    ).toBe("#112233");
    expect(
      resolveConversationCardColor(
        "file_change",
        {
          file_change: "#445566",
          "file-change": "#112233",
        },
        group,
      ),
    ).toBe("#112233");
  });
});
