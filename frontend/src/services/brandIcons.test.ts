import { beforeEach, describe, expect, it, vi } from "vitest";
import {
  getIconRegistrySettings,
  listBrandIcons,
  resetBrandIconOverride,
  resetIconRegistrySource,
  setBrandIconOverride,
  setIconRegistrySource,
  syncIconRegistry,
} from "./brandIcons";

const invokeMock = vi.fn();

vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: unknown[]) => invokeMock(...args),
}));

describe("brandIcons service", () => {
  beforeEach(() => {
    invokeMock.mockReset();
  });

  it("invokes icon registry settings, save, reset, sync, and override commands with exact payloads", async () => {
    invokeMock.mockResolvedValue({ ok: true });

    await listBrandIcons();
    expect(invokeMock).toHaveBeenLastCalledWith("list_brand_icons");

    await setBrandIconOverride({
      brandKey: "claude",
      svgContent: "<svg/>",
      accentColor: "#112233",
    });
    expect(invokeMock).toHaveBeenLastCalledWith("set_brand_icon_override", {
      brandKey: "claude",
      svgContent: "<svg/>",
      accentColor: "#112233",
    });

    await resetBrandIconOverride("claude");
    expect(invokeMock).toHaveBeenLastCalledWith("reset_brand_icon_override", {
      brandKey: "claude",
    });

    await getIconRegistrySettings();
    expect(invokeMock).toHaveBeenLastCalledWith("get_icon_registry_settings");

    await setIconRegistrySource("https://icons.example.com/registry.json");
    expect(invokeMock).toHaveBeenLastCalledWith("set_icon_registry_source", {
      source: "https://icons.example.com/registry.json",
    });

    await resetIconRegistrySource();
    expect(invokeMock).toHaveBeenLastCalledWith("reset_icon_registry_source");

    await syncIconRegistry();
    expect(invokeMock).toHaveBeenLastCalledWith("sync_icon_registry");
  });
});
