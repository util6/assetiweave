import { describe, expect, it } from "vitest";
import type { Translator } from "../../i18n/I18nProvider";
import type {
  ConversationCardKindDefinition,
  ConversationContentVisibility,
} from "../../types";
import { buildConversationCardRegistry } from "./ConversationCardKindRegistry";
import {
  conversationContentScopeKeywords,
  diffConversationContentVisibility,
  filterConversationContentOptions,
  isConversationContentOptionDefaultHidden,
  resolveConversationContentDefaultChanges,
  resolveConversationContentFilterAction,
  resolveConversationContentFilterChanges,
  shouldShowConversationContentFoldedSeparator,
  shouldShowConversationContentSearch,
  summarizeConversationContentFilter,
  type ConversationContentFilterOption,
} from "./conversationContentFilterModel";

function definition(
  id: string,
  semanticRole: string,
  label: string,
): ConversationCardKindDefinition {
  return {
    id,
    semantic_role: semanticRole,
    label,
    default_renderer: "markdown",
    allowed_renderers: ["markdown"],
  };
}

const groups = buildConversationCardRegistry([
  {
    id: "antigravity",
    name: "Antigravity",
    card_kinds: [
      definition("antigravity.file-change", "file-change", "文件更改"),
      definition("antigravity.tool", "tool", "Tool"),
      definition("antigravity.mcp", "mcp", "MCP"),
      definition("antigravity.command", "command", "命令"),
    ],
  },
  {
    id: "codex",
    name: "Codex",
    card_kinds: [
      definition("codex.file-change", "file-change", "文件更改"),
      definition("codex.tool", "tool", "Tool"),
      definition("codex.skill", "skill", "Skill"),
    ],
  },
]).groups;

function option(
  key: string,
  label: string,
  count = 1,
  group = groups.find((candidate) => candidate.groupKey === key) ?? null,
): ConversationContentFilterOption {
  return { key, label, group, count };
}

const answerOption = option("answer", "回答文字", 2, null);
const fileChangeOption = option("file-change", "文件更改", 3);
const toolOption = option("tool", "Tool", 1);
const mcpOption = option("mcp", "Antigravity · MCP", 2);
const skillOption = option("skill", "Codex · Skill", 4);

const options = [
  answerOption,
  fileChangeOption,
  toolOption,
  mcpOption,
  skillOption,
];

const zhScopeKeywords = {
  answer: "answer skeleton fixed 固定骨架 回答",
  scoped: "scoped host host-only 宿主专属 宿主 专属",
  shared: "shared common 共有过程 共有 过程",
};

const enScopeKeywords = {
  answer: "answer skeleton fixed",
  scoped: "scoped host host-only",
  shared: "shared common process",
};

const scopeKeywordMessages: Record<string, string> = {
  "conversation.content.filterScopeKeywordAnswer": zhScopeKeywords.answer,
  "conversation.content.filterScopeKeywordScoped": zhScopeKeywords.scoped,
  "conversation.content.filterScopeKeywordShared": zhScopeKeywords.shared,
};
const t: Translator = (key) => scopeKeywordMessages[key] ?? key;

