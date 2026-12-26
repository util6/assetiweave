// @vitest-environment jsdom

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { I18nProvider } from "../../i18n/I18nProvider";
import { createAppI18nSync } from "../../i18n/createAppI18n";
import { builtinBrandIconSeed } from "../../store/brandIcons/brandIconSeed";
import {
  publishBrandIconRegistry,
  resetBrandIconRegistryForTests,
} from "../../store/brandIcons/brandIconStore";
import { useNotificationStore } from "../../store/notifications/notificationStore";
import { useAppUiStore } from "../../store/ui/appUiStore";
import type {
  BrandIconOverrideInput,
  BrandIconRegistryView,
  IconRegistrySourceView,
} from "../../types/brandIcons";
import { TooltipProvider } from "../ui/tooltip";
import { IconCenterSettingsPanel } from "./IconCenterSettingsPanel";

const listBrandIcons = vi.fn<() => Promise<BrandIconRegistryView>>();
const setBrandIconOverride =
  vi.fn<(input: BrandIconOverrideInput) => Promise<BrandIconRegistryView>>();
const resetBrandIconOverride =
  vi.fn<(brandKey: string) => Promise<BrandIconRegistryView>>();
const getIconRegistrySettings = vi.fn<() => Promise<IconRegistrySourceView>>();
const setIconRegistrySource =
  vi.fn<(source: string) => Promise<IconRegistrySourceView>>();
const resetIconRegistrySource = vi.fn<() => Promise<IconRegistrySourceView>>();
const syncIconRegistry = vi.fn();

vi.mock("../../services/brandIcons", () => ({
  listBrandIcons: () => listBrandIcons(),
  setBrandIconOverride: (input: BrandIconOverrideInput) =>
    setBrandIconOverride(input),
  resetBrandIconOverride: (brandKey: string) =>
    resetBrandIconOverride(brandKey),
  getIconRegistrySettings: () => getIconRegistrySettings(),
  setIconRegistrySource: (source: string) => setIconRegistrySource(source),
  resetIconRegistrySource: () => resetIconRegistrySource(),
  syncIconRegistry: () => syncIconRegistry(),
}));

const BASE_ICONS = [
  ...builtinBrandIconSeed(),
  {
    brandKey: "cline",
    displayName: "Cline",
    aliases: [],
    accentColor: "#0EA5E9",
    legacyIcon: "CL",
    svgContent: '<svg viewBox="0 0 24 24"><path d="M4 4h16v16H4z"/></svg>',
    source: "acp_market" as const,
    sourceUrl:
      "https://cdn.agentclientprotocol.com/registry/v1/latest/cline.svg",
    contentHash: "hash-cline",
    updatedAt: "2026-12-09T00:00:00Z",
    customized: false,
  },
];

function renderIconCenter() {
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false, gcTime: 0 } },
  });
  return render(
    <QueryClientProvider client={queryClient}>
      <I18nProvider i18n={createAppI18nSync("zh")}>
        <TooltipProvider delayDuration={0}>
          <IconCenterSettingsPanel />
        </TooltipProvider>
      </I18nProvider>
    </QueryClientProvider>,
  );
}

