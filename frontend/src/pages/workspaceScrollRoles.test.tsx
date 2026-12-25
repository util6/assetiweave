// @vitest-environment jsdom

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import type { ReactElement } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { CatalogTaskProvider } from "../app/backgroundTasks/CatalogTaskProvider";
import { SkillBackupProvider } from "../app/backgroundTasks/SkillBackupProvider";
import type { CatalogController } from "../hooks/catalog/useCatalogController";
import { createAppI18nSync } from "../i18n/createAppI18n";
import { I18nProvider } from "../i18n/I18nProvider";
import type { Asset, AssetGroupDetail, Source, TargetProfile } from "../types";
import { TooltipProvider } from "../components/ui/tooltip";
import { CatalogPage } from "./catalog/CatalogPage";
import { SkillGroupsPage } from "./groups/SkillGroupsPage";
import { SkillMountsPage } from "./mounts/SkillMountsPage";
import { SourcesPage } from "./sources/SourcesPage";
import { AiProvidersPage } from "./ai-providers/AiProvidersPage";
import { AiCapabilitiesPage } from "./ai-capabilities/AiCapabilitiesPage";

vi.mock("../services/agentProviders", () => ({
  listProviderStatuses: async () => [
    {
      instance_id: "claude",
      driver: "claude",
      display_name: "Claude Code",
      enabled: true,
      installed: true,
      available: true,
      state: "ready",
      auth_status: "authenticated",
      version: "1.2.3",
      capabilities: {},
      models: [],
      checked_at: "2026-12-11T00:00:00Z",
    },
  ],
  listProviderInstances: async () => [
    {
      instanceId: "claude",
      driver: "claude",
      runtimeDriver: "claude",
      displayName: "Claude Code",
      enabled: true,
      storageLayout: "native_primary",
      envVars: [],
      modelPreferences: [],
    },
  ],
  listProviderRuntimes: async () => [],
  checkProviderRuntime: vi.fn(),
  setProviderInstanceEnabled: vi.fn(),
  updateProviderInstance: vi.fn(),
  deleteProviderInstance: vi.fn(),
  updateProviderInstanceModels: vi.fn(),
  updateProviderInstanceRuntimeParams: vi.fn(),
  updateProviderInstanceEnvVars: vi.fn(),
  updateProviderInstanceModelPreferences: vi.fn(),
  verifyProviderInstanceModel: vi.fn(),
  listAccountUsageSources: async () => [],
  refreshAccountUsageSources: async () => ({ id: "task-quota-auto" }),
  refreshAccountUsageSource: vi.fn(),
  listAccountImportAdapters: async () => [],
  previewAccountImport: vi.fn(),
  applyAccountImport: vi.fn(),
  listGatewayTemplates: async () => [],
  createGatewayInstance: vi.fn(),
  startOfficialOAuthLogin: vi.fn(),
  registerCustomProviderRuntime: vi.fn(),
  getAcpMarketCatalog: async () => ({
    source: "builtin_fallback",
    offline: true,
    fetchedAt: null,
    cachedAt: null,
    notice: null,
    entries: [],
  }),
  getAiBusinessBindings: async () => ({ slots: [] }),
  refreshAcpMarketCatalog: vi.fn(),
  checkAcpMarketUpdates: vi.fn(),
  installAcpMarketRuntime: vi.fn(),
  upgradeAcpMarketRuntime: vi.fn(),
  uninstallProviderRuntime: vi.fn(),
}));

const mockSource: Source = {
  default_kind: "skill",
  enabled: true,
  exclude_globs: [],
  id: "src-1",
  include_globs: ["**/SKILL.md"],
  kind: "local",
  last_scan_status: "ok",
  last_scanned_at: "2026-11-01T00:00:00Z",
  name: "Demo Source",
  priority: 100,
  root_path: "/tmp/demo-source",
  scan_root: "/tmp/demo-source",
  scanner_kind: "skill",
  source_origin: "local_folder",
};

