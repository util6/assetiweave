/* @vitest-environment jsdom */

import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  buildConversationBlockTurnIndex,
  buildConversationTurnPresentations,
  collectConversationTurnBlocks,
  ConversationTurn,
  type ConversationTurnPresentation,
} from "./ConversationTurn";
import type { Translator } from "../../i18n/I18nProvider";
import { messages, type TranslationParams } from "../../i18n/messages";
import type { ConversationContentController } from "./useConversationContentController";
import type {
  ConversationContentNode,
  ConversationPart,
  ConversationTurn as ConversationTurnRecord,
  ConversationTurnDetail,
} from "../../types";

afterEach(cleanup);

const now = "2026-08-16T00:00:00Z";
const t: Translator = (key, params?: TranslationParams) =>
  interpolate(messages.zh[key] ?? key, params);

function interpolate(template: string, params?: TranslationParams) {
  if (!params) return template;
  return template.replace(/\{\{(\w+)\}\}/g, (_, key: string) =>
    String(params[key] ?? ""),
  );
}

const firstTurn: ConversationTurnRecord = {
  id: "turn-1",
  session_id: "session-1",
  turn_index: 0,
  prompt: "First question",
  started_at: now,
  imported_at: now,
};

const secondTurn: ConversationTurnRecord = {
  id: "turn-2",
  session_id: "session-1",
  turn_index: 1,
  prompt: "Second question",
  started_at: now,
  imported_at: now,
};

const firstPart: ConversationPart = {
  id: "part-1",
  turn_id: "turn-1",
  part_index: 0,
  role: "assistant",
  kind: "text",
  text: "First answer",
  content_card: {
    schema_version: 1,
    kind: "answer",
    renderer: "markdown",
  },
};

const secondPart: ConversationPart = {
  id: "part-2",
  turn_id: "turn-2",
  part_index: 0,
  role: "tool",
  kind: "tool",
  text: "legacy tool output",
  content_card: {
    schema_version: 1,
    kind: "tool",
    renderer: "plain",
  },
};

// 1 轮 = 1 `ConversationTurnDetail`：页面按轮取详情，不再把多轮塞进旧 Question 壳。
const firstTurnDetail: ConversationTurnDetail = {
  turn: firstTurn,
  parts: [firstPart],
  projected_content_nodes: [
    projectedNode("part-1", "turn-1", "answer", "First answer"),
  ],
};

const secondTurnDetail: ConversationTurnDetail = {
  turn: secondTurn,
  parts: [secondPart],
  projected_content_nodes: [
    projectedNode("part-2", "turn-2", "tool", "legacy tool output"),
  ],
};