describe("summarizeConversationContentFilter", () => {
  it("reports neutral state when every available type is visible", () => {
    const summary = summarizeConversationContentFilter({
      foldedOptions: [mcpOption, skillOption],
      options,
      visibility: {},
    });

    expect(summary).toEqual({
      foldedHiddenCount: 0,
      foldedHiddenLabels: [],
      hasFoldedHidden: false,
      hasHidden: false,
      hiddenCount: 0,
      totalCount: 5,
      visibleCount: 5,
    });
  });

  it("treats an explicit false as hidden and an explicit true as visible", () => {
    const summary = summarizeConversationContentFilter({
      foldedOptions: [mcpOption, skillOption],
      options,
      visibility: {
        answer: true,
        "file-change": true,
        mcp: true,
        skill: true,
        tool: false,
      },
    });

    expect(summary.visibleCount).toBe(4);
    expect(summary.hiddenCount).toBe(1);
    expect(summary.hasHidden).toBe(true);
    expect(summary.foldedHiddenCount).toBe(0);
    expect(summary.hasFoldedHidden).toBe(false);
  });

  it("flags folded hidden types separately from inline hidden types", () => {
    const summary = summarizeConversationContentFilter({
      foldedOptions: [mcpOption, skillOption],
      options,
      visibility: { skill: false },
    });

    expect(summary.visibleCount).toBe(4);
    expect(summary.hasHidden).toBe(true);
    expect(summary.foldedHiddenCount).toBe(1);
    expect(summary.foldedHiddenLabels).toEqual(["Codex · Skill"]);
    expect(summary.hasFoldedHidden).toBe(true);
  });
});

describe("shouldShowConversationContentSearch", () => {
  it("appears only when there are more than six available types", () => {
    expect(shouldShowConversationContentSearch(6)).toBe(false);
    expect(shouldShowConversationContentSearch(7)).toBe(true);
  });
});

describe("shouldShowConversationContentFoldedSeparator", () => {
  it("shows only when the toolbar limit is positive and folds at least one type", () => {
    expect(shouldShowConversationContentFoldedSeparator(2, 5)).toBe(true);
    expect(shouldShowConversationContentFoldedSeparator(5, 5)).toBe(false);
    expect(shouldShowConversationContentFoldedSeparator(0, 5)).toBe(false);
    expect(shouldShowConversationContentFoldedSeparator(4, 3)).toBe(false);
  });
});

describe("conversationContentScopeKeywords", () => {
  it("reads localized scope keywords from the translator", () => {
    expect(conversationContentScopeKeywords(t)).toEqual(zhScopeKeywords);
  });
});

describe("filterConversationContentOptions", () => {
  it("returns every option in order for a blank query", () => {
    expect(
      filterConversationContentOptions(options, "   ", zhScopeKeywords),
    ).toEqual(options);
  });

  it("filters by localized label", () => {
    expect(
      filterConversationContentOptions(options, "文件", zhScopeKeywords).map(
        (item) => item.key,
      ),
    ).toEqual(["file-change"]);
  });

  it("filters by host scope keyword and host name", () => {
    expect(
      filterConversationContentOptions(options, "scoped", zhScopeKeywords).map(
        (item) => item.key,
      ),
    ).toEqual(["mcp", "skill"]);
    expect(
      filterConversationContentOptions(options, "codex", zhScopeKeywords).map(
        (item) => item.key,
      ),
    ).toEqual(["file-change", "tool", "skill"]);
    expect(
      filterConversationContentOptions(
        options,
        "antigravity",
        zhScopeKeywords,
      ).map((item) => item.key),
    ).toEqual(["file-change", "tool", "mcp"]);
    expect(
      filterConversationContentOptions(
        options,
        "共有过程",
        zhScopeKeywords,
      ).map((item) => item.key),
    ).toEqual(["file-change", "tool"]);
  });

  it("matches every whitespace-separated keyword", () => {
    expect(
      filterConversationContentOptions(
        options,
        "codex skill",
        zhScopeKeywords,
      ).map((item) => item.key),
    ).toEqual(["skill"]);
    expect(
      filterConversationContentOptions(
        options,
        "codex 文件",
        zhScopeKeywords,
      ).map((item) => item.key),
    ).toEqual(["file-change"]);
    expect(
      filterConversationContentOptions(options, "codex mcp", zhScopeKeywords),
    ).toEqual([]);
  });

  it("matches only the localized scope keywords passed by the caller", () => {
    expect(
      filterConversationContentOptions(options, "共有过程", enScopeKeywords),
    ).toEqual([]);
    expect(
      filterConversationContentOptions(options, "shared", enScopeKeywords).map(
        (item) => item.key,
      ),
    ).toEqual(["file-change", "tool"]);
  });
});