const mockAsset: Asset = {
  content_hash: "hash-a",
  description: "Demo skill description",
  discovered_at: "2026-11-01T00:00:00Z",
  format: "directory",
  id: "asset-1",
  kind: "skill",
  name: "Demo Skill",
  relative_path: "skill-a/SKILL.md",
  source_id: "src-1",
  stored_path: "/tmp/demo-source/skill-a/SKILL.md",
  updated_at: "2026-11-01T00:00:00Z",
};

const mockProfile: TargetProfile = {
  app_kind: "claude",
  deployment_strategy: "symlink_to_source",
  enabled: true,
  exclude: { groups: [], kinds: [], path_patterns: [], sources: [], tags: [] },
  id: "claude",
  include: { groups: [], kinds: [], path_patterns: [], sources: [], tags: [] },
  name: "Claude Code",
  safety: { allow_overwrite: false, allow_remove: false },
  supported_kinds: ["skill"],
  target_paths: ["/tmp/claude/skills"],
};

const mockGroup: AssetGroupDetail = {
  group: {
    asset_kind: "skill",
    color: "#8c909f",
    created_at: "2026-11-01T00:00:00Z",
    description: "Core group",
    enabled: true,
    id: "group-1",
    name: "Core Skills",
    rules: {
      name_contains: null,
      relative_path_globs: [],
      source_ids: [],
    },
    sort_order: 1,
    updated_at: "2026-11-01T00:00:00Z",
  },
  manual_asset_ids: ["asset-1"],
  members: [{ asset_id: "asset-1", origin: "manual" }],
};

vi.mock("../services/catalog", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../services/catalog")>();
  return {
    ...actual,
    getCatalogTask: vi.fn(async () => null),
    getSkillBackupTask: vi.fn(async () => null),
    listAssets: vi.fn(async () => [mockAsset]),
    listSkillGroups: vi.fn(async () => [mockGroup]),
    listSkillSources: vi.fn(async () => [mockSource]),
    listSourceAssets: vi.fn(async () => [mockAsset]),
    listSources: vi.fn(async () => [mockSource]),
    subscribeCatalogTasks: vi.fn(async () => () => {}),
    subscribeSkillBackupTasks: vi.fn(async () => () => {}),
  };
});

const i18n = createAppI18nSync("zh");

function renderWithShellProviders(ui: ReactElement) {
  const queryClient = new QueryClient({
    defaultOptions: { mutations: { retry: false }, queries: { retry: false } },
  });
  return render(
    <QueryClientProvider client={queryClient}>
      <I18nProvider i18n={i18n}>
        <TooltipProvider delayDuration={0}>
          <CatalogTaskProvider>
            <SkillBackupProvider>{ui}</SkillBackupProvider>
          </CatalogTaskProvider>
        </TooltipProvider>
      </I18nProvider>
    </QueryClientProvider>,
  );
}