describe("ConversationTurn", () => {
  it("builds stable per-turn presentations and deep-link indexes", () => {
    const models = [firstTurnDetail, secondTurnDetail].flatMap((detail) =>
      buildConversationTurnPresentations(detail),
    );
    expect(models).toHaveLength(2);
    expect(models[0]?.promptBlockId).toBe("turn-1-prompt");
    expect(models[0]?.displayNodes?.[0]).toMatchObject({
      type: "card",
      block: { id: "part-1" },
    });
    expect(models[1]?.displayNodes?.[0]).toMatchObject({
      type: "card",
      block: { id: "part-2" },
    });
    expect(
      collectConversationTurnBlocks(models).map((block) => block.id),
    ).toEqual(["part-1", "part-2"]);

    const index = buildConversationBlockTurnIndex(models);
    expect(index.get("turn-1-prompt")).toBe("turn-1");
    expect(index.get("part-2")).toBe("turn-2");
  });

  it("keeps prompt, split, empty, and content card presentation inside one memoized turn", () => {
    const models: ConversationTurnPresentation[] =
      buildConversationTurnPresentations(firstTurnDetail);
    expect(models).toHaveLength(1);

    const html = renderToStaticMarkup(
      <ConversationTurn
        controller={contentController()}
        recordKind="session"
        t={t}
        turnDetail={firstTurnDetail}
        visibility={allVisible}
      />,
    );
    expect(html).toContain('data-conversation-turn-id="turn-1"');
    expect(html).toContain("First question");
    expect(html).toContain("First answer");
    expect(html).toContain('data-conversation-card-id="part-1"');
    expect(html).toContain('aria-label="复制内容短 ID turn-1-p"');
  });

  it("renders the model badge when model is present on the turn", () => {
    const detailWithModel: ConversationTurnDetail = {
      ...firstTurnDetail,
      turn: {
        ...firstTurn,
        model: "claude-3-7-sonnet",
      },
    };

    const html = renderToStaticMarkup(
      <ConversationTurn
        controller={contentController()}
        recordKind="session"
        t={t}
        turnDetail={detailWithModel}
        visibility={allVisible}
      />,
    );
    expect(html).toContain("claude-3-7-sonnet");
  });

  it("renders model tags next to the raw model badge", () => {
    const detailWithModel: ConversationTurnDetail = {
      ...firstTurnDetail,
      turn: {
        ...firstTurn,
        model: "claude-3-7-sonnet",
      },
    };

    const html = renderToStaticMarkup(
      <ConversationTurn
        controller={contentController()}
        modelTags={[
          { id: "tag-plan", name: "规划", colorTone: "primary" },
          { id: "tag-exec", name: "执行", colorTone: "neutral" },
        ]}
        recordKind="session"
        t={t}
        turnDetail={detailWithModel}
        visibility={allVisible}
      />,
    );

    expect(html).toContain('data-model-tag-badge="tag-plan"');
    expect(html).toContain("规划");
    expect(html.indexOf("claude-3-7-sonnet")).toBeLessThan(
      html.indexOf("规划"),
    );
  });

  it("projects one raw command Part into ephemeral display nodes with one shared Part ID", () => {
    const executionDetail: ConversationTurnDetail = {
      ...firstTurnDetail,
      projected_content_nodes: [
        executionNode(
          "part-shell",
          "shell-command",
          "command",
          "printf divider; printf one; printf two",
          0,
        ),
        executionNode("part-result", "shell-result", "result", "one\ntwo", 1),
      ],
    };

    const [model] = buildConversationTurnPresentations(executionDetail, [
      {
        part_id: "part-shell",
        schema_version: 1,
        projector_version: "shell-projector-v1",
        nodes: [
          { display_order: 0, command: "printf one", command_label: "one" },
          { display_order: 1, command: "printf two", command_label: "two" },
        ],
      },
    ]);
    expect(model?.displayNodes).toHaveLength(1);
    expect(model?.displayNodes?.[0]).toMatchObject({
      type: "execution",
      sourceExecutionId: "shell-execution",
      commands: [
        {
          id: "part-shell::display:0",
          partId: "part-shell",
          commandLabel: "one",
        },
        {
          id: "part-shell::display:1",
          partId: "part-shell",
          commandLabel: "two",
        },
      ],
      results: [{ id: "part-result-node-1" }],
    });
    expect(
      buildConversationBlockTurnIndex([model!]).get("part-shell-node-0"),
    ).toBe("turn-1");
  });
});

