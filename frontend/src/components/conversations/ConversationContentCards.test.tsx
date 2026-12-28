/* @vitest-environment jsdom */

import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { StrictMode, useState, type ComponentProps } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  ConversationContentCards as ProductionConversationContentCards,
  buildConversationContentBlocks,
  buildConversationDisplayNodesFromBlocks,
  buildConversationDisplayNodesFromNodes,
  conversationCardColor,
  type ConversationTranslationTaskController,
  type ConversationContentBlock,
  type ConversationContentBlockSeed,
} from "./ConversationContentCards";
import type { Translator } from "../../i18n/I18nProvider";
import { messages, type TranslationParams } from "../../i18n/messages";
import type {
  ConversationCardTranslationRequest,
  ConversationPartTranslationUpdateRequest,
} from "../../services/cardTranslation";
import type { TaskView } from "../../types/taskCenter";
import type { ConversationContentNode, ConversationPart } from "../../types";
import { useNotificationStore } from "../../store/notifications/notificationStore";

const revealPath = vi.hoisted(() => vi.fn());
vi.mock("../../services/catalog", () => ({ revealPath }));

type TestConversationContentCardsProps = Omit<
  ComponentProps<typeof ProductionConversationContentCards>,
  "nodes"
> & {
  blocks?: ConversationContentBlock[];
  nodes?: ComponentProps<typeof ProductionConversationContentCards>["nodes"];
};

function ConversationContentCards({
  blocks = [],
  nodes,
  ...props
}: TestConversationContentCardsProps) {
  return (
    <ProductionConversationContentCards
      {...props}
      nodes={nodes ?? buildConversationDisplayNodesFromBlocks(blocks)}
    />
  );
}

