import { create, type StoreApi, type UseBoundStore } from "zustand";
import type { ConversationRecordKind } from "../../types";
import type { SettingsPanelId } from "../settings/settingsSchema";

export interface AppUiState {
  settingsPanel: SettingsPanelId | null;
  iconCenterTargetBrand: string | null;
  scriptMarketRecordKind: ConversationRecordKind | null;
  runtimeRequestedTab: "installed" | "market" | null;
  logViewerOpen: boolean;
  taskCenterOpen: boolean;
  conversationSearchDialogOpen: boolean;
  updateDialogMode: "intro" | "update" | null;
  openSettings(panel?: SettingsPanelId): void;
  openIconCenterForBrand(brandKey: string): void;
  clearIconCenterTargetBrand(): void;
  closeSettings(): void;
  openScriptMarket(recordKind?: ConversationRecordKind): void;
  closeScriptMarket(): void;
  requestRuntimeTab(tab: "installed" | "market"): void;
  clearRuntimeRequestedTab(): void;
  setLogViewerOpen(open: boolean): void;
  setTaskCenterOpen(open: boolean): void;
  setConversationSearchDialogOpen(open: boolean): void;
  openUpdateDialog(mode: "intro" | "update"): void;
  closeUpdateDialog(): void;
}

export const useAppUiStore: UseBoundStore<StoreApi<AppUiState>> =
  create<AppUiState>()((set) => ({
    settingsPanel: null,
    iconCenterTargetBrand: null,
    scriptMarketRecordKind: null,
    runtimeRequestedTab: null,
    logViewerOpen: false,
    taskCenterOpen: false,
    conversationSearchDialogOpen: false,
    updateDialogMode: null,
    openSettings: (panel: SettingsPanelId = "general.appearance") =>
      set({ settingsPanel: panel }),
    openIconCenterForBrand: (brandKey: string) =>
      set({
        settingsPanel: "workspace.icons",
        iconCenterTargetBrand: brandKey,
      }),
    clearIconCenterTargetBrand: () => set({ iconCenterTargetBrand: null }),
    closeSettings: () =>
      set({ settingsPanel: null, iconCenterTargetBrand: null }),
    openScriptMarket: (recordKind: ConversationRecordKind = "session") =>
      set({ scriptMarketRecordKind: recordKind, settingsPanel: null }),
    closeScriptMarket: () => set({ scriptMarketRecordKind: null }),
    requestRuntimeTab: (tab: "installed" | "market") =>
      set({ runtimeRequestedTab: tab }),
    clearRuntimeRequestedTab: () => set({ runtimeRequestedTab: null }),
    setLogViewerOpen: (open: boolean) => set({ logViewerOpen: open }),
    setTaskCenterOpen: (open: boolean) => set({ taskCenterOpen: open }),
    setConversationSearchDialogOpen: (open: boolean) =>
      set({ conversationSearchDialogOpen: open }),
    openUpdateDialog: (mode: "intro" | "update") =>
      set({ updateDialogMode: mode }),
    closeUpdateDialog: () => set({ updateDialogMode: null }),
  }));