describe("ConversationTurn subagent dispatch anchors", () => {
  it("keeps exactly one human turn per turn detail and drops legacy pseudo turns", () => {
    expect(
      buildConversationTurnPresentations(firstTurnDetail).map(
        (model) => model.turn.id,
      ),
    ).toEqual(["turn-1"]);

    const subagentTurnDetail: ConversationTurnDetail = {
      ...firstTurnDetail,
      turn: {
        ...firstTurn,
        id: "turn-subagent",
        parent_turn_id: "turn-1",
        prompt: "Continue following subagent...",
        turn_index: 2,
        turn_kind: "subagent",
      },
    };
    const continuationTurnDetail: ConversationTurnDetail = {
      ...firstTurnDetail,
      turn: {
        ...firstTurn,
        id: "turn-continuation",
        prompt: "Continue following subagent execution",
        turn_index: 3,
        turn_kind: "continuation",
      },
    };

    expect(buildConversationTurnPresentations(subagentTurnDetail)).toEqual([]);
    expect(buildConversationTurnPresentations(continuationTurnDetail)).toEqual(
      [],
    );
  });

  it("synthesizes a portal card for anchors that carry no projected node", () => {
    // 真实锚点不挂 content_card，后端不会为它产出投影节点。
    const [model] = buildConversationTurnPresentations(questionWithAnchors());
    const portalNode = model?.displayNodes?.[1];

    expect(portalNode).toMatchObject({
      type: "card",
      block: {
        id: "part-anchor",
        partId: "part-anchor",
        renderer: "subagent_portal",
      },
    });
    if (portalNode?.type !== "card") throw new Error("expected portal card");
    expect(portalNode.block.portal).toMatchObject({
      childSessionId: "child-1",
      reportSummary: "定位到三处同步入口",
      title: "梳理同步入口",
    });
    // 锚点节点不再平铺原始委派 Prompt。
    expect(portalNode.block.text).toBe("");
  });

  it("rewrites an existing anchor node in place without duplicating the card", () => {
    const detailWithAnchorNode = questionWithAnchors();
    detailWithAnchorNode.projected_content_nodes = [
      projectedNode("part-1", "turn-1", "answer", "First answer"),
      {
        ...projectedNode("part-anchor", "turn-1", "tool", ""),
        node_id: "part-anchor-node",
        node_type: "claude-code.subagent",
        renderer: "subagent_tree",
        semantic_role: "subagent",
      },
    ];

    const [model] = buildConversationTurnPresentations(detailWithAnchorNode);

    expect(
      model?.displayNodes?.filter(
        (node) => node.type === "card" && node.block.partId === "part-anchor",
      ),
    ).toHaveLength(1);
    expect(model?.displayNodes?.[1]).toMatchObject({
      type: "card",
      block: { id: "part-anchor-node", renderer: "subagent_portal" },
    });
  });

  it("keeps anchors with no child session as read-only portal cards", () => {
    const legacyDetail = questionWithAnchors();
    legacyDetail.parts = legacyDetail.parts.map((part) =>
      part.id === "part-anchor"
        ? { ...part, metadata_json: null, text: "long delegation prompt" }
        : part,
    );
    legacyDetail.turn = { ...legacyDetail.turn, process: null };

    const [model] = buildConversationTurnPresentations(legacyDetail);
    const node = model?.displayNodes?.find(
      (item) => item.type === "card" && item.block.partId === "part-anchor",
    );

    expect(node).toMatchObject({
      type: "card",
      block: { renderer: "subagent_portal" },
    });
    if (node?.type !== "card") throw new Error("expected portal card");
    expect(node.block.portal).toMatchObject({
      childSessionId: "",
      unresolved: true,
    });
    // 降级卡片同样不回灌原始委派 Prompt。
    expect(node.block.text).toBe("");
  });

  it("opens the child session from the portal card without extra fetches", () => {
    const detailWithPortal = questionWithAnchors();
    const onOpenSubagent = vi.fn();

    render(
      <ConversationTurn
        controller={contentController()}
        onOpenSubagent={onOpenSubagent}
        recordKind="session"
        t={t}
        turnDetail={detailWithPortal}
        visibility={allVisible}
      />,
    );

    fireEvent.click(
      screen.getByRole("button", { name: "查看子会话：梳理同步入口" }),
    );

    expect(onOpenSubagent).toHaveBeenCalledWith(
      expect.objectContaining({ childSessionId: "child-1" }),
      expect.objectContaining({ id: "turn-1" }),
    );
  });
});

