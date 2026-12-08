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
import { AppMountColumnView } from "../../components/mounts/AppMountColumnView";
import { updateProfile } from "../../services/catalog";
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
    updateProfile: vi.fn(async (profile: TargetProfile) => profile),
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

function makeCustomAppProfile(): TargetProfile {
  return {
    app_kind: "custom",
    deployment_strategy: "symlink_to_source",
    display_target_paths: ["~/Library/Application Support/CustomApp/skills"],
    enabled: true,
    exclude: emptyRuleSet(),
    id: "custom-app",
    include: emptyRuleSet(),
    name: "CustomApp",
    safety: { allow_overwrite: false, allow_remove: false },
    supported_kinds: ["skill"],
    target_paths: ["@config/CustomApp/skills"],
  };
}

function makeDefaultOpencodeProfile(): TargetProfile {
  return {
    app_kind: "opencode",
    deployment_strategy: "symlink_to_source",
    display_target_paths: ["~/.config/opencode/skills"],
    enabled: true,
    exclude: emptyRuleSet(),
    id: "opencode",
    include: emptyRuleSet(),
    name: "OpenCode",
    safety: { allow_overwrite: false, allow_remove: false },
    supported_kinds: ["skill"],
    target_paths: ["@config/opencode/skills"],
  };
}

function renderColumnView(profile: TargetProfile) {
  const scope = {
    assetIds: [],
    description: "",
    id: "source-a",
    kind: "source" as const,
    name: "Source A",
  };
  const queryClient = new QueryClient({
    defaultOptions: { mutations: { retry: false }, queries: { retry: false } },
  });
  return render(
    <QueryClientProvider client={queryClient}>
      <I18nProvider i18n={createAppI18nSync("zh")}>
        <AppMountColumnView
          appShortcuts={[]}
          backupTask={null}
          busy={false}
          mountStatusesByAssetId={new Map()}
          onBackupSkill={async () => {}}
          onDeleteProfile={vi.fn()}
          onEditProfile={vi.fn()}
          onRevealPath={vi.fn()}
          onSelectProfile={vi.fn()}
          onSelectScope={vi.fn()}
          onSetSkillMountProfiles={async () => {}}
          onToggleMount={vi.fn()}
          profiles={[profile]}
          scopes={[scope]}
          selectedProfile={profile}
          selectedScope={scope}
          skillAssetById={new Map()}
          sourceById={new Map()}
        />
      </I18nProvider>
    </QueryClientProvider>,
  );
}

async function openEditDialog() {
  fireEvent.click(
    (await screen.findAllByRole("button", { name: "编辑 App" }))[0]!,
  );
  return screen.findByRole("dialog");
}

describe("SkillMountsPage target profile display paths", () => {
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

  it("renders the resolved display path in the profile card and hides the internal anchor", async () => {
    renderPage([makeCustomAppProfile()]);

    expect(
      await screen.findByText("~/Library/Application Support/CustomApp/skills"),
    ).toBeDefined();
    expect(screen.queryByText("@config/CustomApp/skills")).toBeNull();
  });

  it("renders the resolved display path in the column view header and row", () => {
    const { container } = renderColumnView(makeCustomAppProfile());

    expect(container.textContent).toContain(
      "~/Library/Application Support/CustomApp/skills",
    );
    expect(container.textContent).not.toContain("@config/CustomApp/skills");
  });

  it("submits the original portable anchor when only the name changes", async () => {
    renderPage([makeCustomAppProfile()]);
    await openEditDialog();

    fireEvent.change(screen.getByLabelText(/^名称/), {
      target: { value: "Renamed CustomApp" },
    });
    fireEvent.click(screen.getByRole("button", { name: "保存 App" }));

    await waitFor(() => {
      expect(vi.mocked(updateProfile)).toHaveBeenCalledTimes(1);
    });
    expect(vi.mocked(updateProfile).mock.calls[0]![0]).toMatchObject({
      name: "Renamed CustomApp",
      target_paths: ["@config/CustomApp/skills"],
    });
  });

  it("submits the new path when the user edits the path field", async () => {
    renderPage([makeCustomAppProfile()]);
    await openEditDialog();

    fireEvent.change(screen.getByLabelText(/^目标 skills 目录/), {
      target: { value: "~/.config/custom-app/skills" },
    });
    fireEvent.click(screen.getByRole("button", { name: "保存 App" }));

    await waitFor(() => {
      expect(vi.mocked(updateProfile)).toHaveBeenCalledTimes(1);
    });
    expect(vi.mocked(updateProfile).mock.calls[0]![0]).toMatchObject({
      target_paths: ["~/.config/custom-app/skills"],
    });
  });

  it("does not confirm a default app path change for a rename-only save", async () => {
    renderPage([makeDefaultOpencodeProfile()]);
    await openEditDialog();

    fireEvent.change(screen.getByLabelText(/^名称/), {
      target: { value: "OpenCode Renamed" },
    });
    fireEvent.click(screen.getByRole("button", { name: "保存 App" }));

    await waitFor(() => {
      expect(vi.mocked(updateProfile)).toHaveBeenCalledTimes(1);
    });
    expect(screen.queryByText("确认修改默认 App 路径")).toBeNull();
  });

  it("confirms a default app path change when the path genuinely changes", async () => {
    renderPage([makeDefaultOpencodeProfile()]);
    await openEditDialog();

    fireEvent.change(screen.getByLabelText(/^目标 skills 目录/), {
      target: { value: "~/.config/opencode/other-skills" },
    });
    fireEvent.click(screen.getByRole("button", { name: "保存 App" }));

    expect(
      (await screen.findAllByText("确认修改默认 App 路径")).length,
    ).toBeGreaterThan(0);
    expect(vi.mocked(updateProfile)).not.toHaveBeenCalled();
  });
});
