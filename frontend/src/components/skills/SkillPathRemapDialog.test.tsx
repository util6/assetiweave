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
import { catalogKeys } from "../../app/query/catalogQueries";
import { conversationKeys } from "../../app/query/conversationQueries";
import { I18nProvider } from "../../i18n/I18nProvider";
import { listSourceAssets, listSources } from "../../services/catalog";
import {
  deleteSkillLocalPathRemapping,
  listSkillLocalPathRemappings,
  saveSkillLocalPathRemapping,
} from "../../services/skills/skills";
import { SkillPathRemapDialog } from "./SkillPathRemapDialog";

vi.mock("../../services/skills/skills", async () => {
  const actual = await vi.importActual<
    typeof import("../../services/skills/skills")
  >("../../services/skills/skills");
  return {
    ...actual,
    listSkillLocalPathRemappings: vi.fn(),
    saveSkillLocalPathRemapping: vi.fn(),
    deleteSkillLocalPathRemapping: vi.fn(),
  };
});

vi.mock("../../services/catalog", async () => {
  const actual = await vi.importActual<typeof import("../../services/catalog")>(
    "../../services/catalog",
  );
  return {
    ...actual,
    listSourceAssets: vi.fn(),
    listSources: vi.fn(),
  };
});

beforeEach(() => {
  vi.stubGlobal("localStorage", {
    getItem: () => "en",
    setItem: vi.fn(),
  });
  vi.stubGlobal("navigator", { language: "en-US" });
  vi.mocked(listSourceAssets).mockResolvedValue([
    {
      id: "sk-local",
      source_id: "src-local",
      slug: "my-local",
      name: "my-local",
      kind: "skill",
      format: "directory",
      relative_path: "skills/my-local/SKILL.md",
      stored_path: "/this-pc/skills/my-local/SKILL.md",
      discovered_at: "2026-01-01T00:00:00Z",
      updated_at: "2026-01-01T00:00:00Z",
    },
    {
      id: "sk-disabled",
      source_id: "src-off",
      slug: "disabled-skill",
      name: "disabled-skill",
      kind: "skill",
      format: "directory",
      relative_path: "skills/disabled/SKILL.md",
      stored_path: "/this-pc/disabled/SKILL.md",
      discovered_at: "2026-01-01T00:00:00Z",
      updated_at: "2026-01-01T00:00:00Z",
    },
  ]);
  vi.mocked(listSources).mockResolvedValue([
    {
      id: "src-local",
      name: "Local Notes",
      kind: "local",
      root_path: "/this-pc/skills",
      scan_root: "/this-pc/skills",
      scanner_kind: "skill",
      source_origin: "local_folder",
      include_globs: ["**/SKILL.md"],
      exclude_globs: [],
      enabled: true,
      priority: 0,
    },
    {
      id: "src-off",
      name: "Disabled Src",
      kind: "local",
      root_path: "/this-pc/disabled",
      scan_root: "/this-pc/disabled",
      scanner_kind: "skill",
      source_origin: "local_folder",
      include_globs: ["**/SKILL.md"],
      exclude_globs: [],
      enabled: false,
      priority: 1,
    },
  ]);
  vi.mocked(listSkillLocalPathRemappings).mockResolvedValue([]);
  vi.mocked(saveSkillLocalPathRemapping).mockResolvedValue({
    raw_path_key: "/other-pc/notes/my-local/skill.md",
    target_skill_id: "sk-local",
  });
  vi.mocked(deleteSkillLocalPathRemapping).mockResolvedValue(true);
});

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