describe("ConversationTurn system prompts", () => {
  function systemTurnDetail(prompt: string): ConversationTurnDetail {
    return {
      ...firstTurnDetail,
      turn: {
        ...firstTurn,
        prompt,
        prompt_kind: "system",
        prompt_tag: "task-notification",
      },
    };
  }

  it("renders the neutral system badge and prompt tag without a collapse control for short prompts", () => {
    const { container } = render(
      <ConversationTurn
        controller={contentController()}
        recordKind="session"
        t={t}
        turnDetail={systemTurnDetail(
          "<task-notification>done</task-notification>",
        )}
        visibility={allVisible}
      />,
    );

    expect(
      container.querySelector('[data-prompt-kind-badge="system"]')?.textContent,
    ).toBe("系统");
    expect(
      container.querySelector('[data-prompt-tag="task-notification"]')
        ?.textContent,
    ).toBe("<task-notification>");
    expect(
      screen.queryByRole("button", { name: "展开完整 Prompt" }),
    ).toBeNull();
  });

  it("collapses long system prompts by default and expands them on demand", () => {
    const longPrompt = Array.from(
      { length: 12 },
      (_, index) => `notification ${index + 1}`,
    ).join("\n");
    const { container } = render(
      <ConversationTurn
        controller={contentController()}
        recordKind="session"
        t={t}
        turnDetail={systemTurnDetail(longPrompt)}
        visibility={allVisible}
      />,
    );

    expect(container.textContent).not.toContain("notification 12");
    fireEvent.click(screen.getByRole("button", { name: "展开完整 Prompt" }));
    expect(container.textContent).toContain("notification 12");
    fireEvent.click(screen.getByRole("button", { name: "收起" }));
    expect(container.textContent).not.toContain("notification 12");
  });

  it("auto-expands a highlighted long system prompt without offering a toggle", () => {
    const longPrompt = Array.from(
      { length: 12 },
      (_, index) => `notification ${index + 1}`,
    ).join("\n");
    const { container } = render(
      <ConversationTurn
        activeBlockId="turn-1-prompt"
        controller={contentController()}
        recordKind="session"
        t={t}
        turnDetail={systemTurnDetail(longPrompt)}
        visibility={allVisible}
      />,
    );

    expect(container.textContent).toContain("notification 12");
    expect(
      screen.queryByRole("button", { name: "展开完整 Prompt" }),
    ).toBeNull();
    expect(screen.queryByRole("button", { name: "收起" })).toBeNull();
  });

  it("renders prompt_envelope as a collapsed host context accordion rather than an ambient compact card", () => {
    const envelopeDetail: ConversationTurnDetail = {
      ...firstTurnDetail,
      parts: [
        {
          id: "part-envelope",
          turn_id: "turn-1",
          part_index: 0,
          role: "system",
          kind: "metadata",
          text: "<environment_context>cwd=/repo</environment_context>",
          content_card: {
            schema_version: 1,
            kind: "prompt_envelope",
            semantic_role: "ambient",
            renderer: "accordion",
          },
        },
      ],
      projected_content_nodes: [
        {
          ...projectedNode(
            "part-envelope",
            "turn-1",
            "tool",
            "<environment_context>cwd=/repo</environment_context>",
          ),
          node_type: "prompt_envelope",
          semantic_role: "ambient",
          renderer: "accordion",
          role: "system",
        },
      ],
    };

    const { container } = render(
      <ConversationTurn
        controller={contentController()}
        recordKind="session"
        t={t}
        turnDetail={envelopeDetail}
        visibility={allVisible}
      />,
    );

    const details = container.querySelector("details");
    expect(details).not.toBeNull();
    expect(details?.hasAttribute("open")).toBe(false);
    expect(details?.querySelector("summary")?.textContent).toBe("宿主上下文");
    expect(container.textContent).not.toContain("翻查记录");
  });

  it("renders inline Skill pills twice without remarkMath interference, keeps /compact plain, renders fallback pills, and copies dynamic Markdown links", () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, "clipboard", {
      value: { writeText },
      configurable: true,
    });
    const prompt = "先用 $to-spec，再用 $to-spec 和 /compact";
    const firstStart = prompt.indexOf("$to-spec");
    const secondStart = prompt.lastIndexOf("$to-spec");
    const skillTurnDetail: ConversationTurnDetail = {
      turn: {
        ...firstTurn,
        prompt,
      },
      parts: [],
      projected_content_nodes: [],
      resolved_skill_mentions: [
        {
          turn_index: 0,
          occurrence_index: 0,
          char_start: firstStart,
          char_end: firstStart + 8,
          skill_slug: "to-spec",
          syntax_kind: "dollar",
          raw_token: "$to-spec",
          status: "resolved",
          skill_id: "skill-to-spec",
          skill_name: "To Spec",
          source_id: "src-a",
          source_name: "team-skills",
          origin_type: "git_repo",
          display_path: "skills/to-spec/SKILL.md",
        },
        {
          turn_index: 0,
          occurrence_index: 1,
          char_start: secondStart,
          char_end: secondStart + 8,
          skill_slug: "to-spec",
          syntax_kind: "dollar",
          raw_token: "$to-spec",
          status: "resolved",
          skill_id: "skill-to-spec",
          skill_name: "To Spec",
          source_id: "src-a",
          source_name: "team-skills",
          origin_type: "git_repo",
          display_path: "skills/to-spec/SKILL.md",
        },
        {
          turn_index: 0,
          occurrence_index: 2,
          char_start: null,
          char_end: null,
          skill_slug: "xml-only",
          syntax_kind: "codex_xml",
          raw_token: "",
          status: "resolved",
          skill_id: "skill-xml",
          skill_name: "XML Skill",
          source_id: "src-a",
          source_name: "team-skills",
          origin_type: "git_repo",
          display_path: "skills/xml-only/SKILL.md",
        },
      ],
    };

    const { container } = render(
      <ConversationTurn
        controller={contentController()}
        recordKind="session"
        t={t}
        turnDetail={skillTurnDetail}
        visibility={allVisible}
      />,
    );

    expect(
      container.querySelectorAll('[data-skill-pill-slug="to-spec"]'),
    ).toHaveLength(2);
    expect(
      container.querySelector('[data-skill-pill-fallback-row="true"]'),
    ).not.toBeNull();
    expect(
      container.querySelector('[data-skill-pill-slug="xml-only"]'),
    ).not.toBeNull();
    expect(container.querySelector('[data-skill-pill-slug="compact"]')).toBeNull();
    expect(container.textContent).toContain("/compact");
    expect(container.querySelector(".katex")).toBeNull();

    const copyBtn = container.querySelector(
      'button[aria-label="复制 Prompt"]',
    ) as HTMLButtonElement | null;
    expect(copyBtn).not.toBeNull();
    fireEvent.click(copyBtn!);
    expect(writeText).toHaveBeenCalledWith(
      "先用 [$to-spec](skills/to-spec/SKILL.md)，再用 [$to-spec](skills/to-spec/SKILL.md) 和 /compact",
    );
  });
});