describe("IconCenterSettingsPanel", () => {
  beforeEach(() => {
    const storage = new Map<string, string>();
    vi.stubGlobal("localStorage", {
      getItem: (k: string) => storage.get(k) ?? null,
      setItem: (k: string, v: string) => {
        storage.set(k, v);
      },
      removeItem: (k: string) => {
        storage.delete(k);
      },
      clear: () => storage.clear(),
    });
    resetBrandIconRegistryForTests();
    publishBrandIconRegistry(BASE_ICONS);
    useNotificationStore.getState().clear();
    useAppUiStore.getState().closeSettings();

    listBrandIcons.mockResolvedValue({
      icons: BASE_ICONS,
    });
    getIconRegistrySettings.mockResolvedValue({
      source: "",
      origin: "default",
      storedSource: null,
      etag: null,
      lastSyncedAt: null,
      lastSyncedCount: null,
      lastError: null,
    });
    setIconRegistrySource.mockImplementation(async (source: string) => {
      const next: IconRegistrySourceView = {
        source,
        origin: "database",
        storedSource: source,
        etag: null,
        lastSyncedAt: null,
        lastSyncedCount: null,
        lastError: null,
      };
      getIconRegistrySettings.mockResolvedValue(next);
      return next;
    });
    resetIconRegistrySource.mockImplementation(async () => {
      const next: IconRegistrySourceView = {
        source: "",
        origin: "default",
        storedSource: null,
        etag: null,
        lastSyncedAt: null,
        lastSyncedCount: null,
        lastError: null,
      };
      getIconRegistrySettings.mockResolvedValue(next);
      return next;
    });
    syncIconRegistry.mockResolvedValue({ id: "task-icon-sync" });
  });

  afterEach(() => {
    cleanup();
    vi.unstubAllGlobals();
  });

  it("saves, resets, and triggers sync on the remote icon registry card", async () => {
    renderIconCenter();
    await waitFor(() => expect(getIconRegistrySettings).toHaveBeenCalled());

    const input = await screen.findByLabelText("远程图标清单 URL");
    fireEvent.change(input, {
      target: { value: "https://icons.example.com/registry.json" },
    });
    fireEvent.click(screen.getByRole("button", { name: "保存" }));

    await waitFor(() => {
      expect(setIconRegistrySource).toHaveBeenCalledWith(
        "https://icons.example.com/registry.json",
      );
    });
    expect(await screen.findByText("自定义配置")).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: /立即同步/ }));
    await waitFor(() => {
      expect(syncIconRegistry).toHaveBeenCalledTimes(1);
    });
    expect(
      useNotificationStore
        .getState()
        .notifications.some((n) => n.message?.includes("已提交远程图标同步")),
    ).toBe(false);

    fireEvent.click(screen.getByRole("button", { name: /恢复默认/ }));
    await waitFor(() => {
      expect(resetIconRegistrySource).toHaveBeenCalledTimes(1);
    });
  });

  it("filters entries, saves valid multi-primitive SVG override, surfaces sanitizer error, and restores default", async () => {
    const updatedSvg =
      '<svg viewBox="0 0 24.5 24.5"><rect x="2" y="2" width="20" height="20" stroke="currentColor" fill="none"/><circle cx="12" cy="12" r="4"/></svg>';

    setBrandIconOverride.mockImplementation(async (input) => {
      if (input.svgContent?.includes("<script>")) {
        throw new Error("SVG contains disallowed <script> element");
      }
      return {
        icons: BASE_ICONS.map((entry) =>
          entry.brandKey === input.brandKey
            ? {
                ...entry,
                svgContent: input.svgContent ?? entry.svgContent,
                accentColor: input.accentColor ?? entry.accentColor,
                source: "user",
                customized: true,
              }
            : entry,
        ),
      };
    });
    resetBrandIconOverride.mockResolvedValue({
      icons: BASE_ICONS,
    });

    renderIconCenter();
    await screen.findByText("Cline");

    // Filter to ACP 运行时 -> Cline remains visible, Claude hidden.
    fireEvent.click(screen.getByRole("button", { name: /ACP 运行时/ }));
    expect(screen.getByText("Cline")).toBeTruthy();
    expect(screen.queryByText("Claude")).toBeNull();

    // Search and open editor for Cline.
    fireEvent.change(screen.getByLabelText("搜索图标品牌"), {
      target: { value: "cline" },
    });
    const clineRow = screen
      .getByText("Cline")
      .closest("[data-brand-key='cline']") as HTMLElement;
    expect(within(clineRow).queryByText("cline")).toBeNull();
    fireEvent.click(within(clineRow).getByRole("button", { name: "编辑" }));

    // Dangerous SVG shows validation alert and keeps modal open.
    const svgField = await screen.findByLabelText("自定义 SVG 代码");
    expect(within(screen.getByRole("dialog")).queryByText("cline")).toBeNull();
    fireEvent.change(svgField, {
      target: {
        value: '<svg viewBox="0 0 24 24"><script>alert(1)</script></svg>',
      },
    });
    fireEvent.click(screen.getByRole("button", { name: "保存" }));
    expect(await screen.findByRole("alert")).toBeTruthy();
    expect(screen.getByRole("alert").textContent).toContain("script");

    // Valid multi-primitive SVG + accent saves and marks entry as 已自定义.
    fireEvent.change(svgField, { target: { value: updatedSvg } });
    fireEvent.change(screen.getByLabelText("品牌强调色（#RRGGBB）"), {
      target: { value: "#112233" },
    });
    fireEvent.click(screen.getByRole("button", { name: "保存" }));

    await waitFor(() => {
      expect(setBrandIconOverride).toHaveBeenCalledWith(
        expect.objectContaining({
          brandKey: "cline",
          svgContent: updatedSvg,
          accentColor: "#112233",
        }),
      );
    });
    const updatedRow = await waitFor(() => {
      const row = screen
        .getByText("Cline")
        .closest("[data-brand-key='cline']") as HTMLElement;
      expect(within(row).getByText("已自定义")).toBeTruthy();
      return row;
    });
    fireEvent.click(
      within(updatedRow).getByRole("button", { name: "恢复默认" }),
    );
    await waitFor(() => {
      expect(resetBrandIconOverride).toHaveBeenCalledWith("cline");
    });
  });

  it("highlights deep-linked target brand from runtime detail jump and creates override for unknown custom ACP id", async () => {
    useAppUiStore.getState().openIconCenterForBrand("cline");
    renderIconCenter();

    const highlighted = await waitFor(() => {
      const el = document.querySelector(
        "[data-brand-key='cline'][data-highlighted='true']",
      );
      expect(el).toBeTruthy();
      return el as HTMLElement;
    });
    expect(within(highlighted).getByText("Cline")).toBeTruthy();
    expect(useAppUiStore.getState().iconCenterTargetBrand).toBeNull();

    cleanup();
    // Deep-link to an uncataloged custom ACP command opens custom create modal prefilled.
    useAppUiStore.getState().openIconCenterForBrand("my-custom-acp");
    renderIconCenter();
    const idInput = (await screen.findByLabelText(
      "品牌 / 自定义 ACP 运行时 ID",
    )) as HTMLInputElement;
    expect(idInput.value).toBe("my-custom-acp");
  });
});