describe("SkillPathRemapDialog", () => {
  it("lists only enabled tracked skills, saves mapping, and invalidates skills domain caches", async () => {
    const queryClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });
    queryClient.setQueryData(catalogKeys.assets("skill"), []);
    queryClient.setQueryData(catalogKeys.skillLocalPathRemappings(), []);
    queryClient.setQueryData(conversationKeys.detail("session", "s-1"), {});
    queryClient.setQueryData(
      conversationKeys.skillInvocationOverview("", "all"),
      {},
    );
    queryClient.setQueryData(
      conversationKeys.skillInvocationSessions("sk-local", null, "", true),
      [],
    );
    queryClient.setQueryData(conversationKeys.skillInvocationStats(), {});
    const onClose = vi.fn();

    render(
      <QueryClientProvider client={queryClient}>
        <I18nProvider>
          <SkillPathRemapDialog
            onClose={onClose}
            open
            rawPath="/other-pc/notes/my-local/SKILL.md"
            skillSlug="my-local"
          />
        </I18nProvider>
      </QueryClientProvider>,
    );

    await waitFor(() => {
      expect(screen.getByText("Local Notes")).toBeTruthy();
    });
    expect(screen.queryByText("Disabled Src")).toBeNull();

    fireEvent.click(
      document.querySelector('[data-remap-candidate-id="sk-local"]')!,
    );
    fireEvent.click(screen.getByRole("button", { name: "Save mapping" }));

    await waitFor(() => {
      expect(saveSkillLocalPathRemapping).toHaveBeenCalledWith(
        "/other-pc/notes/my-local/SKILL.md",
        "sk-local",
      );
      expect(onClose).toHaveBeenCalled();
    });
    expect(
      queryClient.getQueryState(conversationKeys.detail("session", "s-1"))
        ?.isInvalidated,
    ).toBe(true);
    expect(
      queryClient.getQueryState(
        conversationKeys.skillInvocationOverview("", "all"),
      )?.isInvalidated,
    ).toBe(true);
    expect(
      queryClient.getQueryState(
        conversationKeys.skillInvocationSessions("sk-local", null, "", true),
      )?.isInvalidated,
    ).toBe(true);
    expect(
      queryClient.getQueryState(conversationKeys.skillInvocationStats())
        ?.isInvalidated,
    ).toBe(true);
    // Seeded cache suppressed initial fetch on mount; invalidation triggered the single refetch.
    await waitFor(() => {
      expect(listSkillLocalPathRemappings).toHaveBeenCalledTimes(1);
    });
  });

  it("clears existing mapping using canonical raw_path_key even for dir-vs-SKILL.md mismatch", async () => {
    vi.mocked(listSkillLocalPathRemappings).mockResolvedValue([
      {
        raw_path_key: "/other-pc/notes/my-local/skill.md",
        target_skill_id: "sk-local",
      },
    ]);
    const queryClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });
    queryClient.setQueryData(conversationKeys.skillInvocationStats(), {});
    const onClose = vi.fn();

    render(
      <QueryClientProvider client={queryClient}>
        <I18nProvider>
          <SkillPathRemapDialog
            currentSkillId="sk-local"
            onClose={onClose}
            open
            rawPath="/other-pc/notes/my-local"
            skillSlug="my-local"
          />
        </I18nProvider>
      </QueryClientProvider>,
    );

    const clearBtn = await screen.findByRole("button", {
      name: "Clear mapping",
    });
    fireEvent.click(clearBtn);

    await waitFor(() => {
      expect(deleteSkillLocalPathRemapping).toHaveBeenCalledWith(
        "/other-pc/notes/my-local/skill.md",
      );
    });
    expect(onClose).toHaveBeenCalled();
    expect(
      queryClient.getQueryState(conversationKeys.skillInvocationStats())
        ?.isInvalidated,
    ).toBe(true);
  });

  it("renders manage mode empty state and removes saved entries", async () => {
    vi.mocked(listSkillLocalPathRemappings).mockResolvedValueOnce([]);
    const emptyClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });

    const { unmount } = render(
      <QueryClientProvider client={emptyClient}>
        <I18nProvider>
          <SkillPathRemapDialog
            onClose={vi.fn()}
            open
            rawPath={null}
            rawPathKey={null}
          />
        </I18nProvider>
      </QueryClientProvider>,
    );

    await waitFor(() => {
      expect(screen.getByText("No saved local path mappings.")).toBeTruthy();
    });
    unmount();

    vi.mocked(listSkillLocalPathRemappings).mockResolvedValue([
      {
        raw_path_key: "/other-pc/saved/skill.md",
        target_skill_id: "sk-local",
      },
    ]);
    const populatedClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });
    render(
      <QueryClientProvider client={populatedClient}>
        <I18nProvider>
          <SkillPathRemapDialog
            onClose={vi.fn()}
            open
            rawPath={null}
            rawPathKey={null}
          />
        </I18nProvider>
      </QueryClientProvider>,
    );

    const removeBtn = await screen.findByRole("button", { name: "Remove" });
    fireEvent.click(removeBtn);
    await waitFor(() => {
      expect(deleteSkillLocalPathRemapping).toHaveBeenCalledWith(
        "/other-pc/saved/skill.md",
      );
    });
  });

  it("does not cross-collide different users' home directories", async () => {
    vi.mocked(listSkillLocalPathRemappings).mockResolvedValue([
      {
        raw_path_key: "/users/alice/notes/my-local/skill.md",
        target_skill_id: "sk-local",
      },
    ]);
    const queryClient = new QueryClient({
      defaultOptions: { queries: { retry: false } },
    });

    render(
      <QueryClientProvider client={queryClient}>
        <I18nProvider>
          <SkillPathRemapDialog
            onClose={vi.fn()}
            open
            rawPath="/Users/bob/notes/my-local/SKILL.md"
            skillSlug="my-local"
          />
        </I18nProvider>
      </QueryClientProvider>,
    );

    await waitFor(() => {
      expect(screen.getByText("Local Notes")).toBeTruthy();
    });
    expect(screen.queryByRole("button", { name: "Clear mapping" })).toBeNull();
  });
});