const allVisible = {
  answer: true,
  code: true,
  command: true,
  result: true,
  tool: true,
};

function contentController(): ConversationContentController {
  return {
    cancelTranslation: async () => undefined,
    copyBlock: async () => undefined,
    expandedBlockIds: new Set(),
    getTranslatedText: () => undefined,
    getTranslationPhase: () => undefined,
    isCopied: () => false,
    isTranslating: () => false,
    toggleExpanded: () => undefined,
    translateBlock: async () => undefined,
    translationAvailability: "unavailable",
  };
}

function questionWithAnchors(): ConversationTurnDetail {
  const anchorTurn: ConversationTurnRecord = {
    ...firstTurn,
    process: JSON.stringify({
      items: [
        {
          content: "child-1",
          kind: "subagent",
          label: "梳理同步入口",
          seq: 1,
          status: "completed",
          summary: "定位到三处同步入口",
        },
      ],
    }),
  };
  const anchorPart: ConversationPart = {
    id: "part-anchor",
    turn_id: "turn-1",
    part_index: 1,
    role: "assistant",
    kind: "subagent",
    text: "请梳理同步入口，不要只列文件……".repeat(40),
    // 真实锚点只有 metadata_json，不挂 content_card。
    metadata_json: JSON.stringify({
      agent_role: "Explore",
      child_external_id: "child-1-external",
      child_session_id: "child-1",
      status: "completed",
      title: "梳理同步入口",
    }),
  };

  return {
    turn: anchorTurn,
    parts: [firstPart, anchorPart],
    projected_content_nodes: [
      projectedNode("part-1", "turn-1", "answer", "First answer"),
    ],
  };
}

function projectedNode(
  partId: string,
  turnId: string,
  semanticRole: "answer" | "tool",
  content: string,
): ConversationContentNode {
  return {
    node_id: partId,
    locator: {
      turn_id: turnId,
      part_id: partId,
      node_order: 0,
    },
    turn_id: turnId,
    part_id: partId,
    turn_order: turnId === "turn-1" ? 0 : 1,
    part_order: 0,
    node_order: 0,
    node_type: semanticRole,
    semantic_role: semanticRole,
    renderer: semanticRole === "answer" ? "markdown" : "plain",
    role: semanticRole === "answer" ? "assistant" : "tool",
    content,
    language: null,
    cwd: null,
    status: null,
    exit_code: null,
    source_execution_id: null,
    command_label: null,
    translated_content: null,
    legacy_anchor_ids: [],
  };
}

function executionNode(
  partId: string,
  _label: string,
  semanticRole: "command" | "result",
  content: string,
  nodeOrder: number,
): ConversationContentNode {
  return {
    node_id: `${partId}-node-${nodeOrder}`,
    locator: {
      turn_id: "turn-1",
      part_id: partId,
      node_order: nodeOrder,
    },
    turn_id: "turn-1",
    part_id: partId,
    turn_order: 0,
    part_order: 0,
    node_order: nodeOrder,
    node_type: semanticRole,
    semantic_role: semanticRole,
    renderer: semanticRole === "command" ? "command" : "terminal_output",
    role: "tool",
    content,
    language: null,
    cwd: null,
    status: null,
    exit_code: semanticRole === "result" ? 0 : null,
    source_execution_id: "shell-execution",
    command_label: null,
    translated_content: null,
    legacy_anchor_ids: [],
  };
}
