/* @vitest-environment jsdom */

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { useOptionalTaskCenter } from "../../app/backgroundTasks/TaskCenterProvider";
import { TooltipProvider } from "../../components/ui/tooltip";
import { I18nProvider } from "../../i18n/I18nProvider";
import { SkillInvocationsPage } from "../../pages/conversations/SkillInvocationsPage";
import {
  listConversationSkillInvocationOverview,
  listConversationSkillInvocationSessions,
  startConversationSkillBackfill,
} from "../../services/conversations";
import { listSkillLocalPathRemappings } from "../../services/skills/skills";
import { notify } from "../../store/notifications/notificationStore";
import { useConversationUiStore } from "../../store/ui/conversationUiStore";

vi.mock("../../app/backgroundTasks/TaskCenterProvider", () => ({
  useOptionalTaskCenter: vi.fn(() => null),
}));

vi.mock("../../store/notifications/notificationStore", () => ({
  notify: {
    success: vi.fn(),
    error: vi.fn(),
    info: vi.fn(),
    warning: vi.fn(),
  },
}));

vi.mock("../../services/skills/skills", async () => {
  const actual = await vi.importActual<
    typeof import("../../services/skills/skills")
  >("../../services/skills/skills");
  return {
    ...actual,
    listSkillLocalPathRemappings: vi.fn().mockResolvedValue([]),
  };
});

const defaultOverview = {
  skills: [
    {
      skill_id: "sk-1",
      skill_name: "to-spec",
      slug: "to-spec",
      source_id: "src-a",
      source_name: "Repo A",
      origin_type: "git_repo",
      display_path: "skills/to-spec/SKILL.md",
      git_remote_url: "github.com/util6/repo-a",
      turn_count: 2,
      session_count: 1,
      ambiguous_turn_count: 0,
    },
    {
      skill_id: "sk-2",
      skill_name: "unused-skill",
      slug: "unused-skill",
      source_id: "src-a",
      source_name: "Repo A",
      origin_type: "git_repo",
      display_path: "skills/unused/SKILL.md",
      turn_count: 0,
      session_count: 0,
      ambiguous_turn_count: 0,
    },
  ],
  needs_remapping: [
    {
      raw_path_key: "/other-pc/local/foo/skill.md",
      raw_skill_path: "/other-pc/local/foo/SKILL.md",
      skill_slug: "foo",
      turn_count: 1,
      session_count: 1,
    },
  ],
  total_turn_invocations: 2,
  total_invoked_skills: 1,
  total_needs_remapping: 1,
};

const defaultSessionsPage = {
  items: [
    {
      session_id: "conversation-session-abc",
      short_id: "abc12345",
      title: "Spec Session",
      adapter_id: "codex",
      project_path: "~/code/demo",
      updated_at: "2026-12-26T00:00:00Z",
      turn_count: 1,
      matched_turns: [
        {
          turn_id: "conversation-turn-0",
          turn_index: 0,
          prompt_preview: "Use $to-spec first, then verify with $to-spec",
          mention_count: 2,
          attribution_status: "resolved" as const,
          started_at: "2026-12-26T00:00:00Z",
        },
      ],
    },
  ],
  total_sessions: 1,
  has_more: false,
  next_offset: null,
};

vi.mock("../../services/conversations", async () => {
  const actual = await vi.importActual<
    typeof import("../../services/conversations")
  >("../../services/conversations");
  return {
    ...actual,
    listConversationSkillInvocationOverview: vi
      .fn()
      .mockImplementation(async () => defaultOverview),
    listConversationSkillInvocationSessions: vi
      .fn()
      .mockImplementation(async () => defaultSessionsPage),
    startConversationSkillBackfill: vi
      .fn()
      .mockResolvedValue("task-backfill-1"),
  };
});

const OriginalResizeObserver = globalThis.ResizeObserver;

beforeEach(() => {
  globalThis.ResizeObserver = class {
    observe() {}
    unobserve() {}
    disconnect() {}
  } as unknown as typeof ResizeObserver;
});

afterEach(() => {
  globalThis.ResizeObserver = OriginalResizeObserver;
  cleanup();
  vi.clearAllMocks();
  useConversationUiStore.getState().reset();
});

function renderPage(queryClient?: QueryClient) {
  const client =
    queryClient ??
    new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });
  return render(
    <QueryClientProvider client={client}>
      <I18nProvider>
        <SkillInvocationsPage onJumpToTurn={vi.fn()} />
      </I18nProvider>
    </QueryClientProvider>,
  );
}