describe("Prototype A 工作区壳层与主/副滚动面 DOM 契约", () => {
  afterEach(() => {
    cleanup();
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
  });

  beforeEach(() => {
    vi.clearAllMocks();
    Element.prototype.scrollIntoView = vi.fn();
    Object.defineProperty(HTMLElement.prototype, "clientHeight", {
      configurable: true,
      get(this: HTMLElement) {
        return this.hasAttribute("data-render-safe-scroll-surface") ? 560 : 0;
      },
    });
    Object.defineProperty(HTMLElement.prototype, "scrollHeight", {
      configurable: true,
      get(this: HTMLElement) {
        return this.hasAttribute("data-render-safe-scroll-surface") ? 1800 : 0;
      },
    });
    vi.stubGlobal(
      "ResizeObserver",
      class {
        disconnect() {}
        observe() {}
        unobserve() {}
      },
    );
  });

  it("CatalogPage 使用有界壳层与单一 primary 滚动面驱动页头折叠", async () => {
    const catalogStub = {
      appShortcuts: [],
      applyAssetUpdate: vi.fn(),
      assetMountStatuses: [],
      assets: [mockAsset],
      busy: false,
      expandedIds: new Set<string>(),
      loading: false,
      overview: { asset_count: 1, profile_count: 1, source_count: 1 },
      profiles: [mockProfile],
      query: "",
      refreshMountStatus: vi.fn(async () => {}),
      refreshingMountStatus: false,
      removeAsset: vi.fn(),
      revealPath: vi.fn(async () => {}),
      setQuery: vi.fn(),
      sources: [mockSource],
      toggleAsset: vi.fn(),
      toggleMountProfile: vi.fn(async () => {}),
    } as unknown as CatalogController;

    const { container } = renderWithShellProviders(
      <CatalogPage
        catalog={catalogStub}
        onManualOpen={vi.fn()}
        onOpenSettings={vi.fn()}
      />,
    );

    expect(container.querySelector(".app-bounded-route")).toBeTruthy();
    expect(container.querySelector("[data-workspace-toolbar]")).toBeTruthy();

    const header = container.querySelector<HTMLElement>("[data-collapsed]");
    const primaries = container.querySelectorAll<HTMLElement>(
      '[data-scroll-role="primary"]',
    );
    expect(header?.getAttribute("data-collapsed")).toBe("false");
    expect(primaries).toHaveLength(1);

    act(() => {
      primaries[0]!.scrollTop = 400;
      fireEvent.scroll(primaries[0]!, { target: { scrollTop: 400 } });
    });
    expect(header?.getAttribute("data-collapsed")).toBe("true");
  });

  it("SourcesPage 与 SkillGroupsPage 在列表/双栏模式下均严格隔离 local 左栏与 primary 右栏", async () => {
    const columnsLabel = i18n.t("toolbar.view.columns");

    // 1. SourcesPage
    const sourcesRender = renderWithShellProviders(
      <SourcesPage
        appShortcuts={[]}
        assetMountStatuses={[]}
        assets={[mockAsset]}
        expandedAssetIds={new Set<string>()}
        onApplyAssetUpdate={vi.fn()}
        onAssetReveal={vi.fn()}
        onCatalogRefresh={async () => {}}
        onManualOpen={vi.fn()}
        onOpenSettings={vi.fn()}
        onRefreshMountStatus={async () => {}}
        onRemoveAsset={vi.fn()}
        onSetSourceMountProfile={async () => {}}
        onToggleAsset={vi.fn()}
        onToggleMount={vi.fn()}
        profiles={[mockProfile]}
        refreshingMountStatus={false}
      />,
    );

    await screen.findByText("Demo Source");
    expect(
      sourcesRender.container.querySelector(".app-bounded-route"),
    ).toBeTruthy();
    expect(
      sourcesRender.container.querySelectorAll('[data-scroll-role="primary"]'),
    ).toHaveLength(1);

    fireEvent.click(screen.getByRole("button", { name: columnsLabel }));
    await waitFor(() => {
      expect(
        sourcesRender.container.querySelectorAll('[data-scroll-role="local"]'),
      ).toHaveLength(2);
      expect(
        sourcesRender.container.querySelectorAll(
          '[data-scroll-role="primary"]',
        ),
      ).toHaveLength(1);
    });
    const sourcesHeader =
      sourcesRender.container.querySelector<HTMLElement>("[data-collapsed]");
    const sourcesLocal = sourcesRender.container.querySelector<HTMLElement>(
      '[data-scroll-role="local"]',
    );
    const sourcesPrimary = sourcesRender.container.querySelector<HTMLElement>(
      '[data-scroll-role="primary"]',
    );
    expect(sourcesHeader?.getAttribute("data-collapsed")).toBe("false");
    act(() => {
      sourcesLocal!.scrollTop = 300;
      fireEvent.scroll(sourcesLocal!, { target: { scrollTop: 300 } });
    });
    expect(sourcesHeader?.getAttribute("data-collapsed")).toBe("false");
    act(() => {
      sourcesPrimary!.scrollTop = 300;
      fireEvent.scroll(sourcesPrimary!, { target: { scrollTop: 300 } });
    });
    expect(sourcesHeader?.getAttribute("data-collapsed")).toBe("true");
    sourcesRender.unmount();

    // 2. SkillGroupsPage
    const groupsRender = renderWithShellProviders(
      <SkillGroupsPage
        appShortcuts={[]}
        assetMountStatuses={[]}
        assets={[mockAsset]}
        expandedAssetIds={new Set<string>()}
        onApplyGroupExclusiveMount={async () => {}}
        onManualOpen={vi.fn()}
        onOpenSettings={vi.fn()}
        onPreviewGroupExclusiveMount={async (groupIds, profileId) => ({
          group_ids: groupIds,
          keep: [],
          keep_count: 0,
          mount: [],
          mount_count: 0,
          profile_id: profileId,
          selected_skill_ids: [],
          skipped: [],
          skipped_count: 0,
          unmount: [],
          unmount_count: 0,
        })}
        onRefreshMountStatus={async () => {}}
        onRevealPath={vi.fn()}
        onSetGroupMountProfile={async () => {}}
        onSetSkillMountProfiles={async () => {}}
        onToggleAsset={vi.fn()}
        onToggleMount={vi.fn()}
        profiles={[mockProfile]}
        refreshingMountStatus={false}
        sources={[mockSource]}
      />,
    );

    await screen.findByText("Core Skills");
    expect(
      groupsRender.container.querySelector(".app-bounded-route"),
    ).toBeTruthy();
    expect(
      groupsRender.container.querySelectorAll('[data-scroll-role="primary"]'),
    ).toHaveLength(1);

    fireEvent.click(screen.getByRole("button", { name: columnsLabel }));
    await waitFor(() => {
      expect(
        groupsRender.container.querySelectorAll('[data-scroll-role="local"]'),
      ).toHaveLength(2);
      expect(
        groupsRender.container.querySelectorAll('[data-scroll-role="primary"]'),
      ).toHaveLength(1);
    });
    const groupsHeader =
      groupsRender.container.querySelector<HTMLElement>("[data-collapsed]");
    const groupsLocal = groupsRender.container.querySelector<HTMLElement>(
      '[data-scroll-role="local"]',
    );
    const groupsPrimary = groupsRender.container.querySelector<HTMLElement>(
      '[data-scroll-role="primary"]',
    );
    expect(groupsHeader?.getAttribute("data-collapsed")).toBe("false");
    act(() => {
      groupsLocal!.scrollTop = 300;
      fireEvent.scroll(groupsLocal!, { target: { scrollTop: 300 } });
    });
    expect(groupsHeader?.getAttribute("data-collapsed")).toBe("false");
    act(() => {
      groupsPrimary!.scrollTop = 300;
      fireEvent.scroll(groupsPrimary!, { target: { scrollTop: 300 } });
    });
    expect(groupsHeader?.getAttribute("data-collapsed")).toBe("true");
    groupsRender.unmount();
  });

  it("SkillMountsPage 在列表展开 AppMountWorkbench 时保持有界高度与局部滚动隔离，切换到双栏后切换为 local + primary", async () => {
    const columnsLabel = i18n.t("toolbar.view.columns");
    const { container } = renderWithShellProviders(
      <SkillMountsPage
        appShortcuts={[]}
        assetMountStatuses={[]}
        assets={[mockAsset]}
        onCatalogRefresh={async () => {}}
        onManualOpen={vi.fn()}
        onOpenSettings={vi.fn()}
        onRefreshMountStatus={async () => {}}
        onRefreshProfiles={async () => {}}
        onRevealPath={vi.fn()}
        onSaveAppShortcuts={async () => []}
        onSetSkillMountProfiles={async () => {}}
        onToggleMount={vi.fn()}
        profiles={[mockProfile]}
        refreshingMountStatus={false}
        sources={[mockSource]}
      />,
    );

    await screen.findByText("Claude Code");
    expect(container.querySelector(".app-bounded-route")).toBeTruthy();
    const header = container.querySelector<HTMLElement>("[data-collapsed]");

    // 列表态点击展开 App 行：内部 AppMountWorkbench 必须有固定高度上限 h-[460px] 且内部两栏均为 local
    fireEvent.click(
      screen.getByRole("button", { name: i18n.t("appMount.action.expand") }),
    );
    const boundedWorkbench = await waitFor(() => {
      const el = container.querySelector<HTMLElement>(".h-\\[460px\\]");
      expect(el).toBeTruthy();
      return el!;
    });

    const nestedLocalSurfaces = boundedWorkbench.querySelectorAll<HTMLElement>(
      '[data-scroll-role="local"]',
    );
    expect(nestedLocalSurfaces.length).toBe(2);

    // 滚动内嵌工作台左/右栏不会触发外层页头收起
    act(() => {
      nestedLocalSurfaces[0]!.scrollTop = 300;
      fireEvent.scroll(nestedLocalSurfaces[0]!, { target: { scrollTop: 300 } });
    });
    expect(header?.getAttribute("data-collapsed")).toBe("false");

    // 切换到双栏视图：左两栏（应用列表、作用域列表）为 local，右栏（作用域资产列表）为 primary
    fireEvent.click(screen.getByRole("button", { name: columnsLabel }));
    await waitFor(() => {
      expect(
        container.querySelectorAll('[data-scroll-role="local"]'),
      ).toHaveLength(2);
      expect(
        container.querySelectorAll('[data-scroll-role="primary"]'),
      ).toHaveLength(1);
    });
    const mountsLocal = container.querySelector<HTMLElement>(
      '[data-scroll-role="local"]',
    );
    const mountsPrimary = container.querySelector<HTMLElement>(
      '[data-scroll-role="primary"]',
    );
    expect(header?.getAttribute("data-collapsed")).toBe("false");
    act(() => {
      mountsLocal!.scrollTop = 300;
      fireEvent.scroll(mountsLocal!, { target: { scrollTop: 300 } });
    });
    expect(header?.getAttribute("data-collapsed")).toBe("false");
    act(() => {
      mountsPrimary!.scrollTop = 300;
      fireEvent.scroll(mountsPrimary!, { target: { scrollTop: 300 } });
    });
    expect(header?.getAttribute("data-collapsed")).toBe("true");
  });

  it("AiProvidersPage(accounts) 使用有界壳层，全宽账号画布是唯一 primary 滚动面", async () => {
    const { container } = renderWithShellProviders(
      <AiProvidersPage activeSubNavId="accounts" />,
    );

    await screen.findByLabelText("账号列表");
    expect(container.querySelector(".app-bounded-route")).toBeTruthy();
    expect(container.querySelector("[data-workspace-toolbar]")).toBeTruthy();

    const header = container.querySelector<HTMLElement>("[data-collapsed]");
    const primaries = container.querySelectorAll<HTMLElement>(
      '[data-scroll-role="primary"]',
    );
    const locals = container.querySelectorAll<HTMLElement>(
      '[data-scroll-role="local"]',
    );
    expect(primaries).toHaveLength(1);
    expect(locals).toHaveLength(0);
    expect(header?.getAttribute("data-collapsed")).toBe("false");

    act(() => {
      primaries[0]!.scrollTop = 400;
      fireEvent.scroll(primaries[0]!, { target: { scrollTop: 400 } });
    });
    expect(header?.getAttribute("data-collapsed")).toBe("true");
  });

  it("AiCapabilitiesPage(chat) 不套双层 Tab 壳层并使用受限全高视口", () => {
    const { container } = renderWithShellProviders(
      <AiCapabilitiesPage activeSubNavId="chat" />,
    );

    expect(container.querySelector(".app-bounded-route")).toBeNull();
    expect(
      container.querySelector(".h-\\[var\\(--app-route-viewport-height\\)\\]"),
    ).toBeTruthy();
  });
});
