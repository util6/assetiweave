// @vitest-environment jsdom

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { SkillBackupProvider } from "../../app/backgroundTasks/SkillBackupProvider";
import {
  QueryScopeContext,
  type QueryScopeContextValue,
} from "../../app/query/QueryScopeProvider";
import { defaultAppProfileIds } from "../../config/appIdentity";
import { createAppI18nSync } from "../../i18n/createAppI18n";
import { I18nProvider } from "../../i18n/I18nProvider";
import type { AppKind, TargetProfile } from "../../types";
import { SkillMountsPage } from "./SkillMountsPage";

vi.mock("../../services/catalog", async (importOriginal) => {
  const actual =
    await importOriginal<typeof import("../../services/catalog")>();
  return {
    ...actual,
    listSkillGroups: vi.fn(async () => []),
    getSkillBackupTask: vi.fn(async () => null),
    subscribeSkillBackupTasks: vi.fn(async () => () => {}),
  };
});

const EXPECTED_DEFAULT_BRANDS = [
  "Claude Code",
  "Codex",
  "Gemini",
  "OpenCode",
  "Cursor",
  "Antigravity",
  "OpenClaw",
  "Kiro",
  "ZCode",
  "Qoder",
  "Hermes",
  "CodeBuddy",
  "WorkBuddy",
];

const scopeValue: QueryScopeContextValue = {
  scope: { tenantId: "default", epoch: 1 },
  activeTenant: null,
  tenants: [],
  loading: false,
  tenantBusy: false,
  error: null,
  switchActiveTenant: () => Promise.reject(new Error("not implemented")),
  createLocalTenant: () => Promise.reject(new Error("not implemented")),
  reloadTenants: async () => {},
};

function emptyRuleSet() {
  return { groups: [], kinds: [], path_patterns: [], sources: [], tags: [] };
}

function makeDefaultProfiles(): TargetProfile[] {
  return defaultAppProfileIds.map((id) => ({
    app_kind: id as AppKind,
    deployment_strategy: "symlink_to_source",
    enabled: true,
    exclude: emptyRuleSet(),
    id,
    include: emptyRuleSet(),
    name: id,
    safety: { allow_overwrite: false, allow_remove: false },
    supported_kinds: ["skill"],
    target_paths: [`/tmp/profiles/${id}`],
  }));
}

function renderPage(profiles: TargetProfile[]) {
  const queryClient = new QueryClient({
    defaultOptions: { mutations: { retry: false }, queries: { retry: false } },
  });

  return render(
    <QueryClientProvider client={queryClient}>
      <QueryScopeContext.Provider value={scopeValue}>
        <I18nProvider i18n={createAppI18nSync("zh")}>
          <SkillBackupProvider>
            <SkillMountsPage
              appShortcuts={[]}
              assetMountStatuses={[]}
              assets={[]}
              onCatalogRefresh={async () => {}}
              onManualOpen={vi.fn()}
              onNotifyError={vi.fn()}
              onOpenSettings={vi.fn()}
              onReady={vi.fn()}
              onRefreshMountStatus={async () => {}}
              onRefreshProfiles={async () => {}}
              onRevealPath={vi.fn()}
              onSaveAppShortcuts={async () => []}
              onSetSkillMountProfiles={async () => {}}
              onToggleMount={vi.fn()}
              profiles={profiles}
              refreshingMountStatus={false}
              sources={[]}
            />
          </SkillBackupProvider>
        </I18nProvider>
      </QueryScopeContext.Provider>
    </QueryClientProvider>,
  );
}

describe("SkillMountsPage default app profiles", () => {
  afterEach(() => {
    cleanup();
    vi.unstubAllGlobals();
    vi.clearAllMocks();
  });

  beforeEach(() => {
    vi.clearAllMocks();
    Element.prototype.scrollIntoView = vi.fn();
    vi.stubGlobal(
      "ResizeObserver",
      class {
        disconnect() {}
        observe() {}
        unobserve() {}
      },
    );
  });

  it("offers exactly the 13 default target Profile brands with canonical names and no web-only brands", async () => {
    renderPage(makeDefaultProfiles());

    const importButton = await screen.findByRole("button", {
      name: "导入 App",
    });
    await waitFor(() => {
      expect(
        (
          screen.getByRole("button", {
            name: "导入 App",
          }) as HTMLButtonElement
        ).disabled,
      ).toBe(false);
    });
    fireEvent.click(importButton);

    const dialog = await screen.findByRole("dialog");
    const nativeOptions = Array.from(dialog.querySelectorAll("select option"));
    const optionLabels = nativeOptions.map(
      (option) => option.textContent?.trim() ?? "",
    );

    expect(optionLabels.filter((label) => label !== "Custom")).toEqual(
      EXPECTED_DEFAULT_BRANDS,
    );
    expect(optionLabels).toContain("Kiro");
    expect(optionLabels).toContain("ZCode");
    expect(optionLabels).toContain("Qoder");
    expect(optionLabels).toContain("Hermes");
    expect(optionLabels).toContain("CodeBuddy");
    expect(optionLabels).toContain("WorkBuddy");
    expect(optionLabels).not.toContain("ChatGPT");
    expect(optionLabels).not.toContain("Qwen");
  });

  it("renders canonical brand labels in the toolbar app-kind filter for all 13 default profiles", async () => {
    renderPage(makeDefaultProfiles());

    const filterTrigger = await screen.findByRole("button", {
      name: /App 类型/,
    });
    fireEvent.pointerDown(filterTrigger, { button: 0, ctrlKey: false });

    for (const brand of EXPECTED_DEFAULT_BRANDS) {
      expect(await screen.findByText(`${brand} (1)`)).toBeDefined();
    }
    expect(screen.queryByText(/ChatGPT/)).toBeNull();
    expect(screen.queryByText(/Qwen/)).toBeNull();
  });
});
