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
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { resetWorkspaceUiStores } from "../../store/ui/resetWorkspaceUiStores";
import {
  ConversationContentCards as ProductionConversationContentCards,
  buildConversationContentBlocks,
  buildConversationDisplayNodesFromBlocks,
  type ConversationContentBlock,
  type ConversationContentVisibility,
} from "../../components/conversations/ConversationContentCards";
import { ConversationContentFilterPanelForm } from "../../components/conversations/ConversationContentFilterPanelForm";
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
  ConversationPart,
  ConversationSearchHit,
  ConversationSessionDetail,
  ConversationTurn as ConversationTurnRecord,
  ConversationTurnDetail,
} from "../../types";
import {
  AppSessionBrowser,
  ConversationContentSearchResults,
  conversationContentTypesForTurns,
  groupConversationSessionsByApp,
  ConversationExportDialog,
  MarkdownContent,
  TurnPreview,
  SessionTurnWorkspace,
  preferredConversationTurnId,
  resolveConversationNavigationTarget,
} from "./ConversationsPage";

beforeEach(() => {
  vi.stubGlobal("localStorage", createMockLocalStorage());
});

afterEach(() => {
  resetWorkspaceUiStores();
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
          "aiwc conversation sync --dry-run",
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
    expect(html).toContain("aiwc conversation sync --dry-run");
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

  it("renders a single turn preview with markdown parts", () => {
    const html = renderToStaticMarkup(
      <TurnPreview
        onExport={async () => undefined}
        onPickOutputRoot={async () => null}
        outputRoot="/tmp/conversation-export"
        turnDetail={questionDetail}
        session={sessionDetail}
        setOutputRoot={vi.fn()}
        t={t}
      />,
    );

    expect(html).toContain("Conversation fixture");
    expect(html).toContain("Prompt");
    expect(html).toContain("回复与活动");
    expect(html).toContain("同步流程");
    expect(html).toContain("<li>按 Session 导入</li>");
  });

  it("renders one human turn with portal cards per dispatched subagent", () => {
    const turnDetail = subagentPortalFixture();
    const onOpenSubagent = vi.fn();
    const { container } = render(
      <TurnPreview
        onExport={async () => undefined}
        onOpenSubagent={onOpenSubagent}
        onPickOutputRoot={async () => null}
        outputRoot="/tmp/conversation-export"
        turnDetail={turnDetail}
        session={{ ...sessionDetail, turns: [turnDetail] }}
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
    const turnDetail = subagentPortalFixture();
    const onReturnToParentSession = vi.fn();
    render(
      <TurnPreview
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
        turnDetail={turnDetail}
        session={{ ...sessionDetail, turns: [turnDetail] }}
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
    const turnDetail = subagentPortalFixture();
    const { container } = render(
      <TurnPreview
        activeHighlight={{
          txId: 1,
          sessionId: sessionDetail.session.id,
          turnId: turnDetail.turn.id,
          blockId: "part-anchor-node-1",
        }}
        onExport={async () => undefined}
        onPickOutputRoot={async () => null}
        outputRoot="/tmp/conversation-export"
        turnDetail={turnDetail}
        session={{ ...sessionDetail, turns: [turnDetail] }}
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

  it("omits project path from web record turn previews", () => {
    const html = renderToStaticMarkup(
      <TurnPreview
        onExport={async () => undefined}
        onPickOutputRoot={async () => null}
        outputRoot="/tmp/web-record-export"
        turnDetail={questionDetail}
        recordKind="web"
        session={sessionDetail}
        setOutputRoot={vi.fn()}
        t={t}
      />,
    );

    expect(html).not.toContain("code-space/assetiweave");
    expect(html).not.toContain("无项目路径");
  });

  it("selects the first turn with adapter-declared content by default", () => {
    const emptyImportedQuestion: ConversationTurnDetail = {
      turn: {
        ...questionDetail.turn,
        id: "empty-turn",
        prompt: "Imported context without assistant content",
      },
      projected_content_nodes: [],
      parts: [],
    };

    expect(
      preferredConversationTurnId(
        [emptyImportedQuestion, questionDetail],
        null,
      ),
    ).toBe(questionDetail.turn.id);
    expect(
      preferredConversationTurnId(
        [emptyImportedQuestion, questionDetail],
        emptyImportedQuestion.turn.id,
      ),
    ).toBe(questionDetail.turn.id);
  });

  it("renders a compact session title in the turn preview header without inline path picker", () => {
    const { container } = render(
      <TurnPreview
        onExport={async () => undefined}
        onPickOutputRoot={async () => null}
        outputRoot="/tmp/conversation-export"
        turnDetail={questionDetail}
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
        turn_count: 2,
      },
      {
        ...sessionDetail.session,
        id: "session-2",
        adapter_id: "opencode",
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
    expect(groups[0].turnCount).toBe(2);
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
        turn_count: 2,
      },
      {
        ...sessionDetail.session,
        id: "wb-gui-1",
        adapter_id: "workbuddy",
        execution_origin: "workbuddy",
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
    expect(groups[0].turnCount).toBe(6);
  });

  it("resolves zcode/kiro/qoder/hermes and third-party adapter app_kind directly through the unified brand identity", () => {
    const baseAdapter = {
      kind: "external" as const,
      version: "1.0.0",
      enabled: true,
      trust_state: "built_in" as const,
      capabilities: ["read_session" as const],
      input_kinds: ["directory" as const],
      created_at: "2026-10-03T00:00:00Z",
      updated_at: "2026-10-03T00:00:00Z",
      card_kinds: [],
    };
    const groups = groupConversationSessionsByApp(
      [
        { ...baseAdapter, id: "zcode", name: "ZCode" },
        { ...baseAdapter, id: "kiro", name: "Kiro" },
        { ...baseAdapter, id: "qoder", name: "Qoder" },
        { ...baseAdapter, id: "hermes", name: "Hermes" },
        {
          ...baseAdapter,
          id: "corp-claude-adapter",
          name: "Corp Claude",
          app_kind: "claude-code",
        },
      ],
      [],
    );

    expect(groups.map((g) => g.app)).toEqual([
      { appKind: "zcode", id: "zcode", name: "ZCode" },
      { appKind: "kiro", id: "kiro", name: "Kiro" },
      { appKind: "qoder", id: "qoder", name: "Qoder" },
      { appKind: "hermes", id: "hermes", name: "Hermes" },
      { appKind: "claude", id: "corp-claude-adapter", name: "Corp Claude" },
    ]);
  });

  it("filters unmatched orphan sessions according to recordKind", () => {
    const groups = groupConversationSessionsByApp(
      [],
      [
        {
          ...sessionDetail.session,
          id: "session-app",
          adapter_id: "custom-app",
          turn_count: 1,
        },
        {
          ...sessionDetail.session,
          id: "session-web",
          adapter_id: "custom-web",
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
          turn_count: 1,
        },
        {
          ...sessionDetail.session,
          id: "session-web",
          adapter_id: "custom-web",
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
        turn_count: 5,
      },
      {
        ...sessionDetail.session,
        id: "codex-2",
        project_path: "/Users/util6/code-space/assetiweave",
        turn_count: 8,
      },
      {
        ...sessionDetail.session,
        id: "codex-no-project",
        project_path: null,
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
    expect(groups[0].projectGroups[0].turnCount).toBe(13);
  });

  it("renders on-demand Load More button in AppSessionBrowser and avoids duplicate fetches while loading", () => {
    vi.stubGlobal(
      "ResizeObserver",
      class {
        disconnect() {}
        observe() {}
        unobserve() {}
      },
    );
    const onLoadMoreSessions = vi.fn();
    const { rerender } = render(
      <AppSessionBrowser
        appShortcuts={[]}
        columnMinWidth={300}
        groups={groupConversationSessionsByApp(adapters, [
          {
            ...sessionDetail.session,
            short_id: "5b6a46fa9a",
            turn_count: 2,
          },
        ])}
        hasMoreSessions={true}
        loadingMoreSessions={false}
        onAppSelect={vi.fn()}
        onLoadMoreSessions={onLoadMoreSessions}
        onProjectSelect={vi.fn()}
        onSessionOpen={vi.fn()}
        selectedAppId="codex"
        selectedProjectKey="/Users/util6/code-space/assetiweave"
        t={t}
      />,
    );

    expect(screen.getByText("5b6a46fa9a")).toBeTruthy();
    const loadMoreBtn = screen.getByRole("button", { name: "加载更多会话" });
    expect(loadMoreBtn.className).toContain("rounded-xl");
    fireEvent.click(loadMoreBtn);
    expect(onLoadMoreSessions).toHaveBeenCalledTimes(1);

    rerender(
      <AppSessionBrowser
        appShortcuts={[]}
        columnMinWidth={300}
        groups={groupConversationSessionsByApp(adapters, [
          {
            ...sessionDetail.session,
            short_id: "5b6a46fa9a",
            turn_count: 2,
          },
        ])}
        hasMoreSessions={true}
        loadingMoreSessions={true}
        onAppSelect={vi.fn()}
        onLoadMoreSessions={onLoadMoreSessions}
        onProjectSelect={vi.fn()}
        onSessionOpen={vi.fn()}
        selectedAppId="codex"
        selectedProjectKey="/Users/util6/code-space/assetiweave"
        t={t}
      />,
    );

    const loadingBtn = screen.getByRole("button", {
      name: "正在加载更多会话...",
    }) as HTMLButtonElement;
    expect(loadingBtn.disabled).toBe(true);
    fireEvent.click(loadingBtn);
    expect(onLoadMoreSessions).toHaveBeenCalledTimes(1);
  });

  it("uses shared sticky split controls for session browsing", () => {
    const html = renderToStaticMarkup(
      <AppSessionBrowser
        appShortcuts={[]}
        columnMinWidth={300}
        groups={groupConversationSessionsByApp(adapters, [
          {
            ...sessionDetail.session,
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
    const turnChip = screen.getByText("2 个轮次");

    expect(hashId.className).toContain("font-mono");
    expect(hashId.closest("button")?.getAttribute("aria-label")).toBe(
      "复制会话短 ID abcdef12，可直接在 Agent 中使用",
    );
    expect(screen.queryByText("1 个问题")).toBeNull();
    expect(turnChip.className).toContain("rounded-xl");
    expect(turnChip.parentElement?.getAttribute("aria-label")).toBe("2 个轮次");
    expect(screen.queryByText(/Hash ID/)).toBeNull();
    expect(screen.queryByText(/abcdef123/)).toBeNull();
  });

  it("renders session model tags before the short id and skips them for unconfigured sessions", () => {
    const baseSession = {
      ...sessionDetail.session,
      id: "conversation-session-abcdef1234567890abcdef1234567890",
      turn_count: 2,
    };
    const withTags = renderToStaticMarkup(
      <AppSessionBrowser
        appShortcuts={[]}
        columnMinWidth={300}
        groups={groupConversationSessionsByApp(adapters, [
          {
            ...baseSession,
            model_tags: [
              {
                id: "tag-plan",
                name: "规划",
                colorTone: "primary",
                turnCount: 2,
                matchedModels: ["o3"],
              },
            ],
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

    expect(withTags).toContain("规划");
    expect(withTags.indexOf("规划")).toBeLessThan(
      withTags.indexOf("复制会话短 ID"),
    );

    const withoutTags = renderToStaticMarkup(
      <AppSessionBrowser
        appShortcuts={[]}
        columnMinWidth={300}
        groups={groupConversationSessionsByApp(adapters, [baseSession])}
        onAppSelect={vi.fn()}
        onProjectSelect={vi.fn()}
        onSessionOpen={vi.fn()}
        selectedAppId="codex"
        selectedProjectKey="/Users/util6/code-space/assetiweave"
        t={t}
      />,
    );

    expect(withoutTags).not.toContain("data-model-tag-group");
  });

  it("shows app and session id chips on content search result entries", () => {
    const hit: ConversationSearchHit = {
      block_id: "part-1-answer",
      card_type: "answer",
      part_id: "part-1",
      turn_index: 0,
      prompt_title: "同步流程",
      score: 100,
      session: {
        ...sessionDetail.session,
        id: "conversation-session-abcdef1234567890abcdef1234567890",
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
        includePrompts={false}
        loading={false}
        onCardKindToggle={vi.fn()}
        onOpenHit={vi.fn()}
        onPromptToggle={vi.fn()}
        onSemanticRoleToggle={vi.fn()}
        onShowAllCardTypes={vi.fn()}
        result={{
          cardKinds: ["answer"],
          semanticRoles: [],
          includePrompts: false,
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
      turn_index: 0,
      prompt_title: "选择执行路径",
      score: 100,
      session: { ...sessionDetail.session, turn_count: 1 },
      snippet: "比较两个执行路径。",
      turn_id: "turn-1",
    };

    render(
      <ConversationContentSearchResults
        contentCardColors={DEFAULT_CONVERSATION_CONTENT_CARD_COLORS}
        includePrompts={true}
        loading={false}
        onCardKindToggle={vi.fn()}
        onOpenHit={vi.fn()}
        onPromptToggle={vi.fn()}
        onSemanticRoleToggle={vi.fn()}
        onShowAllCardTypes={vi.fn()}
        result={{
          cardKinds: ["claude-code.reasoning"],
          semanticRoles: ["reasoning"],
          includePrompts: true,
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
    fireEvent.click(screen.getByText("2 个轮次"));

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
    const blocks = buildConversationContentBlocks([
      ...questionDetail.parts,
      ...questionDetailTurnTwo.parts,
    ]);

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
    expect(html).not.toContain("aiwc conversation sync --dry-run");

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

    expect(commandOnlyHtml).toContain("aiwc conversation sync --dry-run");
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
        blocks={buildConversationContentBlocks([
          ...questionDetail.parts,
          ...questionDetailTurnTwo.parts,
        ])}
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
        "aiwc conversation sync --dry-run",
      ),
    );
    await waitFor(() => {
      expect(screen.getByRole("button", { name: "已复制" })).toBeTruthy();
    });
  });

  it("copies prompt text from the prompt card", async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, "clipboard", {
      configurable: true,
      value: { writeText },
    });

    render(
      <TurnPreview
        onExport={async () => undefined}
        onPickOutputRoot={async () => null}
        outputRoot="/tmp/conversation-export"
        turnDetail={questionDetail}
        session={sessionDetail}
        setOutputRoot={vi.fn()}
        t={t}
      />,
    );

    fireEvent.click(screen.getAllByRole("button", { name: "复制 Prompt" })[0]);

    await waitFor(() =>
      expect(writeText).toHaveBeenCalledWith("AssetIWeave 如何同步对话记录？"),
    );
  });

  it("renders stable card anchors for search-result navigation", () => {
    const html = renderToStaticMarkup(
      <TurnPreview
        activeHighlight={{
          txId: 1,
          sessionId: "session-1",
          turnId: "turn-1",
          blockId: "part-1-node-0",
        }}
        onExport={async () => undefined}
        onPickOutputRoot={async () => null}
        outputRoot="/tmp/conversation-export"
        turnDetail={questionDetail}
        session={sessionDetail}
        setOutputRoot={vi.fn()}
        t={t}
      />,
    );

    expect(html).toContain('id="conversation-card-turn-1-prompt"');
    expect(html).toContain('id="conversation-card-part-1-node-0"');
    expect(html).toContain('data-conversation-card-id="part-1-node-0"');
    expect(html).toContain("ring-2 ring-primary/70");
  });

  it("shows the derived turn fragment on the prompt card", () => {
    const turnId =
      "conversation-turn-abcdef1234567890abcdef1234567890abcdef1234567890abcdef1234567890";
    const turnDetail: ConversationTurnDetail = {
      ...questionDetail,
      turn: { ...questionDetail.turn, id: turnId },
      parts: questionDetail.parts.map((part) => ({ ...part, turn_id: turnId })),
      projected_content_nodes: questionDetail.projected_content_nodes.map(
        (node) => ({
          ...node,
          turn_id: turnId,
          locator: { ...node.locator, turn_id: turnId },
        }),
      ),
    };
    const html = renderToStaticMarkup(
      <TurnPreview
        onExport={async () => undefined}
        onPickOutputRoot={async () => null}
        outputRoot="/tmp/conversation-export"
        turnDetail={turnDetail}
        session={{ ...sessionDetail, turns: [turnDetail] }}
        setOutputRoot={vi.fn()}
        t={t}
      />,
    );

    expect(html).toContain(">abcdef12<");
    expect(html).toContain(`data-conversation-card-id="${turnId}-prompt"`);
  });

  it.each([
    ["prompt", "turn-1-prompt"],
    ["answer", "part-1-node-0"],
    ["tool", "part-4-node-0"],
    ["command", "part-2-node-0"],
    ["code", "part-3-node-0"],
    ["result", "part-2-result-node-0"],
  ] as const)(
    "highlights the exact %s card for Memory evidence navigation",
    (_cardType, blockId) => {
      render(
        <TurnPreview
          activeHighlight={{
            txId: 1,
            sessionId: sessionDetail.session.id,
            turnId: richQuestionDetail.turn.id,
            blockId,
          }}
          onExport={async () => undefined}
          onPickOutputRoot={async () => null}
          outputRoot="/tmp/conversation-export"
          turnDetail={richQuestionDetail}
          session={{ ...sessionDetail, turns: [richQuestionDetail] }}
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

  it("renders filter rows only for card types available in the current content scope", () => {
    const visibility: ConversationContentVisibility = {
      answer: true,
      code: true,
      command: true,
      result: true,
      tool: true,
    };
    const filterHtml = renderToStaticMarkup(
      <ConversationContentFilterPanelForm
        contentTypeCounts={{ answer: 1, code: 1, "codex.skill": 1 }}
        onVisibilityChange={vi.fn()}
        t={t}
        visibility={visibility}
      />,
    );
    const previewHtml = renderToStaticMarkup(
      <TurnPreview
        onExport={async () => undefined}
        onPickOutputRoot={async () => null}
        outputRoot="/tmp/conversation-export"
        turnDetail={richQuestionDetail}
        session={{ ...sessionDetail, turns: [richQuestionDetail] }}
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

  it("derives filter types from only the cards present in the selected turn", () => {
    const types = conversationContentTypesForTurns([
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

    expect(types).toEqual(["answer", "skill"]);
    expect(types).not.toContain("command");
    expect(types).not.toContain("result");
  });

  it("projects all command Parts for the visible turn through one service boundary", async () => {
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
      <TurnPreview
        adapterVersion="1.0.0"
        onExport={vi.fn()}
        onPickOutputRoot={async () => null}
        outputRoot="/tmp/conversation-export"
        turnDetail={questionDetailTurnTwo}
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
          command: "aiwc conversation sync --dry-run",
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
      <TurnPreview
        adapterVersion="1.0.0"
        onCopyError={onCopyError}
        onExport={vi.fn()}
        onPickOutputRoot={async () => null}
        outputRoot="/tmp/conversation-export"
        turnDetail={questionDetailTurnTwo}
        session={sessionDetail}
        setOutputRoot={vi.fn()}
        t={t}
      />,
    );

    expect(screen.getByText("aiwc conversation sync --dry-run")).toBeTruthy();
    await waitFor(() =>
      expect(onCopyError).toHaveBeenCalledWith(
        "命令展示解析失败，已保留原始命令：projector exited",
      ),
    );
  });

  it("renders the resolved model tags beside the prompt model badge", () => {
    const turnWithModel: ConversationTurnDetail = {
      ...questionDetail,
      turn: { ...questionDetail.turn, model: "o3" },
    };
    const html = renderToStaticMarkup(
      <TurnPreview
        onExport={vi.fn()}
        onPickOutputRoot={async () => null}
        outputRoot="/tmp/conversation-export"
        session={{
          ...sessionDetail,
          resolved_model_tags: {
            o3: [{ id: "tag-plan", name: "规划", colorTone: "primary" }],
          },
        }}
        setOutputRoot={vi.fn()}
        t={t}
        turnDetail={turnWithModel}
      />,
    );

    expect(html).toContain("o3");
    expect(html).toContain('data-model-tag-badge="tag-plan"');
    expect(html.indexOf("o3")).toBeLessThan(html.indexOf("规划"));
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
      <TurnPreview
        adapterVersion="1.0.0"
        onCopyError={onCopyError}
        onExport={vi.fn()}
        onPickOutputRoot={async () => null}
        outputRoot="/tmp/conversation-export"
        turnDetail={questionDetailTurnTwo}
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

  it("renders turn checkboxes for batch export selection", () => {
    const html = renderToStaticMarkup(
      <SessionTurnWorkspace
        contentCardColors={{
          answer: "#facc15",
          code: "#60a5fa",
          command: "#f59e0b",
          result: "#34d399",
          tool: "#22c55e",
        }}
        onExport={async () => undefined}
        onPickOutputRoot={async () => null}
        onTurnSelect={vi.fn()}
        onTurnSelectionChange={vi.fn()}
        outputRoot="/tmp/conversation-export"
        turns={[questionDetail, questionDetailTurnTwo]}
        selectedTurnDetail={richQuestionDetail}
        selectedTurnId={richQuestionDetail.turn.id}
        selectedTurnIds={new Set([richQuestionDetail.turn.id])}
        session={{
          ...sessionDetail,
          turns: [questionDetail, questionDetailTurnTwo],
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
    expect(html).toContain("选择轮次");
    expect(html).not.toContain("自动合并");
    expect(html).not.toContain("1 个轮次");
    expect(html).toContain('checked=""');
    expect(html).toContain("水平浏览分栏");
    expect(html).toContain('role="scrollbar"');
    expect(html).toContain("sticky bottom-0");
    expect(html).toContain("flex min-h-48 flex-col overflow-hidden");
    expect(html).toContain("line-clamp-2");
    expect(html).toContain("min-w-0 break-words");
    expect(html).toContain("#1");
    expect(html).toContain("#2");
  });

  it("migrates turn list and session header truncation off native title attributes", () => {
    const html = renderToStaticMarkup(
      <SessionTurnWorkspace
        contentCardColors={{
          answer: "#facc15",
          code: "#60a5fa",
          command: "#f59e0b",
          result: "#34d399",
          tool: "#22c55e",
        }}
        onExport={async () => undefined}
        onPickOutputRoot={async () => null}
        onTurnSelect={vi.fn()}
        onTurnSelectionChange={vi.fn()}
        outputRoot="/tmp/conversation-export"
        turns={[questionDetail, questionDetailTurnTwo]}
        selectedTurnDetail={richQuestionDetail}
        selectedTurnId={richQuestionDetail.turn.id}
        selectedTurnIds={new Set()}
        session={{
          ...sessionDetail,
          session: {
            ...sessionDetail.session,
            project_path: "/Users/example/work/assetiweave",
          },
          turns: [questionDetail, questionDetailTurnTwo],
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

    expect(html).not.toContain(`title="${questionDetail.turn.title}"`);
    expect(html).not.toContain(`title="${sessionDetail.session.title}"`);
    expect(html).not.toContain('title="/Users/example/work/assetiweave"');
    expect(html).toContain("~/work/assetiweave");
  });

  it("only shows the system turn filter when the session has system turns", () => {
    vi.stubGlobal(
      "ResizeObserver",
      class {
        disconnect() {}
        observe() {}
        unobserve() {}
      },
    );
    const { container } = render(
      <SessionTurnWorkspace
        contentCardColors={DEFAULT_CONVERSATION_CONTENT_CARD_COLORS}
        onExport={vi.fn()}
        onPickOutputRoot={async () => null}
        onTurnSelect={vi.fn()}
        onTurnSelectionChange={vi.fn()}
        outputRoot="/tmp/conversation-export"
        selectedTurnDetail={questionDetail}
        selectedTurnId={questionDetail.turn.id}
        selectedTurnIds={new Set()}
        session={{
          ...sessionDetail,
          turns: [questionDetail, questionDetailTurnTwo],
        }}
        setOutputRoot={vi.fn()}
        t={t}
        turns={[questionDetail, questionDetailTurnTwo]}
        visibility={{
          answer: true,
          code: true,
          command: true,
          result: true,
          tool: true,
        }}
      />,
    );

    expect(screen.queryByText("隐藏系统")).toBeNull();
    expect(
      container.querySelectorAll("[data-conversation-turn-row-id]"),
    ).toHaveLength(2);
  });

  it("hides system turns behind the lightweight sidebar filter", () => {
    vi.stubGlobal(
      "ResizeObserver",
      class {
        disconnect() {}
        observe() {}
        unobserve() {}
      },
    );
    const systemTurn: ConversationTurnDetail = {
      ...questionDetailTurnTwo,
      turn: {
        ...questionDetailTurnTwo.turn,
        id: "turn-system",
        turn_index: 2,
        prompt:
          "<task-notification>\n<status>completed</status>\n</task-notification>",
        prompt_kind: "system",
        prompt_tag: "task-notification",
      },
    };
    const turns = [questionDetail, systemTurn];
    const { container } = render(
      <SessionTurnWorkspace
        contentCardColors={DEFAULT_CONVERSATION_CONTENT_CARD_COLORS}
        onExport={vi.fn()}
        onPickOutputRoot={async () => null}
        onTurnSelect={vi.fn()}
        onTurnSelectionChange={vi.fn()}
        outputRoot="/tmp/conversation-export"
        selectedTurnDetail={questionDetail}
        selectedTurnId={questionDetail.turn.id}
        selectedTurnIds={new Set()}
        session={{ ...sessionDetail, turns }}
        setOutputRoot={vi.fn()}
        t={t}
        turns={turns}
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
      container.querySelectorAll("[data-conversation-turn-row-id]"),
    ).toHaveLength(2);

    fireEvent.click(screen.getByRole("button", { name: "隐藏系统" }));

    const renderedRowIds = [
      ...container.querySelectorAll("[data-conversation-turn-row-id]"),
    ].map((node) => node.getAttribute("data-conversation-turn-row-id"));
    expect(renderedRowIds).toEqual([questionDetail.turn.id]);

    fireEvent.click(screen.getByRole("button", { name: "全部" }));

    expect(
      container.querySelectorAll("[data-conversation-turn-row-id]"),
    ).toHaveLength(2);
  });

  it("switches away from a selected system turn when hiding system turns and resets on session or search target changes", () => {
    vi.stubGlobal(
      "ResizeObserver",
      class {
        disconnect() {}
        observe() {}
        unobserve() {}
      },
    );
    const systemTurn: ConversationTurnDetail = {
      ...questionDetailTurnTwo,
      turn: {
        ...questionDetailTurnTwo.turn,
        id: "turn-system",
        turn_index: 2,
        prompt:
          "<task-notification>\n<status>completed</status>\n</task-notification>",
        prompt_kind: "system",
        prompt_tag: "task-notification",
      },
    };
    const turns = [questionDetail, systemTurn];
    const onTurnSelect = vi.fn();
    const baseProps = {
      contentCardColors: DEFAULT_CONVERSATION_CONTENT_CARD_COLORS,
      onExport: vi.fn(),
      onPickOutputRoot: async () => null,
      onTurnSelect,
      onTurnSelectionChange: vi.fn(),
      outputRoot: "/tmp/conversation-export",
      selectedTurnIds: new Set<string>(),
      setOutputRoot: vi.fn(),
      t,
      visibility: {
        answer: true,
        code: true,
        command: true,
        result: true,
        tool: true,
      },
    };

    const { container, rerender } = render(
      <SessionTurnWorkspace
        {...baseProps}
        selectedTurnDetail={systemTurn}
        selectedTurnId={systemTurn.turn.id}
        session={{ ...sessionDetail, turns }}
        turns={turns}
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: "隐藏系统" }));
    expect(onTurnSelect).toHaveBeenCalledWith(questionDetail.turn.id);

    rerender(
      <SessionTurnWorkspace
        {...baseProps}
        settledTx={{
          txId: 1,
          nonce: "tj-1",
          request: {
            recordKind: "session",
            sessionId: sessionDetail.session.id,
            turn: { kind: "turn-id", turnId: systemTurn.turn.id },
            block: { kind: "prompt" },
          },
          status: "settled",
          resolvedSessionId: sessionDetail.session.id,
          resolvedTurnId: systemTurn.turn.id,
          resolvedBlockId: "turn-system-prompt",
          resolvedCardType: "prompt",
          errorReason: null,
        }}
        selectedTurnDetail={systemTurn}
        selectedTurnId={systemTurn.turn.id}
        session={{ ...sessionDetail, turns }}
        turns={turns}
      />,
    );

    expect(
      container.querySelectorAll("[data-conversation-turn-row-id]"),
    ).toHaveLength(2);

    fireEvent.click(screen.getByRole("button", { name: "隐藏系统" }));
    expect(
      container.querySelectorAll("[data-conversation-turn-row-id]"),
    ).toHaveLength(1);

    rerender(
      <SessionTurnWorkspace
        {...baseProps}
        selectedTurnDetail={systemTurn}
        selectedTurnId={systemTurn.turn.id}
        session={{
          ...sessionDetail,
          session: { ...sessionDetail.session, id: "session-2" },
          turns,
        }}
        turns={turns}
      />,
    );

    expect(
      container.querySelectorAll("[data-conversation-turn-row-id]"),
    ).toHaveLength(2);
  });

  it("shows the subagent pill on a single turn and drills into chips", () => {
    vi.stubGlobal(
      "ResizeObserver",
      class {
        disconnect() {}
        observe() {}
        unobserve() {}
      },
    );
    const turnDetail = subagentPortalFixture();
    const onOpenSubagentSession = vi.fn();
    const { container } = render(
      <SessionTurnWorkspace
        contentCardColors={DEFAULT_CONVERSATION_CONTENT_CARD_COLORS}
        onExport={vi.fn()}
        onOpenSubagentSession={onOpenSubagentSession}
        onPickOutputRoot={async () => null}
        onTurnSelect={vi.fn()}
        onTurnSelectionChange={vi.fn()}
        outputRoot="/tmp/conversation-export"
        turns={[turnDetail]}
        selectedTurnDetail={turnDetail}
        selectedTurnId={turnDetail.turn.id}
        selectedTurnIds={new Set()}
        session={{ ...sessionDetail, turns: [turnDetail] }}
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
    const turnDetail = subagentPortalFixture();
    const expandRailTurnRef = {
      current: null as ((turnId: string) => void) | null,
    };
    const { container } = render(
      <SessionTurnWorkspace
        contentCardColors={DEFAULT_CONVERSATION_CONTENT_CARD_COLORS}
        onExpandRailTurnRef={expandRailTurnRef}
        onExport={vi.fn()}
        onPickOutputRoot={async () => null}
        onTurnSelect={vi.fn()}
        onTurnSelectionChange={vi.fn()}
        outputRoot="/tmp/conversation-export"
        turns={[turnDetail]}
        selectedTurnDetail={turnDetail}
        selectedTurnId={turnDetail.turn.id}
        selectedTurnIds={new Set()}
        session={{ ...sessionDetail, turns: [turnDetail] }}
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

    expect(expandRailTurnRef.current).toBeTypeOf("function");
    const renderedTurnIds = [
      ...container.querySelectorAll("[data-conversation-turn-id]"),
    ].map((node) => node.getAttribute("data-conversation-turn-id"));
    expect(renderedTurnIds).toEqual(["turn-root"]);
  });

  it("renders sidebar model tag filters and per-turn tag badges", () => {
    const taggedTurns = taggedWorkspaceTurns();
    const html = renderToStaticMarkup(
      <SessionTurnWorkspace
        contentCardColors={DEFAULT_CONVERSATION_CONTENT_CARD_COLORS}
        onExport={vi.fn()}
        onPickOutputRoot={async () => null}
        onTurnSelect={vi.fn()}
        onTurnSelectionChange={vi.fn()}
        outputRoot="/tmp/conversation-export"
        selectedTurnDetail={taggedTurns[0]!}
        selectedTurnId={taggedTurns[0]!.turn.id}
        selectedTurnIds={new Set()}
        session={taggedSessionDetail(taggedTurns)}
        setOutputRoot={vi.fn()}
        t={t}
        turns={taggedTurns}
        visibility={{
          answer: true,
          code: true,
          command: true,
          result: true,
          tool: true,
        }}
      />,
    );

    expect(html).toContain("全部 (2)");
    expect(html).toContain("规划 (1)");
    expect(html).toContain("执行 (1)");
    expect(html).toContain('aria-label="按模型标签筛选轮次"');
    expect(html).toContain('data-model-tag-badge="tag-plan"');
    expect(html).toContain('data-model-tag-badge="tag-exec"');
  });

  it("narrows the sidebar to a model tag and auto-selects the first visible turn", () => {
    vi.stubGlobal(
      "ResizeObserver",
      class {
        disconnect() {}
        observe() {}
        unobserve() {}
      },
    );
    const taggedTurns = taggedWorkspaceTurns();
    const onTurnSelect = vi.fn();
    const { container } = render(
      <SessionTurnWorkspace
        contentCardColors={DEFAULT_CONVERSATION_CONTENT_CARD_COLORS}
        onExport={vi.fn()}
        onPickOutputRoot={async () => null}
        onTurnSelect={onTurnSelect}
        onTurnSelectionChange={vi.fn()}
        outputRoot="/tmp/conversation-export"
        selectedTurnDetail={taggedTurns[1]!}
        selectedTurnId={taggedTurns[1]!.turn.id}
        selectedTurnIds={new Set()}
        session={taggedSessionDetail(taggedTurns)}
        setOutputRoot={vi.fn()}
        t={t}
        turns={taggedTurns}
        visibility={{
          answer: true,
          code: true,
          command: true,
          result: true,
          tool: true,
        }}
      />,
    );

    const rowIds = () =>
      [...container.querySelectorAll("[data-conversation-turn-row-id]")].map(
        (node) => node.getAttribute("data-conversation-turn-row-id"),
      );
    expect(rowIds()).toEqual(["turn-1", "turn-2"]);

    fireEvent.click(screen.getByRole("button", { name: "规划 (1)" }));

    expect(rowIds()).toEqual(["turn-1"]);
    expect(onTurnSelect).toHaveBeenCalledWith("turn-1");
    expect(
      screen
        .getByRole("button", { name: "规划 (1)" })
        .getAttribute("aria-pressed"),
    ).toBe("true");

    fireEvent.click(screen.getByRole("button", { name: "全部 (2)" }));
    expect(rowIds()).toEqual(["turn-1", "turn-2"]);
  });

  it("renders structured loading surfaces before a session detail arrives", () => {
    const html = renderToStaticMarkup(
      <SessionTurnWorkspace
        contentCardColors={DEFAULT_CONVERSATION_CONTENT_CARD_COLORS}
        onExport={vi.fn()}
        onPickOutputRoot={async () => null}
        onTurnSelect={vi.fn()}
        onTurnSelectionChange={vi.fn()}
        outputRoot="/tmp/conversation-export"
        selectedTurnDetail={null}
        turns={[]}
        selectedTurnId={null}
        selectedTurnIds={new Set()}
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
      <SessionTurnWorkspace
        contentCardColors={DEFAULT_CONVERSATION_CONTENT_CARD_COLORS}
        onExport={vi.fn()}
        onPickOutputRoot={async () => null}
        onTurnSelect={vi.fn()}
        onTurnSelectionChange={vi.fn()}
        outputRoot="/tmp/conversation-export"
        selectedTurnDetail={null}
        turns={[]}
        selectedTurnId={null}
        selectedTurnIds={new Set()}
        session={{ ...sessionDetail, turns: [] }}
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
    expect(html).toContain("选择一个轮次以查看 Markdown 预览。");
    expect(html).not.toContain("app-skeleton-root");
  });

  it("collapses the turn list so the selected turn preview can use the full width", () => {
    vi.stubGlobal(
      "ResizeObserver",
      class {
        disconnect() {}
        observe() {}
        unobserve() {}
      },
    );

    render(
      <SessionTurnWorkspace
        contentCardColors={{
          answer: "#facc15",
          code: "#60a5fa",
          command: "#f59e0b",
          result: "#34d399",
          tool: "#22c55e",
        }}
        onExport={async () => undefined}
        onPickOutputRoot={async () => null}
        onTurnSelect={vi.fn()}
        onTurnSelectionChange={vi.fn()}
        outputRoot="/tmp/conversation-export"
        turns={[questionDetail]}
        selectedTurnDetail={questionDetail}
        selectedTurnId={questionDetail.turn.id}
        selectedTurnIds={new Set()}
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

    expect(screen.getByRole("heading", { name: "轮次" })).toBeTruthy();
    expect(
      screen.getByRole("button", {
        name: "复制会话短 ID session-，可直接在 Agent 中使用",
      }),
    ).toBeTruthy();
    expect(
      screen.getByRole("button", { name: "预览轮次 同步流程" }),
    ).toBeTruthy();
    expect(
      screen.getByRole("scrollbar", { name: "水平浏览分栏" }),
    ).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "收起轮次列表" }));

    expect(screen.queryByRole("heading", { name: "轮次" })).toBeNull();
    expect(screen.queryByRole("button", { name: /^复制会话短 ID/ })).toBeNull();
    expect(
      screen.queryByRole("button", { name: "预览轮次 同步流程" }),
    ).toBeNull();
    expect(
      screen.queryByRole("scrollbar", { name: "水平浏览分栏" }),
    ).toBeNull();
    expect(screen.getByRole("button", { name: "展开轮次列表" })).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "展开轮次列表" }));

    expect(screen.getByRole("heading", { name: "轮次" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "收起轮次列表" })).toBeTruthy();
  });

  it("renders an export dialog that reuses content visibility controls", () => {
    const html = renderToStaticMarkup(
      <ConversationExportDialog
        contentCardColors={{
          answer: "#facc15",
          code: "#60a5fa",
          command: "#f59e0b",
          result: "#34d399",
          tool: "#22c55e",
        }}
        contentTypeCounts={{ answer: 1, code: 1 }}
        exporting={false}
        mode="turns"
        onClose={vi.fn()}
        onConfirm={async () => undefined}
        onOutputRootChange={vi.fn()}
        onPickOutputRoot={async () => "/tmp/selected-export-root"}
        onVisibilityChange={vi.fn()}
        outputRoot="/tmp/conversation-export"
        turnCount={2}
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
    expect(html).toContain("2 个轮次");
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
        contentCardColors={{
          answer: "#facc15",
          code: "#60a5fa",
          command: "#f59e0b",
          result: "#34d399",
          tool: "#22c55e",
        }}
        contentTypeCounts={{
          answer: 1,
          code: 1,
          command: 1,
          result: 1,
          tool: 1,
        }}
        exporting={false}
        mode="session"
        onClose={vi.fn()}
        onConfirm={async () => undefined}
        onOutputRootChange={onOutputRootChange}
        onPickOutputRoot={onPickOutputRoot}
        onVisibilityChange={vi.fn()}
        outputRoot="/tmp/conversation-export"
        turnCount={3}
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

    const queryClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });
    render(
      <QueryClientProvider client={queryClient}>
        <I18nProvider>
          <ConversationImportDialog onClose={vi.fn()} recordKind="web" />
        </I18nProvider>
      </QueryClientProvider>,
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
      turn_id: turnId,
      part_id: partId,
      node_order: 0,
    },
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
      turns: [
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
        turnId: "turn-1",
        recordKind: "session",
        sessionId: "session-1",
      }),
    ).toMatchObject({
      blockFound: true,
      blockId: "part-1",
      cardType: "claude-code.answer",
    });

    expect(
      resolveConversationNavigationTarget(namespaced, {
        blockId: "turn-1-question",
        nonce: "legacy-prompt-suffix",
        turnId: "turn-1",
        recordKind: "session",
        sessionId: "session-1",
      }),
    ).toMatchObject({
      blockFound: true,
      blockId: "turn-1-prompt",
      cardType: "prompt",
      turnId: "turn-1",
    });

    expect(
      resolveConversationNavigationTarget(namespaced, {
        blockId: "T0",
        nonce: "turn-index-anchor",
        turnId: "turn-1",
        recordKind: "session",
        sessionId: "session-1",
      }),
    ).toMatchObject({
      blockFound: true,
      blockId: "turn-1-prompt",
      cardType: "prompt",
      turnId: "turn-1",
    });

    const legacyPrefixedSession: ConversationSessionDetail = {
      ...namespaced,
      turns: [
        {
          ...namespaced.turns[0]!,
          turn: {
            ...namespaced.turns[0]!.turn,
            id: "conversation-turn-abc",
          },
        },
      ],
    };

    expect(
      resolveConversationNavigationTarget(legacyPrefixedSession, {
        blockId: "conversation-question-abc-question",
        nonce: "legacy-question-prefix",
        turnId: "conversation-question-abc",
        recordKind: "session",
        sessionId: "session-1",
      }),
    ).toMatchObject({
      blockFound: true,
      blockId: "conversation-turn-abc-prompt",
      cardType: "prompt",
      turnId: "conversation-turn-abc",
    });
  });
});

/**
 * ADR-0022 形态的父会话：1 个人类轮次 + 2 个内联子代理委派锚点。
 * 锚点元数据全部内联在父会话详情里，渲染时不需要任何子会话请求。
 */
function subagentPortalFixture(): ConversationTurnDetail {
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

  const turn: ConversationTurnRecord = {
    id: "turn-root",
    session_id: "session-1",
    title: "子代理委派",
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
    turn,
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

const questionDetail: ConversationTurnDetail = {
  turn: {
    id: "turn-1",
    session_id: "session-1",
    title: "同步流程",
    turn_index: 0,
    prompt: "AssetIWeave 如何同步对话记录？",
    started_at: now,
    imported_at: now,
  },
  parts: [
    {
      id: "part-1",
      turn_id: "turn-1",
      part_index: 0,
      role: "assistant",
      kind: "text",
      text: ["# 同步流程", "", "- 按 Session 导入", "- 按轮次预览"].join("\n"),
      content_card: {
        schema_version: 1,
        kind: "answer",
        renderer: "markdown",
      },
    },
  ],
  projected_content_nodes: [
    createProjectedNode({
      content: ["# 同步流程", "", "- 按 Session 导入", "- 按轮次预览"].join(
        "\n",
      ),
      legacyAnchorIds: ["part-1-answer"],
      nodeType: "answer",
      partId: "part-1",
      semanticRole: "answer",
      turnId: "turn-1",
    }),
  ],
};

const questionDetailTurnTwo: ConversationTurnDetail = {
  turn: {
    id: "turn-2",
    session_id: "session-1",
    title: "继续",
    turn_index: 1,
    prompt: "继续",
    started_at: now,
    imported_at: now,
  },
  parts: [
    {
      id: "part-2",
      turn_id: "turn-2",
      part_index: 0,
      role: "tool",
      kind: "command",
      command: "aiwc conversation sync --dry-run",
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
  projected_content_nodes: [
    createProjectedNode({
      content: "aiwc conversation sync --dry-run",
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

function remapToTurnOne<T extends { turn_id: string }>(item: T): T {
  return { ...item, turn_id: "turn-1" };
}

const richQuestionDetail: ConversationTurnDetail = {
  turn: questionDetail.turn,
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
    ...questionDetailTurnTwo.parts.map((part) => ({
      ...remapToTurnOne(part),
      part_index: part.part_index + 2,
    })),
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
    ...questionDetailTurnTwo.projected_content_nodes.map((node) => ({
      ...remapToTurnOne(node),
      locator: remapToTurnOne(node.locator),
    })),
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
  turns: [questionDetail, questionDetailTurnTwo],
};

function taggedWorkspaceTurns(): ConversationTurnDetail[] {
  return [
    {
      ...questionDetail,
      turn: { ...questionDetail.turn, model: "o3" },
    },
    {
      ...questionDetailTurnTwo,
      turn: { ...questionDetailTurnTwo.turn, model: "gpt-5" },
    },
  ];
}

function taggedSessionDetail(
  turns: ConversationTurnDetail[],
): ConversationSessionDetail {
  return {
    ...sessionDetail,
    turns,
    resolved_model_tags: {
      "gpt-5": [{ id: "tag-exec", name: "执行", colorTone: "neutral" }],
      o3: [{ id: "tag-plan", name: "规划", colorTone: "primary" }],
    },
  };
}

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
