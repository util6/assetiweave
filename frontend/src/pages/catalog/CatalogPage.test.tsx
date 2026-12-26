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
import type { CatalogController } from "../../hooks/catalog/useCatalogController";
import { I18nProvider } from "../../i18n/I18nProvider";
import { WorkspaceContext } from "../../router/WorkspaceContext";
import { getSkillInvocationStats } from "../../services/catalog";
import { resetWorkspaceUiStores } from "../../store/ui/resetWorkspaceUiStores";
import type { Asset } from "../../types";
import { CatalogPage } from "./CatalogPage";

vi.mock("../../services/catalog", async () => {
  const actual = await vi.importActual<typeof import("../../services/catalog")>(
    "../../services/catalog",
  );
  return {
    ...actual,
    getSkillInvocationStats: vi.fn(),
  };
});

vi.mock("../../app/backgroundTasks/SkillBackupProvider", () => ({
  useSkillBackup: () => ({
    startBackup: vi.fn(),
    task: null,
  }),
}));

const skillAssets: Asset[] = [
  {
    id: "sk-canonical",
    source_id: "src-a",
    name: "alpha",
    kind: "skill",
    format: "directory",
    relative_path: "skills/alpha/SKILL.md",
    stored_path: "/repo-a/skills/alpha/SKILL.md",
    discovered_at: "2026-01-01T00:00:00Z",
    updated_at: "2026-01-01T00:00:00Z",
    hidden_asset_ids: ["sk-hidden"],
  },
  {
    id: "sk-high",
    source_id: "src-a",
    name: "beta",
    kind: "skill",
    format: "directory",
    relative_path: "skills/beta/SKILL.md",
    stored_path: "/repo-a/skills/beta/SKILL.md",
    discovered_at: "2026-01-02T00:00:00Z",
    updated_at: "2026-01-02T00:00:00Z",
  },
];

function makeCatalog(assets: Asset[]): CatalogController {
  return {
    appShortcuts: [],
    assetMountStatuses: [],
    assets,
    busy: false,
    error: null,
    expandedIds: new Set<string>(),
    loading: false,
    overview: {
      source_count: 1,
      asset_count: assets.length,
      profile_count: 1,
      last_scan_status: "idle",
    },
    profiles: [],
    query: "",
    refreshAll: vi.fn().mockResolvedValue(undefined),
    refreshMountStatus: vi.fn().mockResolvedValue(undefined),
    refreshingMountStatus: false,
    revealPath: vi.fn().mockResolvedValue(undefined),
    setQuery: vi.fn(),
    sources: [
      {
        id: "src-a",
        name: "Repo A",
        kind: "local",
        root_path: "/repo-a",
        scanner_kind: "skill",
        source_origin: "git_repo",
        include_globs: ["**/SKILL.md"],
        exclude_globs: [],
        enabled: true,
        priority: 0,
      },
    ],
    toggleAsset: vi.fn(),
    toggleMountProfile: vi.fn().mockResolvedValue(undefined),
  } as unknown as CatalogController;
}

function renderCatalogPage(openSkillInvocations = vi.fn()) {
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  return {
    openSkillInvocations,
    ...render(
      <QueryClientProvider client={queryClient}>
        <I18nProvider>
          <WorkspaceContext.Provider
            value={{
              activeAssetKind: "skill",
              activeNavId: "skills",
              activeSubNavId: "overview",
              navigate: vi.fn(),
              openSkillInvocations,
              setReturnOrigin: vi.fn(),
            } as never}
          >
            <CatalogPage
              catalog={makeCatalog(skillAssets)}
              onManualOpen={vi.fn()}
              onOpenSettings={vi.fn()}
            />
          </WorkspaceContext.Provider>
        </I18nProvider>
      </QueryClientProvider>,
    ),
  };
}

beforeEach(() => {
  resetWorkspaceUiStores();
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      unobserve() {}
      disconnect() {}
    },
  );
  vi.stubGlobal("localStorage", {
    getItem: () => "en",
    setItem: vi.fn(),
  });
  vi.stubGlobal("navigator", { language: "en-US" });
  vi.mocked(getSkillInvocationStats).mockResolvedValue({
    by_skill_id: {
      "sk-canonical": {
        skill_id: "sk-canonical",
        turn_count: 0,
        session_count: 0,
        ambiguous_turn_count: 0,
      },
      "sk-hidden": {
        skill_id: "sk-hidden",
        turn_count: 7,
        session_count: 3,
        ambiguous_turn_count: 0,
      },
      "sk-high": {
        skill_id: "sk-high",
        turn_count: 2,
        session_count: 1,
        ambiguous_turn_count: 0,
      },
    },
    total_turn_invocations: 9,
    total_invoked_skills: 2,
  });
});

afterEach(() => {
  cleanup();
  resetWorkspaceUiStores();
  vi.clearAllMocks();
});

describe("CatalogPage invocation counts", () => {
  it("shows PageMetrics total, rolls up hidden duplicate calls, jumps to invoked copy, and resets sort direction to desc", async () => {
    const { openSkillInvocations } = renderCatalogPage();

    await waitFor(() => {
      expect(screen.getByText("9")).toBeTruthy();
    });

    const alphaMetric = screen.getByRole("button", {
      name: /7 conversation invocations for alpha/i,
    });
    fireEvent.click(alphaMetric);
    expect(openSkillInvocations).toHaveBeenCalledWith("sk-hidden");

    fireEvent.click(screen.getByRole("button", { name: /toggle sort direction/i }));
    const sortTrigger = screen.getByRole("button", { name: "Sort" });
    fireEvent.pointerDown(sortTrigger, { button: 0, ctrlKey: false });
    const invocationsOption = await screen.findByText("By invocations");
    fireEvent.click(invocationsOption);

    await waitFor(() => {
      const ids = [...document.querySelectorAll("[data-asset-id]")].map((el) =>
        el.getAttribute("data-asset-id"),
      );
      expect(ids).toEqual(["sk-canonical", "sk-high"]);
    });
  });

  it("shows placeholder dash instead of fake zero when stats query fails", async () => {
    vi.mocked(getSkillInvocationStats).mockRejectedValueOnce(
      new Error("ipc failed"),
    );
    renderCatalogPage();

    await waitFor(() => {
      expect(
        screen.getAllByRole("button", { name: /Invocation count unavailable/i })
          .length,
      ).toBe(2);
    });
    expect(screen.getAllByText("—").length).toBeGreaterThanOrEqual(3);
  });
});
