/* @vitest-environment jsdom */

import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { Profiler, useState, type ComponentProps } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  ConversationContentCards as ProductionConversationContentCards,
  buildConversationContentBlocks,
  buildConversationDisplayNodesFromBlocks,
  type ConversationContentBlock,
  type ConversationContentVisibility,
} from "../../components/conversations/ConversationContentCards";
import {
  ConversationBackgroundTaskIndicator,
  ConversationContentFilter,
} from "../../components/conversations/ConversationToolbarControls";
import { ConversationImportDialog } from "../../components/conversations/ConversationImportDialog";
import { DebouncedToolbarSearch } from "../../components/common/DataToolbar";
import { I18nProvider } from "../../i18n/I18nProvider";
import type { Translator } from "../../i18n/I18nProvider";
import { messages, type TranslationParams } from "../../i18n/messages";
import { DEFAULT_CONVERSATION_CONTENT_CARD_COLORS } from "../../store/settings/settingsSchema";
import * as conversationCommandProjectionService from "../../services/conversationCommandProjection";
import type {
  AppShortcut,
  ConversationAdapter,
  ConversationContentNode,
  ConversationQuestionDetail,
  ConversationSearchHit,
  ConversationSessionDetail,
} from "../../types";
import {
  AppSessionBrowser,
  ConversationContentSearchResults,
  conversationContentTypesForQuestions,
  groupConversationSessionsByApp,
  ConversationExportDialog,
  loadAllConversationSessionPages,
  MarkdownContent,
  QuestionPreview,
  SessionQuestionWorkspace,
  preferredConversationQuestionId,
  resolveConversationNavigationTarget,
} from "./ConversationsPage";

beforeEach(() => {
  vi.stubGlobal("localStorage", createMockLocalStorage());
});