describe("ConversationContentCards", () => {
  afterEach(() => {
    useNotificationStore.getState().clear();
    cleanup();
  });

  it("does not infer card types for undeclared parts", () => {
    const blocks = buildConversationContentBlocks([
      {
        id: "part-tool-call",
        turn_id: "turn-1",
        part_index: 0,
        role: "tool",
        kind: "tool",
        text: "function_call: update_plan",
        metadata_json: JSON.stringify({
          name: "update_plan",
          type: "function_call",
        }),
      },
    ]);

    expect(blocks).toEqual([]);
  });

  it("uses adapter-declared content card metadata", () => {
    const blocks = buildConversationContentBlocks([
      {
        id: "part-declared",
        turn_id: "turn-1",
        part_index: 0,
        role: "tool",
        kind: "tool",
        text: "## Declared result\n\nAdapter controls this card.",
        content_card: {
          schema_version: 1,
          kind: "result",
          renderer: "markdown",
        },
      },
    ]);

    expect(blocks).toHaveLength(1);
    expect(blocks[0]).toMatchObject({
      format: "markdown",
      id: "part-declared-result",
      type: "result",
    });

    const html = renderToStaticMarkup(
      <ConversationContentCards
        blocks={blocks}
        t={t}
        visibility={{
          answer: true,
          code: true,
          command: true,
          result: true,
          tool: true,
        }}
      />,
    );

    expect(html).toContain('data-content-type="result"');
    expect(html).toContain("Declared result");
  });

  it("keeps the cards grid from being inflated by long unbreakable tokens", () => {
    const blocks = buildConversationContentBlocks([
      {
        id: "part-result-long-token",
        turn_id: "turn-1",
        part_index: 0,
        role: "tool",
        kind: "tool",
        text: `hash: ${"a".repeat(300)}`,
        content_card: {
          schema_version: 1,
          kind: "result",
          renderer: "markdown",
        },
      },
    ]);

    const html = renderToStaticMarkup(
      <ConversationContentCards
        blocks={blocks}
        t={t}
        visibility={{
          answer: true,
          code: true,
          command: true,
          result: true,
          tool: true,
        }}
      />,
    );

    // 卡片列容器必须显式声明 minmax(0, 1fr) 单列，否则隐式 auto 轨道会按
    // 卡片正文里不可断 token 的 min-content 撑宽，整列溢出内容面板。
    expect(html).toContain("grid grid-cols-[minmax(0,1fr)] gap-3");
  });

  it("renders identical cards regardless of whether metadata_json is provided or stripped", () => {
    const partWithMeta: ConversationPart = {
      id: "part-test",
      turn_id: "turn-1",
      part_index: 0,
      role: "assistant",
      kind: "text",
      text: "Hello world",
      command_label: "test-label",
      content_card: {
        schema_version: 1,
        kind: "answer",
        renderer: "markdown",
      },
      metadata_json: JSON.stringify({
        signal: "ambient",
        file_path: "/tmp/a.txt",
        tool_name: "edit",
      }),
    };

    const partWithoutMeta: ConversationPart = {
      ...partWithMeta,
      metadata_json: null,
    };

    const blocksWithMeta = buildConversationContentBlocks([partWithMeta]);
    const blocksWithoutMeta = buildConversationContentBlocks([partWithoutMeta]);

    expect(blocksWithMeta).toEqual(blocksWithoutMeta);
  });

  it("hides a standalone status-only successful result part", () => {
    const blocks = buildConversationContentBlocks([
      {
        id: "part-status-only-result",
        turn_id: "turn-1",
        part_index: 0,
        role: "tool",
        kind: "tool",
        text: null,
        status: "completed",
        exit_code: 0,
        content_card: {
          schema_version: 1,
          kind: "result",
          renderer: "plain",
        },
      },
    ]);

    expect(blocks).toHaveLength(1);
    expect(blocks[0]).toMatchObject({
      type: "result",
      text: "",
      exitCode: 0,
      status: "completed",
    });

    const html = renderToStaticMarkup(
      <ConversationContentCards
        blocks={blocks}
        t={t}
        visibility={{ result: true }}
      />,
    );

    expect(html).not.toContain('data-content-type="result"');
    expect(html).not.toContain('data-result-summary="success"');
    expect(html).not.toContain("stdout");
  });

  it("renders an unknown namespaced kind through its Core renderer and stable card id", () => {
    const blocks = buildConversationContentBlocks(
      [],
      [
        {
          node_id: "conversation-part-stable",
          part_id: "conversation-part-stable",
          adapter_id: "claude-code",
          kind: "claude-code.reasoning",
          semantic_role: "reasoning",
          renderer: "markdown",
          role: "assistant",
          body: "## Adapter reasoning",
          translated_body: null,
          legacy_anchor_ids: ["conversation-part-stable-reasoning"],
        },
      ],
    );

    expect(blocks[0]).toMatchObject({
      id: "conversation-part-stable",
      legacyAnchorIds: ["conversation-part-stable-reasoning"],
      renderer: "markdown",
      type: "reasoning",
    });
    expect(conversationCardColor("claude-code.reasoning", {})).toMatch(
      /^#[0-9a-f]{6}$/,
    );

    const html = renderToStaticMarkup(
      <ConversationContentCards
        activeBlockId="conversation-part-stable-reasoning"
        blocks={blocks}
        colors={{}}
        t={t}
        visibility={{ answer: true }}
      />,
    );

    expect(html).toContain('id="conversation-card-conversation-part-stable"');
    expect(html).toContain("Reasoning");
    expect(html).toContain("Adapter reasoning");
    expect(html).toContain("ring-2");
  });

  it("renders a path card as a clickable local path", async () => {
    revealPath.mockResolvedValue(undefined);
    const skillPath = "/Users/test/.codex/skills/session-exporter/SKILL.md";
    const blocks = buildConversationContentBlocks(
      [],
      [
        {
          node_id: "conversation-part-skill",
          part_id: "conversation-part-skill",
          adapter_id: "codex",
          kind: "codex.skill",
          semantic_role: "skill",
          renderer: "path",
          role: "system",
          body: skillPath,
          legacy_anchor_ids: [],
        },
      ],
    );

    render(
      <ConversationContentCards
        blocks={blocks}
        t={t}
        translationAvailabilityChecker={async () => ({
          available: false,
          agent_id: "opencode",
          installed: true,
          error: null,
          version: null,
        })}
        visibility={{}}
      />,
    );

    const pathButton = screen.getByRole("button", {
      name: "在文件管理器中显示 Skill 路径",
    });
    expect(pathButton.textContent).toContain(
      "~/.codex/skills/session-exporter/SKILL.md",
    );
    fireEvent.click(pathButton);
    await waitFor(() => expect(revealPath).toHaveBeenCalledWith(skillPath));
  });

  it("routes local path reveal failures to global notifications without rendering inline alert DOM", async () => {
    revealPath.mockRejectedValueOnce(new Error("path not found"));
    const skillPath = "/Users/test/.codex/skills/session-exporter/SKILL.md";
    const blocks = buildConversationContentBlocks(
      [],
      [
        {
          node_id: "conversation-part-skill-fail",
          part_id: "conversation-part-skill-fail",
          adapter_id: "codex",
          kind: "codex.skill",
          semantic_role: "skill",
          renderer: "path",
          role: "system",
          body: skillPath,
          legacy_anchor_ids: [],
        },
      ],
    );

    render(
      <ConversationContentCards
        blocks={blocks}
        t={t}
        translationAvailabilityChecker={async () => ({
          available: false,
          agent_id: "opencode",
          installed: true,
          error: null,
          version: null,
        })}
        visibility={{}}
      />,
    );

    fireEvent.click(
      screen.getByRole("button", { name: "在文件管理器中显示 Skill 路径" }),
    );

    await waitFor(() => {
      const notifications = useNotificationStore.getState().notifications;
      expect(notifications).toHaveLength(1);
      expect(notifications[0]).toMatchObject({
        tone: "error",
        message: t("conversation.content.revealPathFailed", {
          message: "path not found",
        }),
      });
    });
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("collapses namespaced built-in semantics to the existing card presentation type", () => {
    const blocks = buildConversationContentBlocks(
      [],
      [
        {
          node_id: "conversation-part-answer",
          part_id: "conversation-part-answer",
          adapter_id: "claude-code",
          kind: "claude-code.answer",
          semantic_role: "answer",
          renderer: "markdown",
          role: "assistant",
          body: "Canonical answer",
          legacy_anchor_ids: [],
        },
      ],
    );

    expect(blocks[0]).toMatchObject({
      kind: "claude-code.answer",
      type: "answer",
    });
  });

  it("shows the derived id fragment for every card type while retaining full block ids", () => {
    const partId =
      "conversation-part-1234567890abcdef1234567890abcdef1234567890abcdef1234567890abcdef";
    const cardTypes = ["answer", "tool", "command", "code", "result"] as const;
    const blocks = buildConversationContentBlocks(
      cardTypes.map((cardType, index) =>
        declaredPart(
          `${partId}-${index}`,
          cardType,
          `Fragment-targeted ${cardType}`,
        ),
      ),
    );

    const html = renderToStaticMarkup(
      <ConversationContentCards
        blocks={blocks}
        t={t}
        visibility={{
          answer: true,
          code: true,
          command: true,
          result: true,
          tool: true,
        }}
      />,
    );

    expect(html.match(/>12345678</g)).toHaveLength(cardTypes.length);
    cardTypes.forEach((cardType, index) => {
      expect(html).toContain(
        `data-conversation-card-id="${partId}-${index}-${cardType}"`,
      );
    });
  });

  it("does not render protocol metadata as card body", () => {
    const blocks = buildConversationContentBlocks([
      {
        id: "part-metadata-only",
        turn_id: "turn-1",
        part_index: 0,
        role: "tool",
        kind: "tool",
        metadata_json: JSON.stringify({
          content_card: {
            type: "tool",
          },
          name: "update_plan",
        }),
      },
    ]);

    expect(blocks).toEqual([]);
  });

  it("filters adapter browse truncation markers from every declared card type", () => {
    const marker =
      "[AssetIWeave adapter truncated 10363 characters for browsing.]";
    const blocks = buildConversationContentBlocks([
      declaredPart("part-answer-marker", "answer", marker),
      declaredPart("part-tool-marker", "tool", marker),
      declaredPart("part-command-marker", "command", marker),
      declaredPart("part-code-marker", "code", marker),
      declaredPart("part-result-marker", "result", marker),
      declaredPart(
        "part-result-useful",
        "result",
        `useful result\n\n${marker}`,
      ),
    ]);

    expect(blocks).toHaveLength(1);
    expect(blocks[0]).toMatchObject({
      id: "part-result-useful-result",
      text: "useful result",
      type: "result",
    });
  });

  it("keeps adapter-declared command output as one plain result", () => {
    const blocks = buildConversationContentBlocks([
      commandPart(),
      resultPart(
        [
          "Chunk ID: 0e43bd",
          "Wall time: 0.0000 seconds",
          "Process exited with code 0",
          "Original token count: 2387",
          "Output:",
          'import { invoke } from "@tauri-apps/api/core";',
          "import type {",
          "  ConversationAdapter,",
          "  ConversationMutationResult,",
          '} from "../types";',
          "",
          "export interface ConversationSessionListParams {",
          "  adapter_id?: string | null;",
          "}",
        ].join("\n"),
      ),
    ]);

    expect(blocks.map((block) => block.type)).toEqual(["command", "result"]);
    expect(blocks[1]).toMatchObject({
      id: "part-command-result",
      type: "result",
    });
    expect(blocks[1].text).toContain("Output:");
    expect(blocks[1].text).toContain(
      'import { invoke } from "@tauri-apps/api/core";',
    );
  });

  it("builds Execution parents from backend indices without rematching interleaved results", () => {
    const cards = [
      projectedCard("command-a", "command", "pnpm typecheck"),
      projectedCard("command-b", "command", "pnpm test"),
      projectedCard("result-b", "result", "tests passed"),
      projectedCard("result-a", "result", "types passed"),
    ];
    const displayNodes = buildConversationDisplayNodesFromNodes([
      projectedNodeFromSeed(cards[0], "call-a", 0),
      projectedNodeFromSeed(cards[1], "call-b", 1),
      projectedNodeFromSeed(cards[2], "call-b", 2),
      projectedNodeFromSeed(cards[3], "call-a", 3),
    ]);

    expect(displayNodes).toEqual([
      {
        type: "execution",
        turnId: "turn-1",
        sourceExecutionId: "call-a",
        commands: [
          expect.objectContaining({ id: "command-a", text: "pnpm typecheck" }),
        ],
        results: [
          expect.objectContaining({ id: "result-a", text: "types passed" }),
        ],
      },
      {
        type: "execution",
        turnId: "turn-1",
        sourceExecutionId: "call-b",
        commands: [
          expect.objectContaining({ id: "command-b", text: "pnpm test" }),
        ],
        results: [
          expect.objectContaining({ id: "result-b", text: "tests passed" }),
        ],
      },
    ]);
  });

  it("renders command and results directly without an outer Execution surface", () => {
    const displayNodes = buildConversationDisplayNodesFromNodes([
      projectedNodeFromSeed(
        projectedCard("command-a", "command", "pnpm typecheck"),
        "call-a",
        0,
      ),
      projectedNodeFromSeed(
        projectedCard("result-a", "result", "types passed"),
        "call-a",
        1,
      ),
    ]);
    const html = renderToStaticMarkup(
      <ConversationContentCards
        blocks={[]}
        nodes={displayNodes}
        t={t}
        visibility={{ command: true, result: true }}
      />,
    );

    expect(html).not.toContain("data-conversation-execution-id");
    expect(html).not.toContain("conversation-surface");
    expect(html).not.toContain('title="call-a"');
    expect(html).toContain("pnpm typecheck");
    expect(html).toContain("types passed");
    expect(html.indexOf("pnpm typecheck")).toBeLessThan(
      html.indexOf("types passed"),
    );
  });

  it("folds projected command groups without exposing the raw block or an Execution wrapper", () => {
    const partId = "part-shell-12345678";
    const commands = Array.from({ length: 8 }, (_, index) => ({
      id: `${partId}::display:${index}`,
      partId,
      type: "command" as const,
      renderer: "command" as const,
      role: "tool" as const,
      text: `command-${index + 1}`,
    }));
    render(
      <ConversationContentCards
        blocks={[]}
        nodes={[
          {
            type: "execution",
            turnId: "turn-1",
            sourceExecutionId: "call-a",
            commands,
            results: [],
          },
        ]}
        t={t}
        visibility={{ command: true, result: true }}
      />,
    );

    expect(screen.getByText("command-1")).toBeTruthy();
    expect(screen.queryByText("command-2")).toBeNull();
    expect(
      screen.queryByRole("button", { name: "查看后端保存的原始命令块" }),
    ).toBeNull();
    expect(
      document.querySelector("[data-conversation-execution-id]"),
    ).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "展开其余 7 条命令" }));
    expect(screen.getByText("command-6")).toBeTruthy();
    expect(screen.queryByText("command-7")).toBeNull();
    expect(
      screen.getAllByRole("button", { name: "复制内容短 ID part-she" }),
    ).toHaveLength(6);
    expect(document.body.innerHTML).not.toContain(`title="${partId}`);
    expect(screen.getByRole("button", { name: "继续加载命令" })).toBeTruthy();
  });

  it("progressively mounts large result groups instead of putting every result in the DOM", () => {
    const results = Array.from({ length: 8 }, (_, index) => ({
      id: `result-${index + 1}`,
      partId: `result-part-${index + 1}`,
      type: "result" as const,
      renderer: "terminal_output" as const,
      role: "tool" as const,
      text: `result-output-${index + 1}`,
    }));
    render(
      <ConversationContentCards
        blocks={[]}
        nodes={[
          {
            type: "execution",
            turnId: "turn-1",
            sourceExecutionId: "call-many-results",
            commands: [
              {
                id: "command-1",
                partId: "command-part",
                type: "command",
                renderer: "command",
                role: "tool",
                text: "run checks",
              },
            ],
            results,
          },
        ]}
        t={t}
        visibility={{ command: true, result: true }}
      />,
    );

    expect(screen.getByText("result-output-6")).toBeTruthy();
    expect(screen.queryByText("result-output-7")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "继续加载执行结果" }));
    expect(screen.getByText("result-output-8")).toBeTruthy();
  });

  it("projects and mounts only the visible activity batch inside a very large Turn", async () => {
    const onCommandPartsVisible = vi.fn();
    const nodes = Array.from({ length: 20 }, (_, index) => ({
      type: "card" as const,
      turnId: "turn-large",
      block: {
        id: `command-${index + 1}`,
        partId: `part-${index + 1}`,
        type: "command" as const,
        renderer: "command" as const,
        role: "tool" as const,
        text: `raw-command-${index + 1}`,
      },
    }));
    render(
      <ConversationContentCards
        blocks={[]}
        nodes={nodes}
        onCommandPartsVisible={onCommandPartsVisible}
        t={t}
        visibility={{ command: true }}
      />,
    );

    expect(screen.getByText("raw-command-12")).toBeTruthy();
    expect(screen.queryByText("raw-command-13")).toBeNull();
    await waitFor(() =>
      expect(onCommandPartsVisible).toHaveBeenCalledWith(
        Array.from({ length: 12 }, (_, index) => `part-${index + 1}`),
      ),
    );

    fireEvent.click(screen.getByRole("button", { name: "继续加载活动记录" }));
    expect(screen.getByText("raw-command-20")).toBeTruthy();
    await waitFor(() =>
      expect(onCommandPartsVisible).toHaveBeenLastCalledWith(
        Array.from({ length: 20 }, (_, index) => `part-${index + 1}`),
      ),
    );
  });

  it("renders backend-split commands as independent cards with header labels", () => {
    const blocks = buildConversationContentBlocks(
      [],
      [
        projectedCard("command-first", "command", "cat first.md"),
        projectedCard("command-second", "command", "cat second.md", "DEBUG"),
      ],
    );

    const html = renderToStaticMarkup(
      <ConversationContentCards
        blocks={blocks}
        t={t}
        visibility={{ command: true }}
      />,
    );

    expect(html).toContain('data-command-label="DEBUG"');
    expect(html).toContain("cat first.md");
    expect(html).toContain("cat second.md");
    expect(html.match(/data-conversation-card-id=/g)).toHaveLength(2);
  });

  it("does not wrap command-only or paired executions in an Execution shell", () => {
    const displayNodes = buildConversationDisplayNodesFromNodes([
      projectedNodeFromSeed(
        projectedCard("command-format", "command", "cargo fmt --check"),
        "call-checks:command:1",
        0,
      ),
      projectedNodeFromSeed(
        projectedCard("command-test", "command", "cargo test"),
        "call-checks:command:2",
        1,
      ),
      projectedNodeFromSeed(
        projectedCard("result-test", "result", "tests passed"),
        "call-checks:command:2",
        2,
      ),
    ]);

    const html = renderToStaticMarkup(
      <ConversationContentCards
        blocks={[]}
        nodes={displayNodes}
        t={t}
        visibility={{ command: true, result: true }}
      />,
    );

    expect(displayNodes[0]).toMatchObject({
      type: "execution",
      commands: [expect.objectContaining({ id: "command-format" })],
    });
    expect(html).not.toContain("data-conversation-execution-id");
    expect(html).not.toContain("conversation-surface");
    expect(html.match(/data-content-type="command"/g)).toHaveLength(2);
  });

  it("does not infer markdown formatting from declared plain command output", () => {
    const blocks = buildConversationContentBlocks([
      commandPart(),
      resultPart(
        [
          "Chunk ID: 089b2c",
          "Wall time: 0.0000 seconds",
          "Process exited with code 0",
          "Original token count: 2116",
          "Output:",
          "---",
          "name: api-and-interface-design",
          "description: Guides stable API and interface design.",
          "---",
          "",
          "# API and Interface Design",
          "",
          "## Overview",
          "",
          "Design stable, well-documented interfaces.",
        ].join("\n"),
      ),
    ]);

    expect(blocks.map((block) => block.type)).toEqual(["command", "result"]);
    expect(blocks[1]).toMatchObject({
      format: "plain",
      id: "part-command-result",
      type: "result",
    });

    const html = renderToStaticMarkup(
      <ConversationContentCards
        blocks={blocks}
        resultPreviewLineLimit={30}
        t={t}
        visibility={{
          answer: true,
          code: true,
          command: true,
          result: true,
          tool: true,
        }}
      />,
    );

    expect(html).not.toContain('data-result-format="markdown"');
    expect(html).not.toContain("<h3");
    expect(html).toContain("API and Interface Design");
    expect(html).not.toContain("<h4");
    expect(html).toContain("Overview");
  });

  it("renders diff-language code cards with the unified diff viewer", () => {
    const blocks = buildConversationContentBlocks(
      [],
      [
        {
          node_id: "conversation-part-diff",
          part_id: "conversation-part-diff",
          adapter_id: "codex",
          kind: "codex.code",
          semantic_role: "code",
          renderer: "diff",
          role: "assistant",
          body: [
            "--- a/src/value.ts",
            "+++ b/src/value.ts",
            "@@ -1 +1 @@",
            "-export const value = 1;",
            "+export const value = 2;",
          ].join("\n"),
          language: "diff",
          legacy_anchor_ids: [],
        },
      ],
    );

    const html = renderToStaticMarkup(
      <ConversationContentCards
        blocks={blocks}
        t={t}
        visibility={{ code: true }}
      />,
    );

    expect(html).toContain('data-conversation-diff="unified"');
    expect(html).toContain('data-diff-file="src/value.ts"');
    expect(html).toContain("diff-code-delete");
    expect(html).toContain("diff-code-insert");
  });

  it("hides one semantic card in every host from a single aggregate visibility key", () => {
    const seeds: ConversationContentBlockSeed[] = [
      {
        node_id: "part-antigravity-file-change",
        part_id: "part-antigravity-file-change",
        adapter_id: "antigravity",
        kind: "antigravity.file-change",
        semantic_role: "file-change",
        renderer: "diff",
        role: "tool",
        body: [
          "--- a/antigravity.ts",
          "+++ b/antigravity.ts",
          "@@ -1 +1 @@",
          "-export const value = 1;",
          "+export const value = 2;",
        ].join("\n"),
        legacy_anchor_ids: [],
      },
      {
        node_id: "part-codex-file-change",
        part_id: "part-codex-file-change",
        adapter_id: "codex",
        kind: "codex.file-change",
        semantic_role: "file-change",
        renderer: "diff",
        role: "tool",
        body: [
          "--- a/codex.ts",
          "+++ b/codex.ts",
          "@@ -1 +1 @@",
          "-export const value = 1;",
          "+export const value = 2;",
        ].join("\n"),
        legacy_anchor_ids: [],
      },
    ];
    const nodes = buildConversationDisplayNodesFromNodes(
      seeds.map((seed, index) => projectedNodeFromSeed(seed, undefined, index)),
    );

    const visibleHtml = renderToStaticMarkup(
      <ConversationContentCards
        blocks={[]}
        nodes={nodes}
        t={t}
        visibility={{}}
      />,
    );
    expect(visibleHtml.match(/data-content-type="file-change"/g)).toHaveLength(
      2,
    );

    const hiddenHtml = renderToStaticMarkup(
      <ConversationContentCards
        blocks={[]}
        nodes={nodes}
        t={t}
        visibility={{ "file-change": false }}
      />,
    );
    expect(hiddenHtml).not.toContain('data-content-type="file-change"');
    expect(hiddenHtml).not.toContain("codex.ts");
    expect(hiddenHtml).not.toContain("antigravity.ts");
  });

  it("ignores host-prefixed visibility keys now that the store is aggregate-keyed", () => {
    const seed: ConversationContentBlockSeed = {
      node_id: "part-codex-file-change-legacy-key",
      part_id: "part-codex-file-change-legacy-key",
      adapter_id: "codex",
      kind: "codex.file-change",
      semantic_role: "file-change",
      renderer: "diff",
      role: "tool",
      body: [
        "--- a/codex.ts",
        "+++ b/codex.ts",
        "@@ -1 +1 @@",
        "-export const value = 1;",
        "+export const value = 2;",
      ].join("\n"),
      legacy_anchor_ids: [],
    };
    const nodes = buildConversationDisplayNodesFromNodes([
      projectedNodeFromSeed(seed, undefined, 0),
    ]);

    const html = renderToStaticMarkup(
      <ConversationContentCards
        blocks={[]}
        nodes={nodes}
        t={t}
        visibility={{ "codex.file-change": false }}
      />,
    );

    expect(html).toContain('data-content-type="file-change"');
  });

  it("keeps process cards while the Answer skeleton is hidden", () => {
    const answerSeed: ConversationContentBlockSeed = {
      node_id: "part-answer",
      part_id: "part-answer",
      adapter_id: "codex",
      kind: "codex.answer",
      semantic_role: "answer",
      renderer: "markdown",
      role: "assistant",
      body: "Attached answer body",
      legacy_anchor_ids: [],
    };
    const reasoningSeed: ConversationContentBlockSeed = {
      node_id: "part-reasoning",
      part_id: "part-reasoning",
      adapter_id: "codex",
      kind: "codex.reasoning",
      semantic_role: "reasoning",
      renderer: "markdown",
      role: "assistant",
      body: "Reasoning body",
      legacy_anchor_ids: [],
    };
    const nodes = buildConversationDisplayNodesFromNodes([
      projectedNodeFromSeed(answerSeed, undefined, 0),
      projectedNodeFromSeed(reasoningSeed, undefined, 1),
    ]);

    const html = renderToStaticMarkup(
      <ConversationContentCards
        blocks={[]}
        nodes={nodes}
        t={t}
        visibility={{ answer: false }}
      />,
    );

    expect(html).not.toContain("Attached answer body");
    expect(html).toContain("Reasoning body");
  });

  it("renders an adapter-defined file change as a standalone Diff card", () => {
    const cards: ConversationContentBlockSeed[] = [
      {
        node_id: "conversation-part-file-change",
        part_id: "conversation-part-file-change",
        adapter_id: "codex",
        kind: "codex.file-change",
        semantic_role: "file-change",
        renderer: "diff",
        role: "tool",
        body: [
          "--- a/src/value.ts",
          "+++ b/src/value.ts",
          "@@ -1 +1 @@",
          "-export const value = 1;",
          "+export const value = 2;",
        ].join("\n"),
        legacy_anchor_ids: [],
      },
    ];
    const blocks = buildConversationContentBlocks([], cards);
    const nodes = buildConversationDisplayNodesFromNodes([
      projectedNodeFromSeed(cards[0], undefined, 0),
    ]);

    expect(nodes).toMatchObject([
      {
        type: "card",
        block: {
          kind: "codex.file-change",
          renderer: "diff",
          type: "file-change",
        },
      },
    ]);

    const html = renderToStaticMarkup(
      <ConversationContentCards
        blocks={blocks}
        nodes={nodes}
        t={t}
        visibility={{}}
      />,
    );

    expect(html).toContain('data-content-type="file-change"');
    expect(html).toContain('data-conversation-diff="unified"');
    expect(html).not.toContain("data-conversation-execution-id=");
    expect(html).not.toContain("data-result-summary=");
  });

  it("keeps standalone Diff statistics accurate when the collapsed preview is truncated", () => {
    const blocks = buildConversationContentBlocks(
      [],
      [
        {
          node_id: "conversation-part-collapsed-file-change",
          part_id: "conversation-part-collapsed-file-change",
          adapter_id: "codex",
          kind: "codex.file-change",
          semantic_role: "file-change",
          renderer: "diff",
          role: "tool",
          body: [
            "diff --git a/src/value.ts b/src/value.ts",
            "--- a/src/value.ts",
            "+++ b/src/value.ts",
            "@@ -1,2 +1,4 @@",
            " export const before = true;",
            "+export const value = 1;",
            "+export const valueAgain = 2;",
            " export const after = true;",
          ].join("\n"),
          legacy_anchor_ids: [],
        },
      ],
    );

    const html = renderToStaticMarkup(
      <ConversationContentCards
        blocks={blocks}
        resultPreviewLineLimit={5}
        t={t}
        visibility={{}}
      />,
    );

    expect(html).toContain('data-conversation-diff="unified"');
    expect(html).toContain(">+2<");
    expect(html).toContain(">-0<");
  });

  it("summarizes terminal output cards whose body is a unified diff", () => {
    const blocks = buildConversationContentBlocks(
      [],
      [
        {
          node_id: "conversation-part-terminal-diff",
          part_id: "conversation-part-terminal-diff",
          adapter_id: "opencode",
          kind: "opencode.result",
          semantic_role: "result",
          renderer: "diff",
          role: "tool",
          body: [
            "--- a/frontend/src/App.tsx",
            "+++ b/frontend/src/App.tsx",
            "@@ -1,2 +1,2 @@",
            "-<OldView />",
            "+<NewView />",
          ].join("\n"),
          legacy_anchor_ids: [],
        },
      ],
    );

    const html = renderToStaticMarkup(
      <ConversationContentCards
        blocks={blocks}
        t={t}
        visibility={{ result: true }}
      />,
    );

    expect(html).toContain('data-result-summary="file-change"');
    expect(html).toContain("Changed files");
    expect(html).toContain('data-diff-summary-file="frontend/src/App.tsx"');
    expect(html).not.toContain('data-conversation-diff="unified"');
  });

  it("opens a result diff in the Diff component on demand", async () => {
    const card = {
      node_id: "conversation-part-expandable-diff",
      part_id: "conversation-part-expandable-diff",
      adapter_id: "opencode",
      kind: "opencode.result",
      semantic_role: "result" as const,
      renderer: "diff" as const,
      role: "tool" as const,
      body: [
        "--- a/frontend/src/App.tsx",
        "+++ b/frontend/src/App.tsx",
        "@@ -1,2 +1,2 @@",
        "-<OldView />",
        "+<NewView />",
      ].join("\n"),
      legacy_anchor_ids: [],
    };

    render(
      <ConversationContentCards
        blocks={buildConversationContentBlocks([], [card])}
        t={t}
        visibility={{ result: true }}
      />,
    );

    expect(screen.queryByTestId("conversation-diff")).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "查看 Diff" }));
    await waitFor(() =>
      expect(
        document.querySelector('[data-conversation-diff="unified"]'),
      ).not.toBeNull(),
    );
  });

  it("splits one persisted multi-file result diff into separate visual file sections", async () => {
    const card = {
      node_id: "conversation-part-multi-file-diff",
      part_id: "conversation-part-multi-file-diff",
      adapter_id: "codex",
      kind: "codex.result",
      semantic_role: "result" as const,
      renderer: "diff" as const,
      role: "tool" as const,
      body: [
        "diff --git a/src/first.ts b/src/first.ts",
        "--- a/src/first.ts",
        "+++ b/src/first.ts",
        "@@ -1 +1 @@",
        "-export const first = 1;",
        "+export const first = 2;",
        "diff --git a/src/second.ts b/src/second.ts",
        "--- a/src/second.ts",
        "+++ b/src/second.ts",
        "@@ -1 +1 @@",
        "-export const second = 1;",
        "+export const second = 2;",
      ].join("\n"),
      legacy_anchor_ids: [],
    };

    render(
      <ConversationContentCards
        blocks={buildConversationContentBlocks([], [card])}
        t={t}
        visibility={{ result: true }}
      />,
    );

    expect(document.querySelectorAll("[data-diff-summary-file]")).toHaveLength(
      2,
    );
    fireEvent.click(screen.getByRole("button", { name: "查看 Diff" }));
    await waitFor(() =>
      expect(document.querySelectorAll("[data-diff-file]")).toHaveLength(2),
    );
    expect(
      document.querySelector('[data-diff-file="src/first.ts"]'),
    ).not.toBeNull();
    expect(
      document.querySelector('[data-diff-file="src/second.ts"]'),
    ).not.toBeNull();
  });

  it("keeps ordinary plain output and shell transcripts in the plain viewer", () => {
    const blocks = buildConversationContentBlocks(
      [],
      [
        {
          node_id: "conversation-part-plain-output",
          part_id: "conversation-part-plain-output",
          adapter_id: "claude-code",
          kind: "claude-code.result",
          semantic_role: "result",
          renderer: "plain",
          role: "tool",
          body: "Claude Code checked 18 files and produced 2 file changes.\nAll checks passed before finishing.",
          legacy_anchor_ids: [],
        },
      ],
    );

    const html = renderToStaticMarkup(
      <ConversationContentCards
        blocks={blocks}
        t={t}
        visibility={{ result: true }}
      />,
    );

    expect(html).not.toContain('data-conversation-diff="unified"');
    expect(html).toContain("Claude Code checked 18 files");
  });

  it("does not treat git show transcripts with commit headers as unified diffs", () => {
    const blocks = buildConversationContentBlocks(
      [],
      [
        {
          node_id: "conversation-part-git-show",
          part_id: "conversation-part-git-show",
          adapter_id: "opencode",
          kind: "opencode.result",
          semantic_role: "result",
          renderer: "plain",
          role: "tool",
          body: [
            "commit 4996af406f992b1777b58e7255338376087554df",
            "Author: Util6",
            "",
            "    fix: refresh mount state",
            "",
            "diff --git a/frontend/src/App.tsx b/frontend/src/App.tsx",
            "index 1234567..7654321 100644",
            "--- a/frontend/src/App.tsx",
            "+++ b/frontend/src/App.tsx",
          ].join("\n"),
          legacy_anchor_ids: [],
        },
      ],
    );

    const html = renderToStaticMarkup(
      <ConversationContentCards
        blocks={blocks}
        t={t}
        visibility={{ result: true }}
      />,
    );

    expect(html).not.toContain('data-conversation-diff="unified"');
    expect(html).toContain("fix: refresh mount state");
  });
  it("summarizes plain result cards whose body is a unified diff", () => {
    const blocks = buildConversationContentBlocks(
      [],
      [
        {
          node_id: "conversation-part-git-diff",
          part_id: "conversation-part-git-diff",
          adapter_id: "claude-code",
          kind: "claude-code.result",
          semantic_role: "result",
          renderer: "diff",
          role: "tool",
          body: [
            "diff --git a/cli/cmd/conversation.go b/cli/cmd/conversation.go",
            "--- a/cli/cmd/conversation.go",
            "+++ b/cli/cmd/conversation.go",
            "@@ -12,3 +12,3 @@ func main() {",
            "-  legacy := runLegacy()",
            "+  updated := runUpdated()",
            " }",
          ].join("\n"),
          legacy_anchor_ids: [],
        },
      ],
    );

    const html = renderToStaticMarkup(
      <ConversationContentCards
        blocks={blocks}
        t={t}
        visibility={{ result: true }}
      />,
    );

    expect(html).toContain('data-result-summary="file-change"');
    expect(html).toContain('data-diff-summary-file="cli/cmd/conversation.go"');
    expect(html).not.toContain('data-conversation-diff="unified"');
    expect(html).not.toContain("data-result-format=");
  });

  it("hides successful result cards instead of rendering contentless status summaries", () => {
    const html = renderToStaticMarkup(
      <ConversationContentCards
        blocks={buildConversationContentBlocks(
          [],
          [
            {
              node_id: "conversation-part-success-result",
              part_id: "conversation-part-success-result",
              adapter_id: "opencode",
              kind: "opencode.result",
              semantic_role: "result",
              renderer: "terminal_output",
              role: "tool",
              body: "large stdout that should stay out of the result card",
              status: "completed",
              exit_code: 0,
              legacy_anchor_ids: [],
            },
          ],
        )}
        t={t}
        visibility={{ result: true }}
      />,
    );

    expect(html).not.toContain('data-content-type="result"');
    expect(html).not.toContain('data-result-summary="success"');
  });

  it("retains failure diagnostics when a result part failed", () => {
    const html = renderToStaticMarkup(
      <ConversationContentCards
        blocks={buildConversationContentBlocks(
          [],
          [
            {
              node_id: "conversation-part-failed-result",
              part_id: "conversation-part-failed-result",
              adapter_id: "antigravity",
              kind: "antigravity.result",
              semantic_role: "result",
              renderer: "terminal_output",
              role: "tool",
              body: "Error: command failed with exit code 1",
              status: "failed",
              exit_code: 1,
              legacy_anchor_ids: [],
            },
          ],
        )}
        t={t}
        visibility={{ result: true }}
      />,
    );

    expect(html).toContain('data-result-summary="failure"');
    expect(html).toContain("失败");
    expect(html).toContain("退出码 1");
    expect(html).toContain("Error: command failed with exit code 1");
  });

  it("hides multi-line successful antigravity tool results to prevent contentless cards with only status and line count", () => {
    const antigravityOutput = Array.from(
      { length: 26 },
      (_, i) => `Downloaded line ${i + 1}`,
    ).join("\n");
    const html = renderToStaticMarkup(
      <ConversationContentCards
        blocks={buildConversationContentBlocks(
          [],
          [
            {
              node_id: "conversation-part-5a28a4dc",
              part_id: "conversation-part-5a28a4dc",
              adapter_id: "antigravity",
              kind: "antigravity.result",
              semantic_role: "result",
              renderer: "terminal_output",
              role: "tool",
              body: antigravityOutput,
              status: "success",
              exit_code: 0,
              legacy_anchor_ids: [],
            },
          ],
        )}
        t={t}
        visibility={{ result: true }}
      />,
    );

    expect(html).not.toContain('data-content-type="result"');
    expect(html).not.toContain('data-result-summary="success"');
    expect(html).not.toContain("5a28a4dc");
    expect(html).not.toContain("26");
  });

  it("hides placeholder-only successful result cards", () => {
    const html = renderToStaticMarkup(
      <ConversationContentCards
        blocks={buildConversationContentBlocks(
          [],
          [
            {
              node_id: "conversation-part-empty-object-result",
              part_id: "conversation-part-empty-object-result",
              adapter_id: "codex",
              kind: "codex.result",
              semantic_role: "result",
              renderer: "terminal_output",
              role: "tool",
              body: "{}",
              status: "completed",
              exit_code: 0,
              legacy_anchor_ids: [],
            },
          ],
        )}
        t={t}
        visibility={{ result: true }}
      />,
    );

    expect(html).not.toContain('data-content-type="result"');
    expect(html).not.toContain('data-result-summary="success"');
  });

  it("shows successful execution state on the Command card and hides its empty Result", () => {
    const html = renderToStaticMarkup(
      <ConversationContentCards
        blocks={[]}
        nodes={[
          {
            type: "execution",
            turnId: "turn-1",
            sourceExecutionId: "call-1",
            commands: [
              {
                id: "command-1",
                type: "command",
                renderer: "command",
                role: "tool",
                text: "pnpm test",
                status: "completed",
                exitCode: 0,
              },
            ],
            results: [
              {
                id: "result-1",
                type: "result",
                renderer: "terminal_output",
                role: "tool",
                text: "",
                status: "completed",
                exitCode: 0,
              },
            ],
          },
        ]}
        t={t}
        visibility={{ command: true, result: true }}
      />,
    );

    expect(html).toContain('data-conversation-card-id="command-1"');
    expect(html).toContain("退出码 0");
    expect(html).not.toContain('data-conversation-card-id="result-1"');
    expect(html).not.toContain('data-result-summary="success"');
  });

  it("renders semantic success and failure status badges on command cards based on exitCode", () => {
    const html = renderToStaticMarkup(
      <ConversationContentCards
        blocks={[
          {
            format: "plain",
            id: "cmd-success",
            kind: "command",
            renderer: "command",
            role: "tool",
            text: "git status",
            type: "command",
            exitCode: 0,
          },
          {
            format: "plain",
            id: "cmd-failed",
            kind: "command",
            renderer: "command",
            role: "tool",
            text: "cargo test",
            type: "command",
            exitCode: 1,
          },
        ]}
        t={t}
        visibility={{ command: true }}
      />,
    );

    expect(html).toContain('data-conversation-card-id="cmd-success"');
    expect(html).toContain('data-command-status="success"');
    expect(html).toContain('data-exit-code="0"');
    expect(html).toContain('title="退出码 0"');
    expect(html).toContain("text-status-create");

    expect(html).toContain('data-conversation-card-id="cmd-failed"');
    expect(html).toContain('data-command-status="failure"');
    expect(html).toContain('data-exit-code="1"');
    expect(html).toContain('title="退出码 1"');
    expect(html).toContain("text-status-remove");
  });

  it("inserts translated content for a custom target language after opencode is available", async () => {
    const translator = vi
      .fn()
      .mockResolvedValue({ translated_text: "Ejecuta `pnpm test`." });
    const translationSaver = vi.fn().mockResolvedValue(undefined);

    render(
      <ConversationContentCards
        blocks={[
          {
            id: "part-answer-answer",
            partId: "part-answer",
            role: "assistant",
            text: "Run `pnpm test`.",
            type: "answer",
          },
        ]}
        t={t}
        translationAvailabilityChecker={async () => ({
          available: true,
          agent_id: "opencode",
          installed: true,
          error: null,
          version: "opencode 1.0.0",
        })}
        translationSaver={translationSaver}
        translationSettings={{
          customInstructions: "Translate to {targetLanguage}: {content}",
          provider: "cli",
          targetLanguage: "Spanish (Latin America)",
        }}
        translator={translator}
        visibility={{
          answer: true,
          code: true,
          command: true,
          result: true,
          tool: true,
        }}
      />,
    );

    const translateButton = await screen.findByRole("button", {
      name: "翻译回答文字为Spanish (Latin America)",
    });
    fireEvent.click(translateButton);

    await waitFor(() =>
      // Issue 407 / ADR-0031：请求不再携带实例/模型/provider，它们来自 `translation.card` 绑定。
      expect(translator).toHaveBeenCalledWith({
        customInstructions: "Translate to {targetLanguage}: {content}",
        partId: "part-answer",
        persist: true,
        recordKind: "session",
        targetLanguage: "Spanish (Latin America)",
        text: "Run `pnpm test`.",
      }),
    );
    expect(translationSaver).toHaveBeenCalledWith({
      partId: "part-answer",
      recordKind: "session",
      translatedText: "Ejecuta `pnpm test`.",
    });
    expect(
      await screen.findByText("译文 · Spanish (Latin America)"),
    ).toBeTruthy();
    expect(await screen.findByText(/Ejecuta/)).toBeTruthy();
  });

  it("starts a task, shows phase progress, keeps unrelated controls enabled, and cancels", async () => {
    const startTask = vi.fn();
    const cancelTask = vi.fn();
    render(
      <TaskTranslationHarness
        cancelTask={cancelTask}
        startTask={startTask}
        translationSaver={vi.fn()}
      />,
    );

    fireEvent.click(
      await screen.findByRole("button", { name: "翻译回答文字为简体中文" }),
    );
    await waitFor(() => expect(startTask).toHaveBeenCalledTimes(1));
    expect(
      screen.getByTestId("translation-progress-part-answer-answer").textContent,
    ).toContain("等待执行");
    expect(
      (screen.getByRole("button", { name: "其他操作" }) as HTMLButtonElement)
        .disabled,
    ).toBe(false);

    fireEvent.click(screen.getByRole("button", { name: "模拟翻译中" }));
    expect(
      screen.getByTestId("translation-progress-part-answer-answer").textContent,
    ).toContain("正在翻译");
    fireEvent.click(screen.getByRole("button", { name: "取消当前翻译" }));

    await waitFor(() => expect(cancelTask).toHaveBeenCalledWith("ai-task-1"));
    expect(
      screen.getByTestId("translation-progress-part-answer-answer").textContent,
    ).toContain("正在取消");
  });

  it("renders a successful task result without frontend write-back", async () => {
    const startTask = vi.fn();
    const translationSaver = vi.fn().mockResolvedValue(undefined);
    render(
      <TaskTranslationHarness
        cancelTask={vi.fn()}
        startTask={startTask}
        translationSaver={translationSaver}
      />,
    );

    fireEvent.click(
      await screen.findByRole("button", { name: "翻译回答文字为简体中文" }),
    );
    await screen.findByTestId("translation-progress-part-answer-answer");
    expect(startTask).toHaveBeenCalledWith(
      expect.objectContaining({
        partId: "part-answer",
        persist: true,
        recordKind: "session",
        text: "Run tests.",
      }),
    );
    fireEvent.click(screen.getByRole("button", { name: "完成任务" }));

    expect(await screen.findByText(/运行测试/)).toBeTruthy();
    expect(translationSaver).not.toHaveBeenCalled();
  });

  it("never triggers frontend translationSaver even if a task completes with a failing saver prop", async () => {
    const onTranslationError = vi.fn();
    const translationSaver = vi.fn().mockRejectedValue(new Error("disk full"));
    render(
      <TaskTranslationHarness
        cancelTask={vi.fn()}
        onTranslationError={onTranslationError}
        startTask={vi.fn()}
        translationSaver={translationSaver}
      />,
    );

    fireEvent.click(
      await screen.findByRole("button", { name: "翻译回答文字为简体中文" }),
    );
    await screen.findByTestId("translation-progress-part-answer-answer");
    fireEvent.click(screen.getByRole("button", { name: "完成任务" }));

    expect(await screen.findByText(/运行测试/)).toBeTruthy();
    expect(translationSaver).not.toHaveBeenCalled();
    expect(onTranslationError).not.toHaveBeenCalled();
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("treats cancellation as a neutral terminal state", async () => {
    render(
      <TaskTranslationHarness
        cancelTask={vi.fn()}
        startTask={vi.fn()}
        translationSaver={vi.fn()}
      />,
    );

    fireEvent.click(
      await screen.findByRole("button", { name: "翻译回答文字为简体中文" }),
    );
    await screen.findByTestId("translation-progress-part-answer-answer");
    fireEvent.click(screen.getByRole("button", { name: "任务已取消" }));

    await waitFor(() => {
      expect(
        screen.queryByTestId("translation-progress-part-answer-answer"),
      ).toBeNull();
    });
    expect(screen.queryByRole("alert")).toBeNull();
    expect(
      (
        screen.getByRole("button", {
          name: "翻译回答文字为简体中文",
        }) as HTMLButtonElement
      ).disabled,
    ).toBe(false);
  });

  it("does not cancel a running task when the card page unmounts", async () => {
    const cancelTask = vi.fn();
    const view = render(
      <TaskTranslationHarness
        cancelTask={cancelTask}
        startTask={vi.fn()}
        translationSaver={vi.fn()}
      />,
    );

    fireEvent.click(
      await screen.findByRole("button", { name: "翻译回答文字为简体中文" }),
    );
    await screen.findByTestId("translation-progress-part-answer-answer");
    view.unmount();

    expect(cancelTask).not.toHaveBeenCalled();
  });

  it("renders saved translated text from the content part", () => {
    const blocks = buildConversationContentBlocks([
      {
        id: "part-answer",
        turn_id: "turn-1",
        part_index: 0,
        role: "assistant",
        kind: "text",
        text: "Run `pnpm test`.",
        translated_text: "运行 `pnpm test`。",
        content_card: {
          schema_version: 1,
          kind: "answer",
          renderer: "markdown",
        },
      },
    ]);

    render(
      <ConversationContentCards
        blocks={blocks}
        t={t}
        translationAvailabilityChecker={async () => ({
          available: false,
          agent_id: "opencode",
          installed: true,
          error: "not found",
          version: null,
        })}
        visibility={{
          answer: true,
          code: true,
          command: true,
          result: true,
          tool: true,
        }}
      />,
    );

    expect(screen.getByText("译文 · 简体中文")).toBeTruthy();
    expect(screen.getByText(/运行/)).toBeTruthy();
  });

  it("enables translation after StrictMode replays the availability effect", async () => {
    const availabilityChecker = vi.fn().mockResolvedValue({
      available: true,
      error: null,
      version: "opencode 1.0.0",
    });

    render(
      <StrictMode>
        <ConversationContentCards
          blocks={[
            {
              id: "part-answer-answer",
              partId: "part-answer",
              role: "assistant",
              text: "Run `pnpm test`.",
              type: "answer",
            },
          ]}
          t={t}
          translationAvailabilityChecker={availabilityChecker}
          visibility={{
            answer: true,
            code: true,
            command: true,
            result: true,
            tool: true,
          }}
        />
      </StrictMode>,
    );

    const translateButton = await screen.findByRole("button", {
      name: "翻译回答文字为简体中文",
    });

    expect((translateButton as HTMLButtonElement).disabled).toBe(false);
  });

  it("disables translation when opencode is unavailable", async () => {
    render(
      <ConversationContentCards
        blocks={[
          {
            id: "part-answer-answer",
            partId: "part-answer",
            role: "assistant",
            text: "Run tests.",
            type: "answer",
          },
        ]}
        t={t}
        translationAvailabilityChecker={async () => ({
          available: false,
          agent_id: "opencode",
          installed: true,
          error: "not found",
          version: null,
        })}
        visibility={{
          answer: true,
          code: true,
          command: true,
          result: true,
          tool: true,
        }}
      />,
    );

    const translateButton = await screen.findByRole("button", {
      name: "翻译服务不可用，无法翻译",
    });
    expect((translateButton as HTMLButtonElement).disabled).toBe(true);
  });

  it("renders a single ambient card as a compact_action capsule", () => {
    const block: ConversationContentBlock = {
      id: "part-ambient-1",
      partId: "part-1",
      role: "tool",
      type: "tool",
      kind: "antigravity.ambient",
      renderer: "compact_action",
      text: "view_file: src/main.rs",
      signal: "ambient",
      status: "completed",
    };

    render(
      <ConversationContentCards
        blocks={[block]}
        t={t}
        visibility={{
          answer: true,
          code: true,
          command: true,
          result: true,
          tool: true,
        }}
      />,
    );

    const compactCard = document.querySelector(
      '[data-content-type="compact_action"]',
    );
    expect(compactCard).not.toBeNull();
    expect(screen.getByText("view_file")).toBeDefined();
    expect(screen.getByText("src/main.rs")).toBeDefined();
    expect(screen.getByTitle("Success")).toBeDefined();
  });

  it("renders a subagent card with agent role, task, and status using subagent_tree renderer", () => {
    const block: ConversationContentBlock = {
      id: "part-subagent-1",
      partId: "part-1",
      role: "assistant",
      type: "subagent",
      kind: "antigravity.subagent",
      renderer: "subagent_tree",
      text: JSON.stringify({
        agent_role: "Codebase Researcher",
        task: "Analyze repository layout",
        status: "invoked",
        child_session_id: "sub-session-42",
      }),
      status: "invoked",
    };

    const { container } = render(
      <ConversationContentCards
        blocks={[block]}
        t={t}
        visibility={{
          answer: true,
          code: true,
          command: true,
          result: true,
          tool: true,
          subagent: true,
        }}
      />,
    );

    expect(screen.getByText("Codebase Researcher")).toBeDefined();
    expect(screen.getByText("Analyze repository layout")).toBeDefined();
    expect(screen.getAllByText("invoked").length).toBeGreaterThanOrEqual(1);
    expect(screen.getByText("sub-sess")).toBeDefined();
    expect(container.querySelector(".bg-status-create")).not.toBeNull();
    expect(container.querySelector(".bg-status-success")).toBeNull();
    expect(
      screen.getByRole("button", {
        name: "复制会话短 ID sub-sess，可直接在 Agent 中使用",
      }),
    ).toBeDefined();
  });

  it("groups consecutive ambient cards into an AmbientActionGroup and allows expanding and collapsing", () => {
    const blocks: ConversationContentBlock[] = [
      {
        id: "part-ambient-1",
        partId: "part-1",
        role: "tool",
        type: "tool",
        kind: "antigravity.ambient",
        renderer: "compact_action",
        text: "view_file: src/main.rs",
        signal: "ambient",
        status: "completed",
      },
      {
        id: "part-ambient-2",
        partId: "part-2",
        role: "tool",
        type: "tool",
        kind: "antigravity.ambient",
        renderer: "compact_action",
        text: "grep_search: fn main",
        signal: "ambient",
        status: "completed",
      },
    ];

    render(
      <ConversationContentCards
        blocks={blocks}
        t={t}
        visibility={{
          answer: true,
          code: true,
          command: true,
          result: true,
          tool: true,
        }}
      />,
    );

    // Group should display aggregate count header
    expect(screen.getByText("2 次只读探查与检索")).toBeDefined();
    // Default collapsed: the individual action texts are not in DOM
    expect(screen.queryByText("src/main.rs")).toBeNull();
    expect(screen.queryByText("fn main")).toBeNull();

    // Click expand
    const expandButton = screen.getByRole("button", { name: "展开" });
    fireEvent.click(expandButton);

    // Now actions should be rendered
    expect(screen.getByText("src/main.rs")).toBeDefined();
    expect(screen.getByText("fn main")).toBeDefined();

    // Click collapse
    const collapseButton = screen.getByRole("button", { name: "收起" });
    fireEvent.click(collapseButton);

    expect(screen.queryByText("src/main.rs")).toBeNull();
    expect(screen.queryByText("fn main")).toBeNull();
  });

  it("renders Tool: read_file cards (like 86080376) as concise Read + path + line range capsules without redundant details toggle", () => {
    const block: ConversationContentBlock = {
      id: "conversation-part-860803763b539a0f",
      partId: "conversation-part-860803763b539a0f",
      role: "tool",
      type: "tool",
      kind: "antigravity.tool",
      renderer: "plain",
      text: "Tool: read_file\n\nEndLine: 150\nPath: /Users/util6/code-space/assetiweave/frontend/src/pages/conversations/ConversationsPage.tsx\nStartLine: 1",
    };

    render(
      <ConversationContentCards
        blocks={[block]}
        t={t}
        visibility={{
          answer: true,
          code: true,
          command: true,
          result: true,
          tool: true,
        }}
      />,
    );

    const compactCard = document.querySelector(
      '[data-content-type="compact_action"]',
    );
    expect(compactCard).not.toBeNull();
    expect(screen.getByText("Read")).toBeDefined();
    expect(
      screen.getByText(
        "~/code-space/assetiweave/frontend/src/pages/conversations/ConversationsPage.tsx",
      ),
    ).toBeDefined();
    expect(screen.getByText("第 1-150 行")).toBeDefined();
    expect(screen.queryByText("Tool: read_file")).toBeNull();
    // Short ID chip + Copy button only; no redundant expand details button when all args are summarized
    expect(compactCard?.querySelectorAll("button")).toHaveLength(2);
    expect(
      screen.getByRole("button", { name: "复制内容短 ID 86080376" }),
    ).toBeDefined();
  });

  it("renders start-only, JSON Read, and path:range ambient cards concisely", () => {
    const blocks: ConversationContentBlock[] = [
      {
        id: "part-read-start-only",
        role: "tool",
        type: "tool",
        kind: "antigravity.tool",
        renderer: "plain",
        text: "Tool: view_file\n\nAbsolutePath: /Users/util6/repo/src/lib.rs\nStartLine: 25",
      },
      {
        id: "part-read-json",
        role: "tool",
        type: "tool",
        kind: "claude-code.tool",
        renderer: "plain",
        text: 'Tool: Read\n\n{"file_path":"/Users/util6/repo/src/main.rs","offset":10,"limit":21}',
      },
      {
        id: "part-read-cmd",
        role: "tool",
        type: "command",
        kind: "claude-code.command",
        renderer: "command",
        signal: "ambient",
        commandLabel: "Read",
        text: "/Users/util6/repo/src/app.ts:5-40",
      },
    ];

    render(
      <ConversationContentCards
        activeBlockId="part-read-json"
        blocks={blocks}
        t={t}
        visibility={{
          answer: true,
          code: true,
          command: true,
          result: true,
          tool: true,
        }}
      />,
    );

    // Auto-expanded because activeBlockId targets a card inside the group
    expect(screen.getAllByText("Read")).toHaveLength(3);
    expect(screen.getByText("~/repo/src/lib.rs")).toBeDefined();
    expect(screen.getByText("第 25 行起")).toBeDefined();
    expect(screen.getByText("~/repo/src/main.rs")).toBeDefined();
    expect(screen.getByText("第 10-30 行")).toBeDefined();
    expect(screen.getByText("~/repo/src/app.ts")).toBeDefined();
    expect(screen.getByText("第 5-40 行")).toBeDefined();
    const highlighted = document.querySelector(
      '[data-conversation-card-id="part-read-json"]',
    );
    expect(highlighted?.className).toContain("ring-2");
  });

  it("keeps non-read Tool blocks like edit_file and delete_file as standard cards", () => {
    const blocks: ConversationContentBlock[] = [
      {
        id: "part-edit",
        role: "tool",
        type: "tool",
        kind: "antigravity.tool",
        renderer: "plain",
        text: "Tool: edit_file\n\nPath: /Users/util6/repo/a.ts\nTarget: foo\nReplacement: bar",
      },
      {
        id: "part-delete",
        role: "tool",
        type: "tool",
        kind: "antigravity.tool",
        renderer: "plain",
        text: "Tool: delete_file\n\nPath: /Users/util6/repo/b.ts",
      },
    ];

    render(
      <ConversationContentCards
        blocks={blocks}
        t={t}
        visibility={{
          answer: true,
          code: true,
          command: true,
          result: true,
          tool: true,
        }}
      />,
    );

    expect(
      document.querySelector('[data-content-type="compact_action"]'),
    ).toBeNull();
    expect(
      document.querySelectorAll('[data-content-type="tool"]'),
    ).toHaveLength(2);
  });

  it("renders a multi-line antigravity.ambient batch inside one dense container and expands overflow rows", async () => {
    const blocks: ConversationContentBlock[] = [
      {
        id: "part-ambient-batch",
        role: "tool",
        type: "tool",
        kind: "antigravity.ambient",
        renderer: "compact_action",
        signal: "ambient",
        text: [
          "Read /Users/util6/repo/src/A.tsx#L65-275",
          'Search "Dialog" @ /Users/util6/repo/src',
          "List /Users/util6/repo/components",
          "Read /Users/util6/repo/src/B.tsx#L1-50",
          "Find *.test.tsx @ /Users/util6/repo/src",
        ].join("\n"),
      },
    ];

    render(
      <ConversationContentCards
        blocks={blocks}
        t={t}
        visibility={{
          answer: true,
          code: true,
          command: true,
          result: true,
          tool: true,
        }}
      />,
    );

    const cards = document.querySelectorAll(
      '[data-content-type="compact_action"]',
    );
    expect(cards).toHaveLength(1);
    expect(screen.getByText("~/repo/src/A.tsx")).toBeDefined();
    expect(screen.getByText("第 65-275 行")).toBeDefined();
    expect(screen.getByText('"Dialog" @ ~/repo/src')).toBeDefined();
    expect(screen.queryByText("*.test.tsx @ ~/repo/src")).toBeNull();

    fireEvent.click(screen.getByRole("button", { name: /\(\+1\)/ }));
    expect(screen.getByText("*.test.tsx @ ~/repo/src")).toBeDefined();
  });

  it("groups consecutive ambient cards BEFORE paginating so runs crossing item 12 stay intact", () => {
    const regularBlocks: ConversationContentBlock[] = Array.from(
      { length: 10 },
      (_, index) => ({
        id: `answer-${index}`,
        partId: `part-answer-${index}`,
        role: "assistant",
        type: "answer",
        kind: "assistant.answer",
        renderer: "markdown",
        text: `Regular message ${index}`,
      }),
    );
    const ambientBlocks: ConversationContentBlock[] = Array.from(
      { length: 5 },
      (_, index) => ({
        id: `ambient-${index}`,
        partId: `part-ambient-${index}`,
        role: "tool",
        type: "tool",
        kind: "antigravity.ambient",
        renderer: "compact_action",
        text: `view_file: src/file-${index}.rs`,
        signal: "ambient",
        status: "completed",
      }),
    );

    render(
      <ConversationContentCards
        blocks={[...regularBlocks, ...ambientBlocks]}
        t={t}
        visibility={{
          answer: true,
          code: true,
          command: true,
          result: true,
          tool: true,
        }}
      />,
    );

    // 10 regular + 1 ambient_group(5) = 11 groups <= 12: all render in one intact page!
    expect(screen.getByText("Regular message 9")).toBeDefined();
    expect(screen.getByText("5 次只读探查与检索")).toBeDefined();
    expect(screen.queryByRole("button", { name: "继续加载活动记录" })).toBeNull();
  });

  it("paginates by 12 grouped display items and reveals remaining groups cleanly on Load More", () => {
    const firstTwelve: ConversationContentBlock[] = Array.from(
      { length: 12 },
      (_, index) => ({
        id: `grp-answer-${index}`,
        partId: `grp-part-${index}`,
        role: "assistant",
        type: "answer",
        kind: "assistant.answer",
        renderer: "markdown",
        text: `Group card ${index}`,
      }),
    );
    const trailingAmbient: ConversationContentBlock[] = Array.from(
      { length: 3 },
      (_, index) => ({
        id: `trail-ambient-${index}`,
        partId: `trail-ambient-part-${index}`,
        role: "tool",
        type: "tool",
        kind: "antigravity.ambient",
        renderer: "compact_action",
        text: `grep_search: token-${index}`,
        signal: "ambient",
        status: "completed",
      }),
    );
    const trailingRegular: ConversationContentBlock = {
      id: "trail-regular",
      partId: "trail-regular-part",
      role: "assistant",
      type: "answer",
      kind: "assistant.answer",
      renderer: "markdown",
      text: "Final trailing card",
    };

    render(
      <ConversationContentCards
        blocks={[...firstTwelve, ...trailingAmbient, trailingRegular]}
        t={t}
        visibility={{
          answer: true,
          code: true,
          command: true,
          result: true,
          tool: true,
        }}
      />,
    );

    // Initially 12 groups shown; group 13 (ambient_group of 3) and group 14 stay behind Load More.
    expect(screen.getByText("Group card 11")).toBeDefined();
    expect(screen.queryByText("3 次只读探查与检索")).toBeNull();
    expect(screen.queryByText("Final trailing card")).toBeNull();

    const loadMoreButton = screen.getByRole("button", {
      name: "继续加载活动记录",
    });
    expect(loadMoreButton.className).toContain("rounded-xl");
    fireEvent.click(loadMoreButton);

    expect(screen.getByText("3 次只读探查与检索")).toBeDefined();
    expect(screen.getByText("Final trailing card")).toBeDefined();
  });
});