describe("resolveConversationContentFilterAction", () => {
  const keys = options.map((item) => item.key);

  it("select all makes every available type visible", () => {
    const visibility: ConversationContentVisibility = {
      "file-change": false,
      mcp: false,
      skill: false,
      tool: false,
    };
    expect(
      resolveConversationContentFilterAction(
        { type: "selectAll" },
        { keys, visibility },
      ),
    ).toEqual({
      answer: true,
      "file-change": true,
      mcp: true,
      skill: true,
      tool: true,
    });
  });

  it("answer only keeps the answer skeleton visible and hides every process card", () => {
    expect(
      resolveConversationContentFilterAction(
        { type: "answerOnly" },
        { keys, visibility: {} },
      ),
    ).toEqual({
      answer: true,
      "file-change": false,
      mcp: false,
      skill: false,
      tool: false,
    });
  });

  it("invert flips effective visibility of every available type", () => {
    expect(
      resolveConversationContentFilterAction(
        { type: "invert" },
        {
          keys,
          visibility: { answer: true, "file-change": false, skill: false },
        },
      ),
    ).toEqual({
      answer: false,
      "file-change": true,
      mcp: false,
      skill: true,
      tool: false,
    });
  });

  it("isolate keeps only the target type visible", () => {
    expect(
      resolveConversationContentFilterAction(
        { key: "tool", type: "isolate" },
        { keys, visibility: { answer: false } },
      ),
    ).toEqual({
      answer: false,
      "file-change": false,
      mcp: false,
      skill: false,
      tool: true,
    });
  });
});

describe("diffConversationContentVisibility", () => {
  const keys = ["answer", "file-change", "tool"];

  it("returns only entries whose effective visibility changed", () => {
    expect(
      diffConversationContentVisibility({
        keys,
        nextVisibility: { answer: true, "file-change": false, tool: true },
        visibility: { answer: true, "file-change": true, tool: false },
      }),
    ).toEqual([
      { checked: false, key: "file-change" },
      { checked: true, key: "tool" },
    ]);
  });

  it("returns changes for an action without writing unchanged keys", () => {
    expect(
      resolveConversationContentFilterChanges(
        { type: "answerOnly" },
        {
          keys,
          visibility: { answer: true, "file-change": false, tool: true },
        },
      ),
    ).toEqual([{ checked: false, key: "tool" }]);
  });
});

describe("default-hidden awareness", () => {
  it("resolves the default-hidden state through the shared preference chain", () => {
    expect(
      isConversationContentOptionDefaultHidden(fileChangeOption, {
        "file-change": false,
      }),
    ).toBe(true);
    expect(
      isConversationContentOptionDefaultHidden(skillOption, {
        "codex.skill": false,
      }),
    ).toBe(true);
    expect(isConversationContentOptionDefaultHidden(answerOption, {})).toBe(
      false,
    );
  });
});

describe("resolveConversationContentDefaultChanges", () => {
  it("restores global defaults with group member-key inheritance from a draft visibility", () => {
    expect(
      resolveConversationContentDefaultChanges({
        defaultVisibility: { mcp: false, "codex.skill": false },
        options,
        visibility: {
          answer: true,
          "file-change": false,
          mcp: true,
          skill: true,
          tool: false,
        },
      }),
    ).toEqual([
      { checked: true, key: "file-change" },
      { checked: true, key: "tool" },
      { checked: false, key: "mcp" },
      { checked: false, key: "skill" },
    ]);
  });

  it("returns no writes when the draft already matches the global defaults", () => {
    expect(
      resolveConversationContentDefaultChanges({
        defaultVisibility: { tool: false },
        options,
        visibility: {
          answer: true,
          "file-change": true,
          mcp: true,
          skill: true,
          tool: false,
        },
      }),
    ).toEqual([]);
  });
});
