/* @vitest-environment jsdom */

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { I18nProvider } from "../../i18n/I18nProvider";
import {
  listConversationSkillInvocationOverview,
  startConversationSkillBackfill,
} from "../../services/conversations";
import { useConversationUiStore } from "../../store/ui/conversationUiStore";
import { SkillInvocationsPage } from "../../pages/conversations/SkillInvocationsPage";
import { listSkillLocalPathRemappings } from "../../services/skills/skills";
import { useOptionalTaskCenter } from "../../app/backgroundTasks/TaskCenterProvider";

vi.mock("../../app/backgroundTasks/TaskCenterProvider", () => ({
  useOptionalTaskCenter: vi.fn(() => null),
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

vi.mock("../../services/conversations", async () => {
  const actual = await vi.importActual<
    typeof import("../../services/conversations")
  >("../../services/conversations");
  return {
    ...actual,
    listConversationSkillInvocationOverview: vi.fn().mockResolvedValue({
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
    }),
    listConversationSkillInvocationSessions: vi.fn().mockResolvedValue([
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
            attribution_status: "resolved",
            started_at: "2026-12-26T00:00:00Z",
          },
        ],
      },
    ]),
    startConversationSkillBackfill: vi.fn().mockResolvedValue("task-backfill-1"),
  };
});

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
  useConversationUiStore.getState().reset();
});

describe("SkillInvocationsPage", () => {
  it("lists tracked skills, switches tabs/search, and jumps straight to target turn", async () => {
    const queryClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });
    const onJumpToTurn = vi.fn();

    render(
      <QueryClientProvider client={queryClient}>
        <I18nProvider>
          <SkillInvocationsPage onJumpToTurn={onJumpToTurn} />
        </I18nProvider>
      </QueryClientProvider>,
    );

    await waitFor(() => {
      expect(screen.getByText("Spec Session")).toBeTruthy();
    });
    expect(screen.getByText("2 mentions")).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: /Jump to turn/i }));
    expect(onJumpToTurn).toHaveBeenCalledWith({
      sessionId: "conversation-session-abc",
      turnId: "conversation-turn-0",
      origin: { skillId: "sk-1", rawPathKey: null },
    });

    fireEvent.change(
      screen.getByPlaceholderText(/Search skill name/i),
      { target: { value: "spec" } },
    );
    await waitFor(() => {
      expect(listConversationSkillInvocationOverview).toHaveBeenCalledWith({
        query: "spec",
        filter: "all",
      });
    });

    fireEvent.click(screen.getByRole("button", { name: "Needs remapping" }));
    await waitFor(() => {
      expect(listConversationSkillInvocationOverview).toHaveBeenCalledWith({
        query: "spec",
        filter: "needs_remapping",
      });
    });
  });

  it("auto-selects and scrolls to a pre-set selectedSkillInvocationTarget", async () => {
    const queryClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });
    const scrollIntoView = vi.fn();
    Element.prototype.scrollIntoView = scrollIntoView;
    useConversationUiStore
      .getState()
      .setSelectedSkillInvocationTarget({ skillId: "sk-2", rawPathKey: null });

    render(
      <QueryClientProvider client={queryClient}>
        <I18nProvider>
          <SkillInvocationsPage onJumpToTurn={vi.fn()} />
        </I18nProvider>
      </QueryClientProvider>,
    );

    await waitFor(() => {
      expect(scrollIntoView).toHaveBeenCalledWith({
        block: "nearest",
        behavior: "smooth",
      });
    });
  });

  it("opens SkillPathRemapDialog from the needs_remapping detail header", async () => {
    vi.mocked(listSkillLocalPathRemappings).mockResolvedValue([]);
    const queryClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });

    render(
      <QueryClientProvider client={queryClient}>
        <I18nProvider>
          <SkillInvocationsPage onJumpToTurn={vi.fn()} />
        </I18nProvider>
      </QueryClientProvider>,
    );

    fireEvent.click(screen.getByRole("button", { name: "Needs remapping" }));
    const remapButton = await screen.findByRole("button", {
      name: /Remap path/i,
    });
    fireEvent.click(remapButton);

    await waitFor(() => {
      expect(screen.getByText("Remap local Skill path")).toBeTruthy();
    });
  });

  it("triggers historical Skill invocation backfill task from header", async () => {
    const queryClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });

    render(
      <QueryClientProvider client={queryClient}>
        <I18nProvider>
          <SkillInvocationsPage onJumpToTurn={vi.fn()} />
        </I18nProvider>
      </QueryClientProvider>,
    );

    const backfillButton = await screen.findByRole("button", {
      name: /Backfill history/i,
    });
    fireEvent.click(backfillButton);

    await waitFor(() => {
      expect(startConversationSkillBackfill).toHaveBeenCalledTimes(1);
    });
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
    const queryClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });

    try {
      render(
        <QueryClientProvider client={queryClient}>
          <I18nProvider>
            <SkillInvocationsPage onJumpToTurn={vi.fn()} />
          </I18nProvider>
        </QueryClientProvider>,
      );

      const backfillButton = (await screen.findByRole("button", {
        name: /Backfill history/i,
      })) as HTMLButtonElement;
      expect(backfillButton.disabled).toBe(true);
    } finally {
      vi.mocked(useOptionalTaskCenter).mockReturnValue(null);
    }
  });
});