const t: Translator = (key, params) =>
  interpolate(messages.zh[key] ?? key, params);

function interpolate(template: string, params?: TranslationParams) {
  if (!params) return template;
  return template.replace(/\{\{(\w+)\}\}/g, (_, key: string) =>
    String(params[key] ?? ""),
  );
}

function commandPart(): ConversationPart {
  return {
    id: "part-command",
    turn_id: "turn-1",
    part_index: 0,
    role: "tool",
    kind: "command",
    command: "sed -n '1,120p' frontend/src/services/conversations.ts",
    status: "completed",
    exit_code: 0,
    content_card: {
      schema_version: 1,
      kind: "command",
      renderer: "command",
    },
  };
}

function resultPart(text: string): ConversationPart {
  return {
    id: "part-command",
    turn_id: "turn-1",
    part_index: 1,
    role: "tool",
    kind: "tool",
    text,
    content_card: {
      schema_version: 1,
      kind: "result",
      renderer: "plain",
    },
  };
}

function declaredPart(
  id: string,
  type: "answer" | "tool" | "command" | "code" | "result",
  text: string,
): ConversationPart {
  return {
    id,
    turn_id: "turn-1",
    part_index: 0,
    role: type === "answer" || type === "code" ? "assistant" : "tool",
    kind: type === "code" ? "code_block" : "text",
    text,
    content_card: {
      schema_version: 1,
      kind: type,
      renderer: type === "answer" || type === "code" ? "markdown" : "plain",
    },
  };
}