describe("SkillInvocationsPage", () => {
  it("renders standard DataToolbar, ResizableColumns, AppBrandBadge, and jumps straight to target turn", async () => {
    const queryClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });
    const onJumpToTurn = vi.fn();

    const { container } = render(
      <QueryClientProvider client={queryClient}>
        <I18nProvider>
          <SkillInvocationsPage onJumpToTurn={onJumpToTurn} />
        </I18nProvider>
      </QueryClientProvider>,
    );

    expect(container.querySelector("[data-toolbar-root]")).toBeTruthy();
    expect(container.querySelector(".resizable-columns-viewport")).toBeTruthy();

    await waitFor(() => {
      expect(screen.getByText("Spec Session")).toBeTruthy();
    });
    expect(screen.getByText("2 mentions")).toBeTruthy();
    // Icon Center AppBrandBadge renders its aspect-square brand frame instead of a text-only Badge.
    const sessionCard = screen.getByText("Spec Session").closest("article");
    expect(sessionCard).toBeTruthy();
    expect(
      sessionCard?.querySelector('span[aria-hidden="true"].aspect-square'),
    ).toBeTruthy();
    expect(sessionCard?.textContent).not.toContain("Codex");

    fireEvent.click(screen.getByRole("button", { name: /Jump to turn/i }));
    expect(onJumpToTurn).toHaveBeenCalledWith({
      sessionId: "conversation-session-abc",
      turnId: "conversation-turn-0",
      origin: { skillId: "sk-1", rawPathKey: null },
    });

    fireEvent.change(screen.getByPlaceholderText(/Search skill name/i), {
      target: { value: "spec" },
    });
    await waitFor(() => {
      expect(listConversationSkillInvocationOverview).toHaveBeenCalledWith({
        query: "spec",
        filter: "all",
      });
    });

    const filterTrigger = screen.getByRole("button", { name: "All" });
    fireEvent.pointerDown(filterTrigger, {
      button: 0,
      ctrlKey: false,
      clientX: 200,
      clientY: 200,
    });
    fireEvent.click(
      await screen.findByRole("menuitem", { name: "Needs remapping" }),
    );
    await waitFor(() => {
      expect(listConversationSkillInvocationOverview).toHaveBeenCalledWith({
        query: "spec",
        filter: "needs_remapping",
      });
    });
  });

  it("renders skeleton placeholders while overview and sessions queries are pending", async () => {
    vi.mocked(listConversationSkillInvocationOverview).mockImplementationOnce(
      () => new Promise(() => {}),
    );
    const overviewRender = renderPage();
    expect(overviewRender.container.querySelector(".ui-skeleton")).toBeTruthy();
    overviewRender.unmount();

    vi.mocked(listConversationSkillInvocationSessions).mockImplementationOnce(
      () => new Promise(() => {}),
    );
    const sessionsRender = renderPage();
    await waitFor(() => {
      expect(
        sessionsRender.container.querySelector('[aria-busy="true"]'),
      ).toBeTruthy();
    });
    expect(
      sessionsRender.container.querySelector('[aria-busy="true"] .ui-skeleton'),
    ).toBeTruthy();
  });

  it("supports infinite pagination using total_sessions, has_more, and next_offset", async () => {
    vi.mocked(listConversationSkillInvocationSessions)
      .mockResolvedValueOnce({
        items: defaultSessionsPage.items,
        total_sessions: 2,
        has_more: true,
        next_offset: 1,
      })
      .mockResolvedValueOnce({
        items: [
          {
            session_id: "conversation-session-def",
            short_id: "def67890",
            title: "Followup Session",
            adapter_id: "claude",
            project_path: "~/code/demo",
            updated_at: "2026-12-25T00:00:00Z",
            turn_count: 1,
            matched_turns: [
              {
                turn_id: "conversation-turn-1",
                turn_index: 1,
                prompt_preview: "Followup with $to-spec",
                mention_count: 1,
                attribution_status: "resolved",
                started_at: "2026-12-25T00:00:00Z",
              },
            ],
          },
        ],
        total_sessions: 2,
        has_more: false,
        next_offset: null,
      });

    renderPage();
    await waitFor(() => {
      expect(screen.getByText("Spec Session")).toBeTruthy();
    });
    expect(screen.getByText("1 / 2 sessions")).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: /Load more/i }));
    await waitFor(() => {
      expect(screen.getByText("Followup Session")).toBeTruthy();
    });
    expect(listConversationSkillInvocationSessions).toHaveBeenLastCalledWith(
      expect.objectContaining({
        skill_id: "sk-1",
        offset: 1,
      }),
    );
    expect(screen.getByText("2 / 2 sessions")).toBeTruthy();
  });

  it("auto-fetches next page via IntersectionObserver and stops looping after an error", async () => {
    const originalObserver = globalThis.IntersectionObserver;
    const observerRef: { trigger: (() => void) | null } = { trigger: null };
    const observeSpy = vi.fn();
    globalThis.IntersectionObserver = class {
      private cb: IntersectionObserverCallback;
      constructor(cb: IntersectionObserverCallback) {
        this.cb = cb;
        observerRef.trigger = () =>
          this.cb(
            [{ isIntersecting: true } as IntersectionObserverEntry],
            this as unknown as IntersectionObserver,
          );
      }
      observe(el: Element) {
        observeSpy(el);
      }
      unobserve() {}
      disconnect() {}
      takeRecords() {
        return [];
      }
      readonly root = null;
      readonly rootMargin = "";
      readonly thresholds = [];
    } as unknown as typeof IntersectionObserver;

    try {
      vi.mocked(listConversationSkillInvocationSessions)
        .mockResolvedValueOnce({
          items: defaultSessionsPage.items,
          total_sessions: 2,
          has_more: true,
          next_offset: 1,
        })
        .mockRejectedValueOnce(new Error("boom"));

      renderPage();
      await waitFor(() => {
        expect(screen.getByText("Spec Session")).toBeTruthy();
      });
      await waitFor(() => {
        expect(observeSpy).toHaveBeenCalledTimes(1);
      });

      observerRef.trigger?.();
      await waitFor(() => {
        expect(listConversationSkillInvocationSessions).toHaveBeenCalledTimes(
          2,
        );
      });
      // After fetchNextPage fails, observer must NOT immediately re-attach and retry in a loop.
      await new Promise((resolve) => setTimeout(resolve, 20));
      expect(listConversationSkillInvocationSessions).toHaveBeenCalledTimes(2);
    } finally {
      globalThis.IntersectionObserver = originalObserver;
    }
  });

  it("auto-selects and scrolls to a pre-set selectedSkillInvocationTarget", async () => {
    const scrollIntoView = vi.fn();
    Element.prototype.scrollIntoView = scrollIntoView;
    useConversationUiStore
      .getState()
      .setSelectedSkillInvocationTarget({ skillId: "sk-2", rawPathKey: null });

    renderPage();

    await waitFor(() => {
      expect(scrollIntoView).toHaveBeenCalledWith({
        block: "center",
        behavior: "smooth",
      });
    });
  });

  it("opens SkillPathRemapDialog from the needs_remapping detail header", async () => {
    vi.mocked(listSkillLocalPathRemappings).mockResolvedValue([]);
    renderPage();

    const filterTrigger = screen.getByRole("button", { name: "All" });
    fireEvent.pointerDown(filterTrigger, {
      button: 0,
      ctrlKey: false,
      clientX: 200,
      clientY: 200,
    });
    fireEvent.click(
      await screen.findByRole("menuitem", { name: "Needs remapping" }),
    );
    const remapButton = await screen.findByRole("button", {
      name: /Remap path/i,
    });
    fireEvent.click(remapButton);

    await waitFor(() => {
      expect(screen.getByText("Remap local Skill path")).toBeTruthy();
    });
  });

  it("submits historical Skill invocation backfill silently without success toast", async () => {
    renderPage();

    const backfillButton = await screen.findByRole("button", {
      name: /Backfill history/i,
    });
    fireEvent.click(backfillButton);

    await waitFor(() => {
      expect(startConversationSkillBackfill).toHaveBeenCalledTimes(1);
    });
    expect(notify.success).not.toHaveBeenCalled();
  });

  it("persists query, sessionQuery, and filter across unmount and remount", async () => {
    const first = renderPage();
    await waitFor(() => {
      expect(screen.getByText("Spec Session")).toBeTruthy();
    });

    const filterTrigger = screen.getByRole("button", { name: "All" });
    fireEvent.pointerDown(filterTrigger, {
      button: 0,
      ctrlKey: false,
      clientX: 200,
      clientY: 200,
    });
    fireEvent.click(
      await screen.findByRole("menuitem", { name: "Needs remapping" }),
    );
    const skillSearch = screen.getByPlaceholderText(/Search skill name/i);
    fireEvent.change(skillSearch, { target: { value: "foo" } });
    fireEvent.keyDown(skillSearch, { key: "Enter" });
    await waitFor(() => {
      expect(listConversationSkillInvocationOverview).toHaveBeenCalledWith({
        query: "foo",
        filter: "needs_remapping",
      });
    });
    first.unmount();

    renderPage();
    const restoredSearch = screen.getByPlaceholderText(
      /Search skill name/i,
    ) as HTMLInputElement;
    expect(restoredSearch.value).toBe("foo");
    expect(useConversationUiStore.getState().skillInvocationsFilter).toBe(
      "needs_remapping",
    );
  });

  it("disables backfill action while TaskCenter reports an active skill backfill task", async () => {
    vi.mocked(useOptionalTaskCenter).mockReturnValue({
      tasks: [
        {
          id: "task-backfill-1",
          kind: "conversationdatamaintenance",
          category: "conversation/skill_backfill",
          state: "running",
        },
      ],
    } as unknown as ReturnType<typeof useOptionalTaskCenter>);

    try {
      renderPage();

      const backfillButton = (await screen.findByRole("button", {
        name: /Backfill history/i,
      })) as HTMLButtonElement;
      expect(backfillButton.disabled).toBe(true);
    } finally {
      vi.mocked(useOptionalTaskCenter).mockReturnValue(null);
    }
  });

  it("constrains matched session cards to single-line truncated prompt with hover tooltip", async () => {
    const longTitle =
      "Extremely Long Session Title With Continuous Identifier https://example.com/very/long/session/title/path";
    const longProjectPath =
      "~/code-space/very/deeply/nested/workspace/directory/for/skill-invocations-regression";
    const longPrompt =
      "Use $to-spec to analyze this very long prompt without horizontal overflow across the matched sessions panel: " +
      "https://example.com/path/".repeat(6);

    vi.mocked(listConversationSkillInvocationSessions).mockResolvedValueOnce({
      items: [
        {
          session_id: "conversation-session-long",
          short_id: "long1234",
          title: longTitle,
          adapter_id: "codex",
          project_path: longProjectPath,
          updated_at: "2026-12-26T00:00:00Z",
          turn_count: 1,
          matched_turns: [
            {
              turn_id: "conversation-turn-long-0",
              turn_index: 0,
              prompt_preview: longPrompt,
              mention_count: 1,
              attribution_status: "resolved",
              started_at: "2026-12-26T00:00:00Z",
            },
          ],
        },
      ],
      total_sessions: 1,
      has_more: false,
      next_offset: null,
    });

    const queryClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });

    render(
      <QueryClientProvider client={queryClient}>
        <I18nProvider>
          <TooltipProvider delayDuration={0}>
            <SkillInvocationsPage onJumpToTurn={vi.fn()} />
          </TooltipProvider>
        </I18nProvider>
      </QueryClientProvider>,
    );

    const promptEl = await screen.findByText(longPrompt);
    const turnButton = promptEl.closest("button");
    const sessionCard = promptEl.closest("article");
    const virtualList = promptEl.closest("[data-virtualized-collection]");
    const scrollContent = promptEl.closest(".render-safe-scroll-content");

    expect(scrollContent?.className).toContain("grid-cols-1");
    expect(scrollContent?.className).toContain("min-w-0");
    expect(virtualList?.className).toContain("grid-cols-1");
    expect(virtualList?.className).toContain("min-w-0");

    expect(sessionCard?.className).toContain("min-w-0");
    expect(sessionCard?.className).toContain("overflow-hidden");

    expect(turnButton?.className).toContain("flex");
    expect(turnButton?.className).not.toContain("inline-flex");
    expect(turnButton?.className).toContain("min-w-0");
    expect(turnButton?.className).toContain("max-w-full");
    expect(turnButton?.className).toContain("whitespace-normal");
    expect(turnButton?.className).not.toContain("whitespace-nowrap");

    expect(promptEl.className).toContain("truncate");
    expect(promptEl.className).not.toContain("line-clamp-2");
    expect(promptEl.className).toContain("min-w-0");
    expect(promptEl.className).toContain("flex-1");

    Object.defineProperty(promptEl, "clientWidth", {
      configurable: true,
      get: () => 200,
    });
    Object.defineProperty(promptEl, "scrollWidth", {
      configurable: true,
      get: () => 960,
    });
    Object.defineProperty(promptEl, "clientHeight", {
      configurable: true,
      get: () => 20,
    });
    Object.defineProperty(promptEl, "scrollHeight", {
      configurable: true,
      get: () => 20,
    });

    fireEvent.mouseEnter(promptEl);
    const tooltip = await screen.findByRole("tooltip");
    expect(tooltip.textContent).toBe(longPrompt);
  });
});