afterEach(() => {
  cleanup();
  globalThis.localStorage?.clear();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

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

describe("MarkdownContent", () => {
  it("renders markdown headings, lists, inline code, strong text, and code fences", () => {
    const html = renderToStaticMarkup(
      <MarkdownContent
        value={[
          "# Question summary",
          "",
          "Use `conversation.sync` with **dry run** first.",
          "",
          "- Session",
          "- Question",
          "",
          "```sh",
          "assetiweave-cli conversation sync --dry-run",
          "```",
        ].join("\n")}
      />,
    );

    expect(html).toContain("Question summary");
    expect(html).toContain("<code");
    expect(html).toContain("conversation.sync");
    expect(html).toContain("<strong");
    expect(html).toContain("dry run");
    expect(html).toContain("<li>Session</li>");
    expect(html).toContain("assetiweave-cli conversation sync --dry-run");
  });

  it("renders markdown tables and mermaid diagrams", () => {
    const html = renderToStaticMarkup(
      <MarkdownContent
        value={[
          "| 阶段 | 状态 |",
          "| --- | --- |",
          "| 导入 | 完成 |",
          "| 渲染 | 等待 |",
          "",
          "```mermaid",
          "flowchart TD",
          "  A[导入] --> B[渲染]",
          "```",
        ].join("\n")}
      />,
    );

    expect(html).toContain("<table");
    expect(html).toContain("<th");
    expect(html).toContain("阶段");
    expect(html).toContain("<td");
    expect(html).toContain("完成");
    expect(html).toContain('data-mermaid-diagram="true"');
    expect(html).toContain("flowchart TD");
  });

  it("renders diff and patch fences as unified code changes", () => {
    const html = renderToStaticMarkup(
      <MarkdownContent
        value={[
          "```diff",
          "diff --git a/frontend/src/App.tsx b/frontend/src/App.tsx",
          "--- a/frontend/src/App.tsx",
          "+++ b/frontend/src/App.tsx",
          "@@ -10,2 +10,2 @@ export function App() {",
          "-  return <OldView />;",
          "+  return <NewView />;",
          " }",
          "```",
          "",
          "```patch",
          "@@ -1 +1 @@",
          "-before",
          "+after",
          "```",
        ].join("\n")}
      />,
    );

    expect(html.match(/data-conversation-diff="unified"/g)).toHaveLength(2);
    expect(html).toContain('data-diff-file="frontend/src/App.tsx"');
    expect(html).toContain("diff-code-delete");
    expect(html).toContain("diff-code-insert");
    expect(html).toContain("OldView");
    expect(html).toContain("NewView");
    expect(html).not.toContain("<code>diff --git");
  });

  it("keeps truncated multi-file diff sections isolated", () => {
    const html = renderToStaticMarkup(
      <MarkdownContent
        value={[
          "```diff",
          "diff --git a/src/first.ts b/src/first.ts",
          "--- a/src/first.ts",
          "+++ b/src/first.ts",
          "@@ -1,8 +1,8 @@",
          "-before",
          "+after",
          "diff --git a/src/second.ts b/src/second.ts",
          "--- a/src/second.ts",
          "+++ b/src/second.ts",
          "@@ -1 +1 @@",
          "-old",
          "+new",
          "```",
        ].join("\n")}
      />,
    );

    const secondFileIndex = html.indexOf('data-diff-file="src/second.ts"');
    expect(secondFileIndex).toBeGreaterThan(0);
    expect(html.slice(0, secondFileIndex)).not.toContain("diff --git");
    expect(html.match(/diff-code-delete/g)).toHaveLength(2);
    expect(html.match(/diff-code-insert/g)).toHaveLength(2);
  });

  it("normalizes escaped OpenCode markdown text before rendering", () => {
    const html = renderToStaticMarkup(
      <MarkdownContent
        value={[
          "| 管理费率 | 1\\.20%（前端） | 托管费率 | 0\\.20% |\\n| 业绩比较基准 | 沪深300指数收益率\\*95%+活期存款利率（税后）\\*5% | 跟踪标的 | 沪深300指数 |",
          "\\n\\n什么是保本基金的保本模式？ [详情]\\n(http://help.1234567.com.cn/question_795.html)",
          "\\n\\n#### 投资目标\\n本基金为指数增强型股票基金，追求超越业绩比较基准的投资回报。",
          "\\n\\n- 内地依法发行上市的股票\\n- 存托凭证",
        ].join("")}
      />,
    );

    expect(html).toContain("<table");
    expect(html).toContain("管理费率");
    expect(html).toContain("1.20%（前端）");
    expect(html).toContain("沪深300指数收益率*95%+活期存款利率（税后）*5%");
    expect(html).toContain(
      'href="http://help.1234567.com.cn/question_795.html"',
    );
    expect(html).toContain("投资目标");
    expect(html).toContain("<li>内地依法发行上市的股票</li>");
    expect(html).not.toContain("\\n");
    expect(html).not.toContain("\\*");
    expect(html).not.toContain("\\.");
  });

  it("renders inline and display LaTeX math in markdown previews", () => {
    const html = renderToStaticMarkup(
      <MarkdownContent
        value={[
          "Inline math supports \\(\\alpha + \\beta\\) and $E=mc^2$.",
          "",
          "$$",
          "\\frac{a}{b} = c",
          "$$",
          "",
          "\\[",
          "\\int_0^1 x^2 dx",
          "\\]",
        ].join("\n")}
      />,
    );

    expect(html.match(/data-latex-math="inline"/g)).toHaveLength(2);
    expect(html.match(/data-latex-math="display"/g)).toHaveLength(2);
    expect(html).toContain("katex");
    expect(html).not.toContain("\\(\\alpha");
    expect(html).not.toContain("$$");
  });

  it("renders a question-based preview with markdown parts", () => {
    const html = renderToStaticMarkup(
      <QuestionPreview
        onExport={async () => undefined}
        onPickOutputRoot={async () => null}
        outputRoot="/tmp/conversation-export"
        question={questionDetail}
        session={sessionDetail}
        setOutputRoot={vi.fn()}
        t={t}
      />,
    );

    expect(html).toContain("Conversation fixture");
    expect(html).toContain("用户问题");
    expect(html).toContain("回复与活动");
    expect(html).toContain("同步流程");
    expect(html).toContain("<li>按 Session 导入</li>");
    expect(html).toContain("assetiweave-cli conversation sync --dry-run");
  });

  it("renders one human turn with portal cards per dispatched subagent", () => {
    const question = subagentPortalFixture();
    const onOpenSubagent = vi.fn();
    const { container } = render(
      <QuestionPreview
        onExport={async () => undefined}
        onOpenSubagent={onOpenSubagent}
        onPickOutputRoot={async () => null}
        outputRoot="/tmp/conversation-export"
        question={question}
        session={{ ...sessionDetail, questions: [question] }}
        setOutputRoot={vi.fn()}
        t={t}
      />,
    );

    // 一问一轮：伪轮次不再作为独立 Turn 平铺。
    expect(
      container.querySelectorAll("[data-conversation-turn-id]"),
    ).toHaveLength(1);
    expect(
      container.querySelector('[data-conversation-turn-id="turn-root"]'),
    ).toBeTruthy();
    expect(container.textContent).not.toContain(
      "Continue following subagent execution",
    );

    // 每个派发锚点就地渲染为一张紧凑传送门卡片。
    const portals = container.querySelectorAll("[data-subagent-portal]");
    expect(portals).toHaveLength(2);
    expect(container.textContent).toContain("Explore");
    expect(container.textContent).toContain("梳理同步入口");
    expect(container.textContent).toContain("定位到三处同步入口");
    // 长篇委派 Prompt 不得平铺进父轮次正文。
    expect(container.textContent).not.toContain("请梳理同步入口，不要只列文件");
    expect(screen.getAllByRole("button", { name: /查看子会话/ })).toHaveLength(
      2,
    );

    fireEvent.click(
      screen.getByRole("button", { name: "查看子会话：梳理同步入口" }),
    );
    expect(onOpenSubagent).toHaveBeenCalledWith(
      expect.objectContaining({ childSessionId: "child-1" }),
      expect.objectContaining({ id: "turn-root" }),
    );
  });

  it("renders the parent breadcrumb and returns with the parent turn context", () => {
    const question = subagentPortalFixture();
    const onReturnToParentSession = vi.fn();
    render(
      <QuestionPreview
        onExport={async () => undefined}
        onPickOutputRoot={async () => null}
        onReturnToParentSession={onReturnToParentSession}
        outputRoot="/tmp/conversation-export"
        parentBreadcrumb={{
          agentRole: "Explore",
          parentSessionId: "conversation-session-parent",
          parentShortId: "abcdef12",
          parentTurnIndex: 0,
          parentTurnNumber: 1,
        }}
        question={question}
        session={{ ...sessionDetail, questions: [question] }}
        setOutputRoot={vi.fn()}
        t={t}
      />,
    );

    fireEvent.click(
      screen.getByRole("button", { name: "返回父会话 abcdef12 · #1" }),
    );

    expect(onReturnToParentSession).toHaveBeenCalledWith(
      expect.objectContaining({
        parentSessionId: "conversation-session-parent",
        parentTurnIndex: 0,
      }),
    );
  });

  it("keeps deep links to subagent anchors scrollable inside the parent turn", async () => {
    const question = subagentPortalFixture();
    const { container } = render(
      <QuestionPreview
        activeSearchTarget={{
          blockId: "part-anchor-node-1",
          cardType: "answer",
          questionId: question.question.id,
          sessionId: sessionDetail.session.id,
        }}
        onExport={async () => undefined}
        onPickOutputRoot={async () => null}
        outputRoot="/tmp/conversation-export"
        question={question}
        session={{ ...sessionDetail, questions: [question] }}
        setOutputRoot={vi.fn()}
        t={t}
      />,
    );

    await waitFor(() =>
      expect(
        container.querySelector(
          '[data-conversation-card-id="part-anchor-node-1"]',
        ),
      ).toBeTruthy(),
    );
  });

  it("omits project path from web record question previews", () => {
    const html = renderToStaticMarkup(
      <QuestionPreview
        onExport={async () => undefined}
        onPickOutputRoot={async () => null}
        outputRoot="/tmp/web-record-export"
        question={questionDetail}
        recordKind="web"
        session={sessionDetail}
        setOutputRoot={vi.fn()}
        t={t}
      />,
    );

    expect(html).not.toContain("code-space/assetiweave");
    expect(html).not.toContain("无项目路径");
  });

  it("selects the first question with adapter-declared content by default", () => {
    const emptyImportedQuestion: ConversationQuestionDetail = {
      question: {
        ...questionDetail.question,
        id: "empty-imported-question",
      },
      turns: [
        {
          ...questionDetail.turns[0],
          id: "empty-turn",
          prompt: "Imported context without assistant content",
        },
      ],
      question_turns: [],
      projected_content_nodes: [],
      parts: [],
    };

    expect(
      preferredConversationQuestionId(
        [emptyImportedQuestion, questionDetail],
        null,
      ),
    ).toBe(questionDetail.question.id);
    expect(
      preferredConversationQuestionId(
        [emptyImportedQuestion, questionDetail],
        emptyImportedQuestion.question.id,
      ),
    ).toBe(questionDetail.question.id);
  });

  it("renders a compact session title in the question preview header without inline path picker", () => {
    const { container } = render(
      <QuestionPreview
        onExport={async () => undefined}
        onPickOutputRoot={async () => null}
        outputRoot="/tmp/conversation-export"
        question={questionDetail}
        session={sessionDetail}
        setOutputRoot={vi.fn()}
        t={t}
      />,
    );

    expect(screen.queryByRole("button", { name: "选择导出根目录" })).toBeNull();
    expect(
      screen.getByRole("heading", { name: "Conversation fixture" }),
    ).toBeTruthy();
    expect(
      container.querySelector(".conversation-section-header"),
    ).toBeTruthy();
  });

  it("groups sessions from the app level before browsing individual sessions", () => {
    const groups = groupConversationSessionsByApp(adapters, [
      {
        ...sessionDetail.session,
        question_count: 1,
        turn_count: 2,
      },
      {
        ...sessionDetail.session,
        id: "session-2",
        adapter_id: "opencode",
        question_count: 4,
        turn_count: 7,
      },
    ]);

    expect(
      groups.map((group) => [group.app.id, group.sessions.length]),
    ).toEqual([
      ["codex", 1],
      ["opencode", 1],
      ["claude-code", 0],
    ]);
    expect(groups[0].questionCount).toBe(1);
    expect(groups[1].turnCount).toBe(7);
  });

  it("merges codebuddy and workbuddy into a single unified codebuddy app group with combined sessions", () => {
    const mixedAdapters = [
      {
        id: "codebuddy",
        name: "CodeBuddy",
        kind: "external" as const,
        version: "1.1.0",
        enabled: true,
        trust_state: "built_in" as const,
        capabilities: ["read_session" as const],
        input_kinds: ["directory" as const],
        created_at: "2026-10-03T00:00:00Z",
        updated_at: "2026-10-03T00:00:00Z",
        card_kinds: [],
      },
      {
        id: "workbuddy",
        name: "WorkBuddy",
        kind: "external" as const,
        version: "1.1.0",
        enabled: true,
        trust_state: "built_in" as const,
        capabilities: ["read_session" as const],
        input_kinds: ["directory" as const],
        created_at: "2026-10-03T00:00:00Z",
        updated_at: "2026-10-03T00:00:00Z",
        card_kinds: [],
      },
    ];

    const groups = groupConversationSessionsByApp(mixedAdapters, [
      {
        ...sessionDetail.session,
        id: "cb-cli-1",
        adapter_id: "codebuddy",
        execution_origin: "codebuddy-cli",
        question_count: 1,
        turn_count: 2,
      },
      {
        ...sessionDetail.session,
        id: "wb-gui-1",
        adapter_id: "workbuddy",
        execution_origin: "workbuddy",
        question_count: 3,
        turn_count: 4,
      },
    ]);

    expect(groups.length).toBe(1);
    expect(groups[0].app).toEqual({
      appKind: "codebuddy",
      id: "codebuddy",
      name: "CodeBuddy",
    });
    expect(groups[0].sessions.map((s) => s.id)).toEqual([
      "cb-cli-1",
      "wb-gui-1",
    ]);
    expect(groups[0].questionCount).toBe(4);
    expect(groups[0].turnCount).toBe(6);
  });

  it("filters unmatched orphan sessions according to recordKind", () => {
    const groups = groupConversationSessionsByApp(
      [],
      [
        {
          ...sessionDetail.session,
          id: "session-app",
          adapter_id: "custom-app",
          question_count: 1,
          turn_count: 1,
        },
        {
          ...sessionDetail.session,
          id: "session-web",
          adapter_id: "custom-web",
          question_count: 1,
          turn_count: 1,
        },
      ],
      "session",
    );
    expect(groups.map((g) => g.app.id)).toEqual(["custom-app"]);

    const webGroups = groupConversationSessionsByApp(
      [],
      [
        {
          ...sessionDetail.session,
          id: "session-app",
          adapter_id: "custom-app",
          question_count: 1,
          turn_count: 1,
        },
        {
          ...sessionDetail.session,
          id: "session-web",
          adapter_id: "custom-web",
          question_count: 1,
          turn_count: 1,
        },
      ],
      "web",
    );
    expect(webGroups.map((g) => g.app.id)).toEqual(["custom-web"]);
  });

  it("groups app sessions by project folder before listing individual sessions", () => {
    const groups = groupConversationSessionsByApp(adapters, [
      {
        ...sessionDetail.session,
        id: "codex-1",
        project_path: "/Users/util6/code-space/assetiweave",
        question_count: 2,
        turn_count: 5,
      },
      {
        ...sessionDetail.session,
        id: "codex-2",
        project_path: "/Users/util6/code-space/assetiweave",
        question_count: 3,
        turn_count: 8,
      },
      {
        ...sessionDetail.session,
        id: "codex-no-project",
        project_path: null,
        question_count: 1,
        turn_count: 1,
      },
    ]);

    expect(
      groups[0].projectGroups.map((group) => [
        group.projectPath,
        group.sessions.length,
      ]),
    ).toEqual([
      ["/Users/util6/code-space/assetiweave", 2],
      [null, 1],
    ]);
    expect(groups[0].projectGroups[0].questionCount).toBe(5);
    expect(groups[0].projectGroups[0].turnCount).toBe(13);
  });

  it("loads every session page instead of only the first 100 records", async () => {
    const allSessions = Array.from({ length: 153 }, (_, index) => ({
      ...sessionDetail.session,
      id: `session-${index + 1}`,
      question_count: 1,
      turn_count: 1,
    }));
    const listSessions = vi.fn(async ({ limit = 100, offset = 0 }) =>
      allSessions.slice(offset, offset + limit),
    );

    const sessions = await loadAllConversationSessionPages(listSessions, null);

    expect(sessions).toHaveLength(153);
    expect(sessions[sessions.length - 1]?.id).toBe("session-153");
    expect(listSessions).toHaveBeenCalledTimes(2);
    expect(listSessions.mock.calls.map(([params]) => params.offset)).toEqual([
      0, 100,
    ]);
  });

  it("uses shared sticky split controls for session browsing", () => {
    const html = renderToStaticMarkup(
      <AppSessionBrowser
        appShortcuts={[]}
        columnMinWidth={300}
        groups={groupConversationSessionsByApp(adapters, [
          {
            ...sessionDetail.session,
            question_count: 1,
            turn_count: 2,
          },
        ])}
        onAppSelect={vi.fn()}
        onProjectSelect={vi.fn()}
        onSessionOpen={vi.fn()}
        selectedAppId="codex"
        selectedProjectKey="/Users/util6/code-space/assetiweave"
        t={t}
      />,
    );

    expect(html).toContain("项目文件夹");
    expect(html).toContain("code-space/assetiweave");
    expect(html).toContain("水平浏览分栏");
    expect(html).toContain('role="scrollbar"');
    expect(html).toContain("sticky bottom-0");
    expect(html).not.toContain("min-h-[620px]");
    expect(html).toContain("min-h-0 flex-1");
  });

  it("shows the session summary as separate chips", () => {
    vi.stubGlobal(
      "ResizeObserver",
      class {
        disconnect() {}
        observe() {}
        unobserve() {}
      },
    );

    render(
      <AppSessionBrowser
        appShortcuts={[]}
        columnMinWidth={300}
        groups={groupConversationSessionsByApp(adapters, [
          {
            ...sessionDetail.session,
            id: "conversation-session-abcdef1234567890abcdef1234567890",
            question_count: 1,
            turn_count: 2,
          },
        ])}
        onAppSelect={vi.fn()}
        onProjectSelect={vi.fn()}
        onSessionOpen={vi.fn()}
        selectedAppId="codex"
        selectedProjectKey="/Users/util6/code-space/assetiweave"
        t={t}
      />,
    );
    const hashId = screen.getByText("abcdef12");
    const questionChip = screen.getByText("1 个问题");

    expect(hashId.className).toContain("font-mono");
    expect(hashId.closest("button")?.getAttribute("aria-label")).toBe(
      "复制会话短 ID abcdef12，可直接在 Agent 中使用",
    );
    expect(questionChip.className).toContain("rounded-xl");
    expect(screen.getByText("2 个 Turn").className).toContain("rounded-xl");
    expect(questionChip.parentElement?.getAttribute("aria-label")).toBe(
      "1 个问题 · 2 个 Turn",
    );
    expect(screen.queryByText(/Hash ID/)).toBeNull();
    expect(screen.queryByText(/abcdef123/)).toBeNull();
  });

  it("shows app and session id chips on content search result entries", () => {
    const hit: ConversationSearchHit = {
      block_id: "part-1-answer",
      card_type: "answer",
      part_id: "part-1",
      question_id: "question-1",
      question_index: 0,
      question_title: "同步流程",
      score: 100,
      session: {
        ...sessionDetail.session,
        id: "conversation-session-abcdef1234567890abcdef1234567890",
        question_count: 1,
        turn_count: 2,
      },
      snippet: "导入后按问题预览。",
      turn_id: "turn-1",
    };

    render(
      <ConversationContentSearchResults
        appMetaById={
          new Map([["codex", { accentColor: "#10b981", name: "Codex" }]])
        }
        contentCardColors={DEFAULT_CONVERSATION_CONTENT_CARD_COLORS}
        includeQuestions={false}
        loading={false}
        onCardKindToggle={vi.fn()}
        onOpenHit={vi.fn()}
        onQuestionToggle={vi.fn()}
        onSemanticRoleToggle={vi.fn()}
        onShowAllCardTypes={vi.fn()}
        result={{
          cardKinds: ["answer"],
          semanticRoles: [],
          includeQuestions: false,
          hits: [hit],
          query: "导入",
          recordKind: "session",
          totalCount: 1,
        }}
        selectedCardKinds={["answer"]}
        selectedSemanticRoles={[]}
        t={t}
      />,
    );

    const appChip = screen
      .getAllByText("Codex")
      .find((el) => el.className.includes("rounded-md"));

    expect(appChip).toBeDefined();
    expect(appChip?.getAttribute("title")).toBeNull();
    expect(appChip?.className).toContain("truncate");
    expect(appChip?.className).toContain("rounded-md");
    expect(appChip?.getAttribute("style")).toContain("rgb(16, 185, 129)");
    expect(screen.queryByText("APP Codex")).toBeNull();
    expect(screen.getByText("abcdef12").className).toContain("font-mono");
    expect(screen.queryByText("Session abcdef12")).toBeNull();
    expect(screen.queryByText(/abcdef123/)).toBeNull();
  });

  it("renders dynamic namespaced search facets without a frontend kind whitelist", () => {
    const hit: ConversationSearchHit = {
      block_id: "part-reasoning",
      card_type: "claude-code.reasoning",
      part_id: "part-reasoning",
      question_id: "question-1",
      question_index: 0,
      question_title: "选择执行路径",
      score: 100,
      session: { ...sessionDetail.session, question_count: 1, turn_count: 1 },
      snippet: "比较两个执行路径。",
      turn_id: "turn-1",
    };

    render(
      <ConversationContentSearchResults
        contentCardColors={DEFAULT_CONVERSATION_CONTENT_CARD_COLORS}
        includeQuestions={true}
        loading={false}
        onCardKindToggle={vi.fn()}
        onOpenHit={vi.fn()}
        onQuestionToggle={vi.fn()}
        onSemanticRoleToggle={vi.fn()}
        onShowAllCardTypes={vi.fn()}
        result={{
          cardKinds: ["claude-code.reasoning"],
          semanticRoles: ["reasoning"],
          includeQuestions: true,
          hits: [hit],
          query: "路径",
          recordKind: "session",
          totalCount: 1,
        }}
        selectedCardKinds={[]}
        selectedSemanticRoles={[]}
        t={t}
      />,
    );

    expect(screen.getAllByText("Reasoning").length).toBeGreaterThan(0);
    expect(
      screen.getAllByText(
        (_, el) => el?.textContent?.trim() === "比较两个执行路径。",
      )[0],
    ).toBeTruthy();
  });

  it("omits project path UI when browsing web record sessions", () => {
    const html = renderToStaticMarkup(
      <AppSessionBrowser
        appShortcuts={[]}
        columnMinWidth={300}
        groups={groupConversationSessionsByApp(adapters, [
          {
            ...sessionDetail.session,
            id: "web-session-1",
            project_path: "/Users/util6/code-space/assetiweave",
            question_count: 1,
            turn_count: 2,
          },
        ])}
        onAppSelect={vi.fn()}
        onProjectSelect={vi.fn()}
        onSessionOpen={vi.fn()}
        recordKind="web"
        selectedAppId="codex"
        selectedProjectKey={null}
        t={t}
      />,
    );

    expect(html).not.toContain("项目文件夹");
    expect(html).not.toContain("code-space/assetiweave");
    expect(html).toContain("Conversation fixture");
  });

  it("opens sessions only from the explicit action so card text can be selected", () => {
    vi.stubGlobal(
      "ResizeObserver",
      class {
        disconnect() {}
        observe() {}
        unobserve() {}
      },
    );
    const onSessionOpen = vi.fn();

    render(
      <AppSessionBrowser
        appShortcuts={[]}
        columnMinWidth={300}
        groups={groupConversationSessionsByApp(adapters, [
          {
            ...sessionDetail.session,
            id: "conversation-session-abcdef1234567890abcdef1234567890",
            question_count: 1,
            turn_count: 2,
          },
        ])}
        onAppSelect={vi.fn()}
        onProjectSelect={vi.fn()}
        onSessionOpen={onSessionOpen}
        selectedAppId="codex"
        selectedProjectKey="/Users/util6/code-space/assetiweave"
        t={t}
      />,
    );

    fireEvent.click(screen.getByText("Conversation fixture"));
    fireEvent.click(screen.getByText("abcdef12"));
    fireEvent.click(screen.getByText("1 个问题"));

    expect(onSessionOpen).not.toHaveBeenCalled();

    fireEvent.click(
      screen.getByRole("button", { name: "打开 Session Conversation fixture" }),
    );

    expect(onSessionOpen).toHaveBeenCalledTimes(1);
    expect(onSessionOpen).toHaveBeenCalledWith(
      "conversation-session-abcdef1234567890abcdef1234567890",
    );
  });

  it("does not re-render the session browser for unrelated parent search updates", () => {
    vi.stubGlobal(
      "ResizeObserver",
      class {
        disconnect() {}
        observe() {}
        unobserve() {}
      },
    );
    const groups = groupConversationSessionsByApp(adapters, [
      {
        ...sessionDetail.session,
        question_count: 1,
        turn_count: 2,
      },
    ]);
    const onAppSelect = vi.fn();
    const onProjectSelect = vi.fn();
    const onSessionOpen = vi.fn();
    const appShortcuts: AppShortcut[] = [];
    let translateCallCount = 0;
    const countingT: Translator = (key, params) => {
      translateCallCount += 1;
      return t(key, params);
    };

    function Wrapper() {
      const [, setSearchDraft] = useState("");
      return (
        <>
          <button onClick={() => setSearchDraft("deploy")} type="button">
            Update search draft
          </button>
          <AppSessionBrowser
            appShortcuts={appShortcuts}
            columnMinWidth={300}
            groups={groups}
            onAppSelect={onAppSelect}
            onProjectSelect={onProjectSelect}
            onSessionOpen={onSessionOpen}
            selectedAppId="codex"
            selectedProjectKey="/Users/util6/code-space/assetiweave"
            t={countingT}
          />
        </>
      );
    }

    render(<Wrapper />);

    translateCallCount = 0;

    fireEvent.click(
      screen.getByRole("button", { name: "Update search draft" }),
    );

    expect(translateCallCount).toBe(0);
  });

  it("does not re-render the debounced search control during IME composition", async () => {
    vi.useFakeTimers();
    try {
      const onChange = vi.fn();
      let renderCount = 0;

      render(
        <Profiler
          id="content-search"
          onRender={() => {
            renderCount += 1;
          }}
        >
          <DebouncedToolbarSearch
            commitDelayMs={220}
            onChange={onChange}
            placeholder="Search content"
            value=""
          />
        </Profiler>,
      );

      const searchInput = screen.getByPlaceholderText(
        "Search content",
      ) as HTMLInputElement;
      renderCount = 0;

      fireEvent.compositionStart(searchInput);
      fireEvent.change(searchInput, {
        target: { value: "zhong" },
        nativeEvent: { isComposing: true },
      });

      expect(searchInput.value).toBe("zhong");
      expect(renderCount).toBe(0);

      await vi.advanceTimersByTimeAsync(1000);

      expect(onChange).not.toHaveBeenCalled();

      fireEvent.compositionEnd(searchInput, {
        data: "中",
        target: { value: "中" },
      });

      await vi.advanceTimersByTimeAsync(220);

      expect(onChange).toHaveBeenCalledWith("中");
    } finally {
      vi.useRealTimers();
    }
  });

  it("splits commands and execution results into independently filterable cards", () => {
    const blocks = buildConversationContentBlocks(questionDetail.parts);

    expect(blocks.map((block) => block.type)).toEqual([
      "answer",
      "command",
      "result",
    ]);

    const html = renderToStaticMarkup(
      <ConversationContentCards
        blocks={blocks}
        t={t}
        visibility={{
          answer: true,
          code: true,
          command: false,
          result: true,
          tool: false,
        }}
      />,
    );

    expect(html).toContain("同步流程");
    expect(html).toContain("命令执行结果");
    expect(html).toContain("tests passed");
    expect(html).not.toContain("assetiweave-cli conversation sync --dry-run");

    const commandOnlyHtml = renderToStaticMarkup(
      <ConversationContentCards
        blocks={blocks}
        t={t}
        visibility={{
          answer: false,
          code: false,
          command: true,
          result: false,
          tool: false,
        }}
      />,
    );

    expect(commandOnlyHtml).toContain(
      "assetiweave-cli conversation sync --dry-run",
    );
    expect(commandOnlyHtml).not.toContain("tests passed");
    expect(commandOnlyHtml).not.toContain("completed");
    expect(commandOnlyHtml).toContain("退出码 0");
  });

  it("copies the raw text from a content card", async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, "clipboard", {
      configurable: true,
      value: { writeText },
    });

    render(
      <ConversationContentCards
        blocks={buildConversationContentBlocks(questionDetail.parts)}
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

    fireEvent.click(screen.getByRole("button", { name: "复制命令执行" }));

    await waitFor(() =>
      expect(writeText).toHaveBeenCalledWith(
        "assetiweave-cli conversation sync --dry-run",
      ),
    );
    await waitFor(() => {
      expect(screen.getByRole("button", { name: "已复制" })).toBeTruthy();
    });
  });

  it("copies user prompt text from the user question card", async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, "clipboard", {
      configurable: true,
      value: { writeText },
    });

    render(
      <QuestionPreview
        onExport={async () => undefined}
        onPickOutputRoot={async () => null}
        outputRoot="/tmp/conversation-export"
        question={questionDetail}
        session={sessionDetail}
        setOutputRoot={vi.fn()}
        t={t}
      />,
    );

    fireEvent.click(screen.getAllByRole("button", { name: "复制用户问题" })[0]);

    await waitFor(() =>
      expect(writeText).toHaveBeenCalledWith("AssetIWeave 如何同步对话记录？"),
    );
  });

  it("renders stable card anchors for search-result navigation", () => {
    const html = renderToStaticMarkup(
      <QuestionPreview
        activeSearchTarget={{
          blockId: "part-1-node-0",
          cardType: "answer",
          questionId: "question-1",
          sessionId: "session-1",
        }}
        onExport={async () => undefined}
        onPickOutputRoot={async () => null}
        outputRoot="/tmp/conversation-export"
        question={questionDetail}
        session={sessionDetail}
        setOutputRoot={vi.fn()}
        t={t}
      />,
    );

    expect(html).toContain('id="conversation-card-turn-1-question"');
    expect(html).toContain('id="conversation-card-part-1-node-0"');
    expect(html).toContain('data-conversation-card-id="part-1-node-0"');
    expect(html).toContain("ring-2 ring-primary/70");
  });

  it("shows the derived turn fragment on the user question card", () => {
    const turnId =
      "conversation-turn-abcdef1234567890abcdef1234567890abcdef1234567890abcdef1234567890";
    const question = {
      ...questionDetail,
      turns: [{ ...questionDetail.turns[0], id: turnId }],
      parts: questionDetail.parts.map((part) => ({ ...part, turn_id: turnId })),
    };
    const html = renderToStaticMarkup(
      <QuestionPreview
        onExport={async () => undefined}
        onPickOutputRoot={async () => null}
        outputRoot="/tmp/conversation-export"
        question={question}
        session={{ ...sessionDetail, questions: [question] }}
        setOutputRoot={vi.fn()}
        t={t}
      />,
    );

    expect(html).toContain(">abcdef12<");
    expect(html).toContain(`data-conversation-card-id="${turnId}-question"`);
  });

  it.each([
    ["question", "turn-1-question"],
    ["answer", "part-1-node-0"],
    ["tool", "part-4-node-0"],
    ["command", "part-2-node-0"],
    ["code", "part-3-node-0"],
    ["result", "part-2-result-node-0"],
  ] as const)(
    "highlights the exact %s card for Memory evidence navigation",
    (_cardType, blockId) => {
      render(
        <QuestionPreview
          activeSearchTarget={{
            blockId,
            cardType: _cardType,
            questionId: richQuestionDetail.question.id,
            sessionId: sessionDetail.session.id,
          }}
          onExport={async () => undefined}
          onPickOutputRoot={async () => null}
          outputRoot="/tmp/conversation-export"
          question={richQuestionDetail}
          session={{ ...sessionDetail, questions: [richQuestionDetail] }}
          setOutputRoot={vi.fn()}
          t={t}
        />,
      );

      expect(
        document.querySelector(`[data-conversation-card-id="${blockId}"]`)
          ?.className,
      ).toContain("ring-2");
    },
  );

  it("preserves and restores line breaks in command result previews", () => {
    const html = renderToStaticMarkup(
      <ConversationContentCards
        blocks={[
          {
            id: "result-with-file-matches",
            role: "tool",
            text: [
              "Chunk ID: 5b951a",
              "Wall time: 0.0000 seconds",
              "Process exited with code 0",
              "Output:",
              "./agent-docs/feature-plans/runtime-extension-refactor/00-overview.md:69:- App 快捷入口支持真实应用图标",
              "./cli/internal/errlint/legacy_exit_test.go:23: got := summarizeBySymbol(violations)",
              './src-tauri/src/path_utils.rs:166: &["symbolic-ref", "--short"]',
            ].join("\n"),
            type: "result",
          },
        ]}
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

    expect(html).toContain("<pre");
    expect(html).toContain("whitespace-pre-wrap");
    expect(html).toContain(
      "Output:\n./agent-docs/feature-plans/runtime-extension-refactor/00-overview.md:69",
    );
    expect(html).toContain("\n./cli/internal/errlint/legacy_exit_test.go:23");
    expect(html).toContain("\n./src-tauri/src/path_utils.rs:166");
  });

  it("collapses long command result previews with an expand-all action", () => {
    render(
      <ConversationContentCards
        blocks={[
          {
            id: "long-result",
            role: "tool",
            text: ["line one", "line two", "line three", "line four"].join(
              "\n",
            ),
            type: "result",
          },
        ]}
        resultPreviewLineLimit={2}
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
      screen.getByText(
        (_content, element) =>
          element?.tagName.toLowerCase() === "code" &&
          element.textContent === "line one\nline two",
      ),
    ).toBeTruthy();
    expect(screen.queryByText(/line three/)).toBeNull();
    expect(screen.getByText("显示 2 / 4 行")).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "展开全部" }));

    expect(
      screen.getByText(
        (_content, element) =>
          element?.tagName.toLowerCase() === "code" &&
          element.textContent === "line one\nline two\nline three\nline four",
      ),
    ).toBeTruthy();
    expect(screen.getByText("显示 4 / 4 行")).toBeTruthy();
    expect(screen.getByRole("button", { name: "收起" })).toBeTruthy();
  });

  it("applies the preview collapse to every text-based card renderer", () => {
    const renderers = [
      {
        id: "answer-card",
        renderer: "markdown" as const,
        type: "answer",
        prefix: "answer",
      },
      {
        id: "tool-card",
        renderer: "plain" as const,
        type: "tool",
        prefix: "tool",
      },
      {
        id: "command-card",
        renderer: "command" as const,
        type: "command",
        prefix: "command",
      },
      {
        id: "code-card",
        renderer: "code" as const,
        type: "code",
        prefix: "code",
      },
      {
        id: "result-card",
        renderer: "terminal_output" as const,
        type: "result",
        prefix: "result",
      },
    ];
    render(
      <ConversationContentCards
        blocks={renderers.map(({ id, renderer, type, prefix }) => ({
          id,
          renderer,
          role: "assistant" as const,
          text: [
            `${prefix} one`,
            `${prefix} two`,
            `${prefix} three`,
            `${prefix} four`,
          ].join("\n"),
          type,
        }))}
        resultPreviewLineLimit={2}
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

    expect(screen.getAllByText("显示 2 / 4 行")).toHaveLength(renderers.length);
    const expandButtons = screen.getAllByRole("button", { name: "展开全部" });
    expect(expandButtons).toHaveLength(renderers.length);
    expandButtons.forEach((button) => fireEvent.click(button));

    expect(screen.getAllByText("显示 4 / 4 行")).toHaveLength(renderers.length);
    expect(screen.getAllByRole("button", { name: "收起" })).toHaveLength(
      renderers.length,
    );
  });

  it("renders switches only for card types available in the current content scope", () => {
    const visibility: ConversationContentVisibility = {
      answer: true,
      code: true,
      command: true,
      result: true,
      tool: true,
    };
    const filterHtml = renderToStaticMarkup(
      <ConversationContentFilter
        availableTypes={["answer", "code", "codex.skill"]}
        onChange={vi.fn()}
        t={t}
        visibility={visibility}
      />,
    );
    const previewHtml = renderToStaticMarkup(
      <QuestionPreview
        onExport={async () => undefined}
        onPickOutputRoot={async () => null}
        outputRoot="/tmp/conversation-export"
        question={richQuestionDetail}
        session={{ ...sessionDetail, questions: [richQuestionDetail] }}
        setOutputRoot={vi.fn()}
        t={t}
      />,
    );

    for (const label of ["回答文字", "代码", "Skill"]) {
      expect(filterHtml).toContain(label);
    }
    for (const label of ["工具调用", "命令执行", "执行结果"]) {
      expect(filterHtml).not.toContain(label);
    }
    for (const type of Object.keys(visibility)) {
      expect(previewHtml).toContain(`data-content-type="${type}"`);
    }
    expect(previewHtml).not.toContain("回答内容显示设置");
  });

  it("derives filter types from only the cards present in the selected question", () => {
    const types = conversationContentTypesForQuestions([
      {
        ...questionDetail,
        projected_content_nodes: [
          createProjectedNode({
            content: "Answer",
            nodeType: "codex.answer",
            partId: "part-answer",
            semanticRole: "answer",
            turnId: "turn-1",
          }),
          createProjectedNode({
            content: "/tmp/test-skill/SKILL.md",
            nodeType: "codex.skill",
            partId: "part-skill",
            semanticRole: "skill",
            turnId: "turn-1",
          }),
        ],
      },
    ]);

    expect(types).toEqual(["answer", "codex.skill"]);
    expect(types).not.toContain("command");
    expect(types).not.toContain("result");
  });

  it("projects all command Parts for the visible Question through one service boundary", async () => {
    const projector = vi
      .spyOn(
        conversationCommandProjectionService,
        "projectConversationCommandParts",
      )
      .mockResolvedValueOnce([
        {
          part_id: "part-2",
          schema_version: 1,
          projector_version: "shell-projector-v1",
          nodes: [
            {
              display_order: 0,
              command: "git status --short",
              command_label: "status",
            },
          ],
        },
      ]);
    render(
      <QuestionPreview
        adapterVersion="1.0.0"
        onExport={vi.fn()}
        onPickOutputRoot={async () => null}
        outputRoot="/tmp/conversation-export"
        question={questionDetail}
        session={sessionDetail}
        setOutputRoot={vi.fn()}
        t={t}
      />,
    );

    await waitFor(() =>
      expect(screen.getByText("git status --short")).toBeTruthy(),
    );
    expect(projector).toHaveBeenCalledTimes(1);
    expect(projector).toHaveBeenCalledWith({
      adapterId: "codex",
      adapterVersion: "1.0.0",
      parts: [
        {
          partId: "part-2",
          command: "assetiweave-cli conversation sync --dry-run",
          commandLabel: undefined,
        },
      ],
    });
    expect(
      document.querySelector('[data-command-label="status"]'),
    ).toBeTruthy();
  });

  it("keeps the complete raw command visible and reports a projector failure", async () => {
    vi.spyOn(
      conversationCommandProjectionService,
      "projectConversationCommandParts",
    ).mockRejectedValueOnce(new Error("projector exited"));
    const onCopyError = vi.fn();
    render(
      <QuestionPreview
        adapterVersion="1.0.0"
        onCopyError={onCopyError}
        onExport={vi.fn()}
        onPickOutputRoot={async () => null}
        outputRoot="/tmp/conversation-export"
        question={questionDetail}
        session={sessionDetail}
        setOutputRoot={vi.fn()}
        t={t}
      />,
    );

    expect(
      screen.getByText("assetiweave-cli conversation sync --dry-run"),
    ).toBeTruthy();
    await waitFor(() =>
      expect(onCopyError).toHaveBeenCalledWith(
        "命令展示解析失败，已保留原始命令：projector exited",
      ),
    );
  });

  it("reports the message from a structured Tauri projector error", async () => {
    vi.spyOn(
      conversationCommandProjectionService,
      "projectConversationCommandParts",
    ).mockRejectedValueOnce({
      code: "external_error",
      message: "An external operation failed.",
      retryable: true,
      details: null,
    });
    const onCopyError = vi.fn();
    render(
      <QuestionPreview
        adapterVersion="1.0.0"
        onCopyError={onCopyError}
        onExport={vi.fn()}
        onPickOutputRoot={async () => null}
        outputRoot="/tmp/conversation-export"
        question={questionDetail}
        session={sessionDetail}
        setOutputRoot={vi.fn()}
        t={t}
      />,
    );

    await waitFor(() =>
      expect(onCopyError).toHaveBeenCalledWith(
        "命令展示解析失败，已保留原始命令：An external operation failed.",
      ),
    );
  });

  it("renders question checkboxes for batch export selection", () => {
    const html = renderToStaticMarkup(
      <SessionQuestionWorkspace
        contentCardColors={{
          answer: "#facc15",
          code: "#60a5fa",
          command: "#f59e0b",
          result: "#34d399",
          tool: "#22c55e",
        }}
        onExport={async () => undefined}
        onPickOutputRoot={async () => null}
        onQuestionSelect={vi.fn()}
        onQuestionSelectionChange={vi.fn()}
        outputRoot="/tmp/conversation-export"
        question={richQuestionDetail}
        questions={[questionDetail, richQuestionDetail]}
        selectedQuestionId={richQuestionDetail.question.id}
        selectedQuestionIds={new Set([richQuestionDetail.question.id])}
        session={{
          ...sessionDetail,
          questions: [questionDetail, richQuestionDetail],
        }}
        setOutputRoot={vi.fn()}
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

    expect(html).toContain('type="checkbox"');
    expect(html).toContain("选择问题");
    expect(html).toContain('checked=""');
    expect(html).toContain("水平浏览分栏");
    expect(html).toContain('role="scrollbar"');
    expect(html).toContain("sticky bottom-0");
    expect(html).toContain("flex min-h-48 flex-col overflow-hidden");
    expect(html).toContain("line-clamp-2 min-w-0 break-words");
    expect(html).toContain("#1");
    expect(html).toContain("#2");
  });

  it("migrates question list and session header truncation off native title attributes", () => {
    const html = renderToStaticMarkup(
      <SessionQuestionWorkspace
        contentCardColors={{
          answer: "#facc15",
          code: "#60a5fa",
          command: "#f59e0b",
          result: "#34d399",
          tool: "#22c55e",
        }}
        onExport={async () => undefined}
        onPickOutputRoot={async () => null}
        onQuestionSelect={vi.fn()}
        onQuestionSelectionChange={vi.fn()}
        outputRoot="/tmp/conversation-export"
        question={richQuestionDetail}
        questions={[questionDetail, richQuestionDetail]}
        selectedQuestionId={richQuestionDetail.question.id}
        selectedQuestionIds={new Set()}
        session={{
          ...sessionDetail,
          session: {
            ...sessionDetail.session,
            project_path: "/Users/example/work/assetiweave",
          },
          questions: [questionDetail, richQuestionDetail],
        }}
        setOutputRoot={vi.fn()}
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

    expect(html).not.toContain(`title="${questionDetail.question.title}"`);
    expect(html).not.toContain(`title="${sessionDetail.session.title}"`);
    expect(html).not.toContain('title="/Users/example/work/assetiweave"');
    expect(html).toContain("~/work/assetiweave");
  });

  it("shows the subagent pill on a single-turn question and drills into chips", () => {
    vi.stubGlobal(
      "ResizeObserver",
      class {
        disconnect() {}
        observe() {}
        unobserve() {}
      },
    );
    const question = subagentPortalFixture();
    const onOpenSubagentSession = vi.fn();
    const { container } = render(
      <SessionQuestionWorkspace
        contentCardColors={DEFAULT_CONVERSATION_CONTENT_CARD_COLORS}
        onExport={vi.fn()}
        onOpenSubagentSession={onOpenSubagentSession}
        onPickOutputRoot={async () => null}
        onQuestionSelect={vi.fn()}
        onQuestionSelectionChange={vi.fn()}
        outputRoot="/tmp/conversation-export"
        question={question}
        questions={[question]}
        selectedQuestionId={question.question.id}
        selectedQuestionIds={new Set()}
        session={{ ...sessionDetail, questions: [question] }}
        setOutputRoot={vi.fn()}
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

    // 一问一轮：单轮问题的子代理胶囊直接挂在问题卡片上，不再出现伪轮次行。
    expect(container.querySelector("[data-turn-rail-id]")).toBeNull();
    expect(container.textContent).not.toContain(
      "Continue following subagent execution",
    );

    // 胶囊展开后是该轮派发的子代理芯片。
    fireEvent.click(screen.getByRole("button", { name: "展开 2 个子代理" }));
    expect(
      screen.getByRole("button", {
        name: "打开子代理会话：Explore 梳理同步入口",
      }),
    ).toBeTruthy();

    fireEvent.click(
      screen.getByRole("button", {
        name: "打开子代理会话：Explore 梳理同步入口",
      }),
    );
    expect(onOpenSubagentSession).toHaveBeenCalledWith(
      expect.objectContaining({
        childSessionId: "child-1",
        parentQuestionId: question.question.id,
        parentSessionId: sessionDetail.session.id,
        parentTurnId: "turn-root",
        parentTurnIndex: 0,
      }),
    );
  });

  it("returns to the parent turn after a subagent drill-down", () => {
    vi.stubGlobal(
      "ResizeObserver",
      class {
        disconnect() {}
        observe() {}
        unobserve() {}
      },
    );
    const question = subagentPortalFixture();
    const onQuestionSelect = vi.fn();
    const onFocusTurnConsumed = vi.fn();
    const { container } = render(
      <SessionQuestionWorkspace
        contentCardColors={DEFAULT_CONVERSATION_CONTENT_CARD_COLORS}
        focusTurn={{ sessionId: sessionDetail.session.id, turnIndex: 0 }}
        onExport={vi.fn()}
        onFocusTurnConsumed={onFocusTurnConsumed}
        onPickOutputRoot={async () => null}
        onQuestionSelect={onQuestionSelect}
        onQuestionSelectionChange={vi.fn()}
        outputRoot="/tmp/conversation-export"
        question={question}
        questions={[question]}
        selectedQuestionId={question.question.id}
        selectedQuestionIds={new Set()}
        session={{ ...sessionDetail, questions: [question] }}
        setOutputRoot={vi.fn()}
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

    expect(onQuestionSelect).toHaveBeenCalledWith(question.question.id);
    expect(onFocusTurnConsumed).toHaveBeenCalled();
    const renderedTurnIds = [
      ...container.querySelectorAll("[data-conversation-turn-id]"),
    ].map((node) => node.getAttribute("data-conversation-turn-id"));
    expect(renderedTurnIds).toEqual(["turn-root"]);
  });

  it("renders structured loading surfaces before a session detail arrives", () => {
    const html = renderToStaticMarkup(
      <SessionQuestionWorkspace
        contentCardColors={DEFAULT_CONVERSATION_CONTENT_CARD_COLORS}
        onExport={vi.fn()}
        onPickOutputRoot={async () => null}
        onQuestionSelect={vi.fn()}
        onQuestionSelectionChange={vi.fn()}
        outputRoot="/tmp/conversation-export"
        question={null}
        questions={[]}
        selectedQuestionId={null}
        selectedQuestionIds={new Set()}
        session={null}
        setOutputRoot={vi.fn()}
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

    expect(html).toContain('aria-busy="true"');
    expect(html).toContain("app-skeleton-root");
    expect((html.match(/role=\"status\"/g) ?? []).length).toBe(2);
    expect(html).toContain("正在准备 Markdown 预览...");
    expect(html).not.toContain("border-dashed");
  });

  it("uses a calm selection state after the session is ready", () => {
    const html = renderToStaticMarkup(
      <SessionQuestionWorkspace
        contentCardColors={DEFAULT_CONVERSATION_CONTENT_CARD_COLORS}
        onExport={vi.fn()}
        onPickOutputRoot={async () => null}
        onQuestionSelect={vi.fn()}
        onQuestionSelectionChange={vi.fn()}
        outputRoot="/tmp/conversation-export"
        question={null}
        questions={[]}
        selectedQuestionId={null}
        selectedQuestionIds={new Set()}
        session={{ ...sessionDetail, questions: [] }}
        setOutputRoot={vi.fn()}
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

    expect(html).toContain("conversation-selection-state");
    expect(html).toContain("选择一个问题以查看 Markdown 预览。");
    expect(html).not.toContain("app-skeleton-root");
  });

  it("collapses the question list so the selected question preview can use the full width", () => {
    vi.stubGlobal(
      "ResizeObserver",
      class {
        disconnect() {}
        observe() {}
        unobserve() {}
      },
    );

    render(
      <SessionQuestionWorkspace
        contentCardColors={{
          answer: "#facc15",
          code: "#60a5fa",
          command: "#f59e0b",
          result: "#34d399",
          tool: "#22c55e",
        }}
        onExport={async () => undefined}
        onPickOutputRoot={async () => null}
        onQuestionSelect={vi.fn()}
        onQuestionSelectionChange={vi.fn()}
        outputRoot="/tmp/conversation-export"
        question={questionDetail}
        questions={[questionDetail]}
        selectedQuestionId={questionDetail.question.id}
        selectedQuestionIds={new Set()}
        session={sessionDetail}
        setOutputRoot={vi.fn()}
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

    expect(screen.getByRole("heading", { name: "问题" })).toBeTruthy();
    expect(
      screen.getByRole("button", {
        name: "复制会话短 ID session-，可直接在 Agent 中使用",
      }),
    ).toBeTruthy();
    expect(
      screen.getByRole("button", { name: "预览问题 同步流程" }),
    ).toBeTruthy();
    expect(
      screen.getByRole("scrollbar", { name: "水平浏览分栏" }),
    ).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "收起问题列表" }));

    expect(screen.queryByRole("heading", { name: "问题" })).toBeNull();
    expect(screen.queryByRole("button", { name: /^复制会话短 ID/ })).toBeNull();
    expect(
      screen.queryByRole("button", { name: "预览问题 同步流程" }),
    ).toBeNull();
    expect(
      screen.queryByRole("scrollbar", { name: "水平浏览分栏" }),
    ).toBeNull();
    expect(screen.getByRole("button", { name: "展开问题列表" })).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "展开问题列表" }));

    expect(screen.getByRole("heading", { name: "问题" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "收起问题列表" })).toBeTruthy();
  });

  it("renders an export dialog that reuses content visibility controls", () => {
    const html = renderToStaticMarkup(
      <ConversationExportDialog
        availableTypes={["answer", "code"]}
        contentCardColors={{
          answer: "#facc15",
          code: "#60a5fa",
          command: "#f59e0b",
          result: "#34d399",
          tool: "#22c55e",
        }}
        exporting={false}
        mode="questions"
        onClose={vi.fn()}
        onConfirm={async () => undefined}
        onOutputRootChange={vi.fn()}
        onPickOutputRoot={async () => "/tmp/selected-export-root"}
        onVisibilityChange={vi.fn()}
        outputRoot="/tmp/conversation-export"
        questionCount={2}
        t={t}
        visibility={{
          answer: true,
          code: false,
          command: true,
          result: true,
          tool: false,
        }}
      />,
    );

    expect(html).toContain('role="dialog"');
    expect(html).toContain("导出 Markdown");
    expect(html).toContain("2 个问题");
    expect(html).toContain("/tmp/conversation-export");
    expect(html).toContain('aria-label="选择导出根目录"');
    for (const label of ["回答文字", "代码"]) {
      expect(html).toContain(label);
    }
    for (const label of ["工具调用", "命令执行", "执行结果"]) {
      expect(html).not.toContain(label);
    }
    expect(html).toContain("确认导出");
  });

  it("lets users choose the export output root from a filesystem picker", async () => {
    const onOutputRootChange = vi.fn();
    const onPickOutputRoot = vi.fn(async () => "/tmp/selected-export-root");

    render(
      <ConversationExportDialog
        availableTypes={["answer", "code", "command", "result", "tool"]}
        contentCardColors={{
          answer: "#facc15",
          code: "#60a5fa",
          command: "#f59e0b",
          result: "#34d399",
          tool: "#22c55e",
        }}
        exporting={false}
        mode="session"
        onClose={vi.fn()}
        onConfirm={async () => undefined}
        onOutputRootChange={onOutputRootChange}
        onPickOutputRoot={onPickOutputRoot}
        onVisibilityChange={vi.fn()}
        outputRoot="/tmp/conversation-export"
        questionCount={3}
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

    const pickButton = screen.getByRole("button", { name: "选择导出根目录" });
    expect(pickButton.textContent).toBe("");

    fireEvent.click(pickButton);

    await waitFor(() => {
      expect(onPickOutputRoot).toHaveBeenCalledTimes(1);
      expect(onOutputRootChange).toHaveBeenCalledWith(
        "/tmp/selected-export-root",
      );
    });
  });

  it("opens directly on the script market without an import form", async () => {
    localStorage.setItem("assetiweave.locale", "zh");

    render(
      <I18nProvider>
        <ConversationImportDialog onClose={vi.fn()} recordKind="web" />
      </I18nProvider>,
    );

    expect(
      screen.getByText(
        "需要解析器时可从市场注册（下载并安装）；卸载只停止后续同步并保留插件文件与历史记录。",
      ),
    ).toBeTruthy();
    expect(screen.queryByRole("tab", { name: "导入表单" })).toBeNull();
    expect(screen.queryByLabelText("插件 manifest")).toBeNull();
    expect(screen.getByRole("tab", { name: /已接入/ })).toBeTruthy();
  });

  it("renders a global background sync indicator without blocking other controls", () => {
    const html = renderToStaticMarkup(
      <ConversationBackgroundTaskIndicator
        task={{
          id: "sync-1",
          status: "running",
          source_id: null,
          adapter_id: null,
          record_kind: "web",
          dry_run: false,
          started_at: "2026-06-15T00:00:00Z",
          finished_at: null,
          result: null,
          error: null,
        }}
        t={t}
      />,
    );

    expect(html).toContain('role="status"');
    expect(html).toContain("后台同步网页记录");
    expect(html).toContain("可继续使用其他功能");
    expect(html).not.toContain("disabled");
  });
});

const now = "2026-06-05T00:00:00Z";

function createProjectedNode({
  content,
  language = null,
  legacyAnchorIds = [],
  nodeId,
  nodeType,
  partId,
  semanticRole,
  turnId,
}: {
  content: string;
  language?: string | null;
  legacyAnchorIds?: string[];
  nodeId?: string;
  nodeType: string;
  partId: string;
  semanticRole: string;
  turnId: string;
}): ConversationContentNode {
  const resolvedNodeId = nodeId ?? `${partId}-node-0`;
  const role =
    semanticRole === "command" ||
    semanticRole === "result" ||
    semanticRole === "tool"
      ? "tool"
      : "assistant";
  const renderer =
    semanticRole === "command"
      ? "command"
      : semanticRole === "result"
        ? "terminal_output"
        : semanticRole === "code"
          ? "code"
          : "markdown";
  return {
    node_id: resolvedNodeId,
    locator: {
      question_id: "question-1",
      turn_id: turnId,
      part_id: partId,
      node_order: 0,
    },
    question_id: "question-1",
    turn_id: turnId,
    part_id: partId,
    turn_order: turnId === "turn-1" ? 0 : 1,
    part_order: 0,
    node_order: 0,
    node_type: nodeType,
    semantic_role: semanticRole,
    renderer,
    role,
    content,
    language,
    cwd: null,
    status: null,
    exit_code: null,
    source_execution_id: null,
    command_label: null,
    translated_content: null,
    legacy_anchor_ids: legacyAnchorIds,
  };
}

const t: Translator = (key, params) =>
  interpolate(messages.zh[key] ?? key, params);

function interpolate(template: string, params?: TranslationParams) {
  if (!params) return template;
  return template.replace(/\{\{(\w+)\}\}/g, (_, key: string) =>
    String(params[key] ?? ""),
  );
}

function createMockLocalStorage(): Storage {
  const values = new Map<string, string>();
  return {
    get length() {
      return values.size;
    },
    clear: vi.fn(() => values.clear()),
    getItem: vi.fn((key: string) => values.get(key) ?? null),
    key: vi.fn((index: number) => Array.from(values.keys())[index] ?? null),
    removeItem: vi.fn((key: string) => {
      values.delete(key);
    }),
    setItem: vi.fn((key: string, value: string) => {
      values.set(key, value);
    }),
  };
}

describe("conversation navigation compatibility", () => {
  it("resolves a legacy type anchor to the stable namespaced card id", () => {
    const namespaced: ConversationSessionDetail = {
      ...sessionDetail,
      questions: [
        {
          ...questionDetail,
          projected_content_nodes: [
            createProjectedNode({
              content: "Visible answer",
              legacyAnchorIds: ["part-1-claude-code.answer", "part-1-answer"],
              nodeId: "part-1",
              nodeType: "claude-code.answer",
              partId: "part-1",
              semanticRole: "answer",
              turnId: "turn-1",
            }),
          ],
        },
      ],
    };

    expect(
      resolveConversationNavigationTarget(namespaced, {
        blockId: "part-1-answer",
        nonce: "legacy-anchor",
        questionId: "question-1",
        recordKind: "session",
        sessionId: "session-1",
      }),
    ).toMatchObject({
      blockFound: true,
      blockId: "part-1",
      cardType: "claude-code.answer",
    });
  });
});

/**
 * ADR-0022 形态的父会话：1 个人类轮次 + 2 个内联子代理委派锚点。
 * 锚点元数据全部内联在父会话详情里，渲染时不需要任何子会话请求。
 */
function subagentPortalFixture(): ConversationQuestionDetail {
  const anchors = [
    {
      agentRole: "Explore",
      childSessionId: "child-1",
      nodeId: "part-anchor-node-1",
      partId: "part-anchor-1",
      summary: "定位到三处同步入口",
      title: "梳理同步入口",
    },
    {
      agentRole: "Coder",
      childSessionId: "child-2",
      nodeId: "part-anchor-node-2",
      partId: "part-anchor-2",
      summary: "补充了缺失索引",
      title: "补齐索引",
    },
  ];

  const turn = {
    id: "turn-root",
    session_id: "session-1",
    turn_index: 0,
    prompt: "帮我梳理同步链路",
    started_at: now,
    imported_at: now,
    process: JSON.stringify({
      items: anchors.map((anchor, index) => ({
        content: anchor.childSessionId,
        kind: "subagent",
        label: anchor.title,
        seq: index + 1,
        status: "completed",
        summary: anchor.summary,
      })),
    }),
  };

  return {
    question: {
      id: "question-tree",
      session_id: "session-1",
      title: "子代理委派",
      created_at: now,
      updated_at: now,
    },
    turns: [
      turn,
      // 存量伪轮次：即便后端还留着 subagent / continuation 行，左栏也只按人类轮次计数。
      {
        ...turn,
        id: "turn-legacy-subagent",
        parent_turn_id: "turn-root",
        prompt: "Continue following subagent execution",
        turn_index: 1,
        turn_kind: "subagent" as const,
      },
      {
        ...turn,
        id: "turn-legacy-continuation",
        prompt: "Continue following subagent execution",
        turn_index: 2,
        turn_kind: "continuation" as const,
      },
    ],
    parts: [
      {
        id: "part-root-answer",
        turn_id: "turn-root",
        part_index: 0,
        role: "assistant",
        kind: "text",
        text: "同步链路已梳理完毕。",
        content_card: {
          kind: "answer",
          renderer: "markdown",
          schema_version: 1,
          semantic_role: "answer",
        },
      },
      ...anchors.map((anchor, index) => ({
        id: anchor.partId,
        turn_id: "turn-root",
        part_index: index + 1,
        role: "assistant" as const,
        kind: "subagent" as const,
        // 委派 Prompt 很长，但传送门卡片绝不展开它。
        text: `请梳理同步入口，不要只列文件。${"补充上下文。".repeat(40)}`,
        metadata_json: JSON.stringify({
          agent_role: anchor.agentRole,
          child_session_id: anchor.childSessionId,
          status: "completed",
          step_count: 12,
          title: anchor.title,
        }),
        content_card: {
          kind: "claude-code.subagent",
          renderer: "subagent_tree" as const,
          schema_version: 1,
          semantic_role: "subagent",
        },
      })),
    ],
    question_turns: [
      {
        question_id: "question-tree",
        turn_id: "turn-root",
        turn_order: 0,
        assignment_origin: "imported",
        assigned_at: now,
        updated_at: now,
      },
    ],
    projected_content_nodes: [
      createProjectedNode({
        content: "同步链路已梳理完毕。",
        nodeType: "answer",
        partId: "part-root-answer",
        semanticRole: "answer",
        turnId: "turn-root",
      }),
      ...anchors.map((anchor) => ({
        ...createProjectedNode({
          content: "",
          nodeType: "claude-code.subagent",
          partId: anchor.partId,
          semanticRole: "subagent",
          turnId: "turn-root",
        }),
        node_id: anchor.nodeId,
        renderer: "subagent_tree" as const,
      })),
    ],
  };
}

const questionDetail: ConversationQuestionDetail = {
  question: {
    id: "question-1",
    session_id: "session-1",
    title: "同步流程",
    created_at: now,
    updated_at: now,
  },
  turns: [
    {
      id: "turn-1",
      session_id: "session-1",
      turn_index: 0,
      prompt: "AssetIWeave 如何同步对话记录？",
      started_at: now,
      imported_at: now,
    },
    {
      id: "turn-2",
      session_id: "session-1",
      turn_index: 1,
      prompt: "继续",
      started_at: now,
      imported_at: now,
    },
  ],
  parts: [
    {
      id: "part-1",
      turn_id: "turn-1",
      part_index: 0,
      role: "assistant",
      kind: "text",
      text: ["# 同步流程", "", "- 按 Session 导入", "- 按用户问题预览"].join(
        "\n",
      ),
      content_card: {
        schema_version: 1,
        kind: "answer",
        renderer: "markdown",
      },
    },
    {
      id: "part-2",
      turn_id: "turn-2",
      part_index: 0,
      role: "tool",
      kind: "command",
      command: "assetiweave-cli conversation sync --dry-run",
      status: "completed",
      exit_code: 0,
      content_card: {
        schema_version: 1,
        kind: "command",
        renderer: "command",
      },
    },
    {
      id: "part-2-result",
      turn_id: "turn-2",
      part_index: 1,
      role: "tool",
      kind: "tool",
      text: "tests passed",
      content_card: {
        schema_version: 1,
        kind: "result",
        renderer: "plain",
      },
    },
  ],
  question_turns: [
    {
      question_id: "question-1",
      turn_id: "turn-1",
      turn_order: 0,
      assignment_origin: "auto_merged",
      assigned_at: now,
      updated_at: now,
    },
    {
      question_id: "question-1",
      turn_id: "turn-2",
      turn_order: 1,
      assignment_origin: "auto_merged",
      assigned_at: now,
      updated_at: now,
    },
  ],
  projected_content_nodes: [
    createProjectedNode({
      content: ["# 同步流程", "", "- 按 Session 导入", "- 按用户问题预览"].join(
        "\n",
      ),
      legacyAnchorIds: ["part-1-answer"],
      nodeType: "answer",
      partId: "part-1",
      semanticRole: "answer",
      turnId: "turn-1",
    }),
    createProjectedNode({
      content: "assetiweave-cli conversation sync --dry-run",
      legacyAnchorIds: ["part-2-command"],
      nodeType: "command",
      partId: "part-2",
      semanticRole: "command",
      turnId: "turn-2",
    }),
    createProjectedNode({
      content: "tests passed",
      legacyAnchorIds: ["part-2-result-result"],
      nodeType: "result",
      partId: "part-2-result",
      semanticRole: "result",
      turnId: "turn-2",
    }),
  ],
};

const richQuestionDetail: ConversationQuestionDetail = {
  ...questionDetail,
  parts: [
    ...questionDetail.parts,
    {
      id: "part-3",
      turn_id: "turn-1",
      part_index: 1,
      role: "assistant",
      kind: "code_block",
      language: "ts",
      text: "const synced = true;",
      content_card: {
        schema_version: 1,
        kind: "code",
        renderer: "code",
      },
    },
    {
      id: "part-4",
      turn_id: "turn-1",
      part_index: 2,
      role: "tool",
      kind: "tool",
      text: "Read project files",
      content_card: {
        schema_version: 1,
        kind: "tool",
        renderer: "plain",
      },
    },
  ],
  projected_content_nodes: [
    ...questionDetail.projected_content_nodes,
    createProjectedNode({
      content: "const synced = true;",
      legacyAnchorIds: ["part-3-code"],
      language: "ts",
      nodeType: "code",
      partId: "part-3",
      semanticRole: "code",
      turnId: "turn-1",
    }),
    createProjectedNode({
      content: "Read project files",
      legacyAnchorIds: ["part-4-tool"],
      nodeType: "tool",
      partId: "part-4",
      semanticRole: "tool",
      turnId: "turn-1",
    }),
  ],
};

const sessionDetail: ConversationSessionDetail = {
  session: {
    id: "session-1",
    source_id: "codex-live",
    adapter_id: "codex",
    title: "Conversation fixture",
    project_path: "/Users/util6/code-space/assetiweave",
    external_id: "session-1",
    missing: false,
    created_at: now,
    imported_at: now,
  },
  questions: [questionDetail],
};

const adapters: ConversationAdapter[] = [
  {
    id: "codex",
    name: "Codex",
    kind: "external",
    version: "1.0.0",
    enabled: true,
    manifest_path:
      "~/.assetiweave/conversation-adapters/codex/conversation-adapter.json",
    executable_path: "~/.assetiweave/conversation-adapters/codex/adapter.mjs",
    trust_state: "built_in",
    capabilities: [],
    input_kinds: ["live"],
    created_at: now,
    updated_at: now,
  },
  {
    id: "opencode",
    name: "OpenCode",
    kind: "external",
    version: "1.0.0",
    enabled: true,
    manifest_path:
      "~/.assetiweave/conversation-adapters/opencode/conversation-adapter.json",
    executable_path:
      "~/.assetiweave/conversation-adapters/opencode/adapter.mjs",
    trust_state: "built_in",
    capabilities: [],
    input_kinds: ["sqlite"],
    created_at: now,
    updated_at: now,
  },
  {
    id: "claude-code",
    name: "Claude Code",
    kind: "external",
    version: "1.0.0",
    enabled: true,
    manifest_path:
      "~/.assetiweave/conversation-adapters/claude-code/conversation-adapter.json",
    executable_path:
      "~/.assetiweave/conversation-adapters/claude-code/adapter.mjs",
    trust_state: "built_in",
    capabilities: [],
    input_kinds: ["directory"],
    created_at: now,
    updated_at: now,
  },
];