function projectedCard(
  id: string,
  semanticRole: "command" | "result",
  body: string,
  commandLabel?: string,
): ConversationContentBlockSeed {
  return {
    node_id: id,
    part_id: `part-${id}`,
    adapter_id: "codex",
    kind: `codex.${semanticRole}`,
    semantic_role: semanticRole,
    renderer: semanticRole === "command" ? "command" : "terminal_output",
    role: "tool",
    body,
    command_label: commandLabel,
    legacy_anchor_ids: [],
  };
}

function projectedNodeFromSeed(
  seed: ReturnType<typeof projectedCard>,
  sourceExecutionId: string | undefined,
  nodeOrder: number,
): ConversationContentNode {
  return {
    node_id: seed.node_id,
    locator: {
      turn_id: "turn-1",
      part_id: seed.part_id,
      node_order: nodeOrder,
    },
    turn_id: "turn-1",
    part_id: seed.part_id,
    turn_order: 0,
    part_order: nodeOrder,
    node_order: nodeOrder,
    node_type: seed.kind,
    semantic_role: seed.semantic_role,
    renderer: seed.renderer,
    role: seed.role,
    content: seed.body,
    language: seed.language,
    cwd: seed.cwd,
    status: seed.status,
    exit_code: seed.exit_code,
    source_execution_id: sourceExecutionId,
    command_label: seed.command_label,
    translated_content: seed.translated_body,
    legacy_anchor_ids: seed.legacy_anchor_ids,
  };
}

