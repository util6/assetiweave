import { create, type StoreApi, type UseBoundStore } from "zustand";
import type { ConversationRecordKind } from "../../types";
import type { SettingsPanelId } from "../settings/settingsSchema";
import type { AiBusinessSlotId } from "../settings/aiBindings";

export type RuntimeTabId = "installed" | "market" | "bindings";

export interface AppUiState {
  settingsPanel: SettingsPanelId | null;
  iconCenterTargetBrand: string | null;
  scriptMarketRecordKind: ConversationRecordKind | null;
  runtimeRequestedTab: RuntimeTabId | null;
  /** 深链跳转后需要在「AI 业务绑定」视图里高亮的槽位。 */
  runtimeBindingFocusSlot: AiBusinessSlotId | null;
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
  requestRuntimeTab(tab: RuntimeTabId, focusSlot?: AiBusinessSlotId): void;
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
    runtimeBindingFocusSlot: null,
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
    requestRuntimeTab: (tab: RuntimeTabId, focusSlot?: AiBusinessSlotId) =>
      set({
        runtimeRequestedTab: tab,
        runtimeBindingFocusSlot: focusSlot ?? null,
      }),
    clearRuntimeRequestedTab: () => set({ runtimeRequestedTab: null }),
    setLogViewerOpen: (open: boolean) => set({ logViewerOpen: open }),
    setTaskCenterOpen: (open: boolean) => set({ taskCenterOpen: open }),
    setConversationSearchDialogOpen: (open: boolean) =>
      set({ conversationSearchDialogOpen: open }),
    openUpdateDialog: (mode: "intro" | "update") =>
      set({ updateDialogMode: mode }),
    closeUpdateDialog: () => set({ updateDialogMode: null }),
  }));
