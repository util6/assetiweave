import { afterEach, describe, expect, it } from "vitest";
import { useAppUiStore } from "./appUiStore";

afterEach(() => useAppUiStore.setState(useAppUiStore.getInitialState(), true));

describe("appUiStore", () => {
  it("打开设置不改其他共享UI状态", () => {
    useAppUiStore.getState().setLogViewerOpen(true);
    useAppUiStore.getState().openSettings("general.appearance");
    expect(useAppUiStore.getState().settingsPanel).toBe("general.appearance");
    expect(useAppUiStore.getState().logViewerOpen).toBe(true);
    useAppUiStore.getState().closeSettings();
    expect(useAppUiStore.getState().settingsPanel).toBeNull();
  });

  it("打开脚本市场时设置目标 recordKind 并关闭设置弹窗", () => {
    useAppUiStore.getState().openSettings("conversations.adapters");
    useAppUiStore.getState().openScriptMarket("web");
    expect(useAppUiStore.getState().scriptMarketRecordKind).toBe("web");
    expect(useAppUiStore.getState().settingsPanel).toBeNull();
    useAppUiStore.getState().closeScriptMarket();
    expect(useAppUiStore.getState().scriptMarketRecordKind).toBeNull();
  });

  it("打开更新弹窗不改其他共享UI状态", () => {
    useAppUiStore.getState().openSettings("general.appearance");
    useAppUiStore.getState().openUpdateDialog("intro");
    expect(useAppUiStore.getState().updateDialogMode).toBe("intro");
    expect(useAppUiStore.getState().settingsPanel).toBe("general.appearance");
    useAppUiStore.getState().closeUpdateDialog();
    expect(useAppUiStore.getState().updateDialogMode).toBeNull();
  });

  it("切换日志查看器状态", () => {
    useAppUiStore.getState().setLogViewerOpen(true);
    expect(useAppUiStore.getState().logViewerOpen).toBe(true);
    useAppUiStore.getState().setLogViewerOpen(false);
    expect(useAppUiStore.getState().logViewerOpen).toBe(false);
  });

  it("切换任务中心弹窗状态", () => {
    useAppUiStore.getState().setTaskCenterOpen(true);
    expect(useAppUiStore.getState().taskCenterOpen).toBe(true);
    useAppUiStore.getState().setTaskCenterOpen(false);
    expect(useAppUiStore.getState().taskCenterOpen).toBe(false);
  });

  it("清理 AI 能力深链高亮槽位并支持 reset 全量复位", () => {
    useAppUiStore
      .getState()
      .requestAiCapabilitiesTab("bindings", "translation.card");
    useAppUiStore.getState().clearAiCapabilitiesRequestedTab();
    expect(useAppUiStore.getState().aiCapabilitiesRequestedTab).toBeNull();
    expect(useAppUiStore.getState().aiCapabilitiesBindingFocusSlot).toBe(
      "translation.card",
    );

    useAppUiStore.getState().clearAiCapabilitiesBindingFocusSlot();
    expect(useAppUiStore.getState().aiCapabilitiesBindingFocusSlot).toBeNull();

    useAppUiStore.getState().openSettings("general.storage");
    useAppUiStore
      .getState()
      .requestAiProvidersTab("accounts", { brand: "claude" });
    useAppUiStore.getState().setTaskCenterOpen(true);
    useAppUiStore.getState().reset();
    expect(useAppUiStore.getState().settingsPanel).toBeNull();
    expect(useAppUiStore.getState().aiProvidersRequestedTab).toBeNull();
    expect(useAppUiStore.getState().aiProvidersBrandFilter).toBeNull();
    expect(useAppUiStore.getState().taskCenterOpen).toBe(false);
  });

  it("AppRouter 不再自持 settingsOpen / settingsPanel / logViewerOpen useState", async () => {
    const { readFileSync } = await import("node:fs");
    const source = readFileSync(
      new URL("../../router/AppRouter.tsx", import.meta.url),
      "utf8",
    );
    expect(source).not.toMatch(/useState.*logViewerOpen/);
    expect(source).not.toMatch(/useState.*settingsOpen/);
    expect(source).not.toContain("useState<SettingsPanelId>");
  });
});