function TaskTranslationHarness({
  cancelTask,
  onTranslationError,
  startTask,
  translationSaver,
}: {
  cancelTask: (taskId: string) => unknown;
  onTranslationError?: (message: string) => void;
  startTask: (request: ConversationCardTranslationRequest) => unknown;
  translationSaver: (
    request: ConversationPartTranslationUpdateRequest,
  ) => Promise<void>;
}) {
  const [tasks, setTasks] = useState<TaskView[]>([]);
  const controller: ConversationTranslationTaskController = {
    tasks,
    startTranslation: async (request: ConversationCardTranslationRequest) => {
      startTask(request);
      const snapshot = aiTask("pending", null);
      setTasks([snapshot]);
      return snapshot;
    },
    cancelTask: async (taskId: string) => {
      cancelTask(taskId);
      const snapshot = aiTask("cancelling", null);
      setTasks([snapshot]);
      return snapshot;
    },
  };

  return (
    <>
      <button
        onClick={() => setTasks([aiTask("running", null)])}
        type="button"
      >
        模拟翻译中
      </button>
      <button
        onClick={() => setTasks([aiTask("succeeded", "运行测试。")])}
        type="button"
      >
        完成任务
      </button>
      <button
        onClick={() => setTasks([aiTask("canceled", null)])}
        type="button"
      >
        任务已取消
      </button>
      <button type="button">其他操作</button>
      <ConversationContentCards
        blocks={[
          {
            id: "part-answer-answer",
            partId: "part-answer",
            role: "assistant",
            text: "Run tests.",
            type: "answer",
          },
        ]}
        onTranslationError={onTranslationError}
        t={t}
        translationAvailabilityChecker={async () => ({
          available: true,
          agent_id: "opencode",
          installed: true,
          error: null,
          version: "opencode 1.0.0",
        })}
        translationSaver={translationSaver}
        translationTaskController={controller}
        visibility={{ answer: true }}
      />
    </>
  );
}

function aiTask(state: TaskView["state"], text: string | null): TaskView {
  return {
    id: "ai-task-1",
    kind: "aiexecution",
    category: "ai/translation",
    title: "翻译对话卡片",
    state,
    userVisible: false,
    stages: [
      {
        id: "translation_prepare",
        name: "准备",
        status: state === "pending" ? "pending" : "succeeded",
        metrics: [],
        failures: [],
      },
      {
        id: "translation_dispatch",
        name: "翻译",
        status:
          state === "running"
            ? "running"
            : state === "succeeded"
              ? "succeeded"
              : "pending",
        metrics: [],
        failures: [],
      },
      {
        id: "translation_commit",
        name: "写入",
        status: state === "succeeded" ? "succeeded" : "pending",
        metrics: [],
        failures: [],
      },
    ],
    metrics: [],
    failures: [],
    result: text ? { translated_text: text, persisted: true } : null,
    capabilities: { cancellable: true, retryable: false, clearable: true },
    revision: state === "pending" ? 1 : 2,
  };
}
