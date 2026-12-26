import { create, type StoreApi, type UseBoundStore } from "zustand";
import type { ConversationRecordKind } from "../../types";
import type { SettingsPanelId } from "../settings/settingsSchema";
import type { AiBusinessSlotId } from "../settings/aiBindings";

/** 一级「AI 接入（M）」工作区的三个子页（#532）。 */
export type AiProvidersTabId = "acp" | "api" | "accounts";

/** 一级「AI 能力（N）」工作区的三个子页（#532）。 */
export type AiCapabilitiesTabId = "bindings" | "chat" | "team";

/** 「AI 接入 → ACP」合并视图的状态筛选。 */
export type AcpStatusFilter = "installed" | "all" | "custom";

export interface AiProvidersDeepLinkTarget {
  brand?: string | null;
  instanceId?: string | null;
  acpFilter?: AcpStatusFilter | null;
  focusEngine?: string | null;
}

export interface AppUiState {
  settingsPanel: SettingsPanelId | null;
  iconCenterTargetBrand: string | null;
  scriptMarketRecordKind: ConversationRecordKind | null;
  aiProvidersRequestedTab: AiProvidersTabId | null;
  aiProvidersBrandFilter: string | null;
  aiProvidersFocusInstanceId: string | null;
  aiProvidersAcpFilter: AcpStatusFilter | null;
  aiProvidersFocusEngine: string | null;
  aiCapabilitiesRequestedTab: AiCapabilitiesTabId | null;
  aiCapabilitiesBindingFocusSlot: AiBusinessSlotId | null;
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
  requestAiProvidersTab(
    tab: AiProvidersTabId,
    target?: AiProvidersDeepLinkTarget,
  ): void;
  clearAiProvidersRequestedTab(): void;
  requestAiCapabilitiesTab(
    tab: AiCapabilitiesTabId,
    focusSlot?: AiBusinessSlotId,
  ): void;
  clearAiCapabilitiesRequestedTab(): void;
  clearAiCapabilitiesBindingFocusSlot(): void;
  setLogViewerOpen(open: boolean): void;
  setTaskCenterOpen(open: boolean): void;
  setConversationSearchDialogOpen(open: boolean): void;
  openUpdateDialog(mode: "intro" | "update"): void;
  closeUpdateDialog(): void;
  reset(): void;
}

function createInitialAppUiState() {
  return {
    settingsPanel: null as SettingsPanelId | null,
    iconCenterTargetBrand: null as string | null,
    scriptMarketRecordKind: null as ConversationRecordKind | null,
    aiProvidersRequestedTab: null as AiProvidersTabId | null,
    aiProvidersBrandFilter: null as string | null,
    aiProvidersFocusInstanceId: null as string | null,
    aiProvidersAcpFilter: null as AcpStatusFilter | null,
    aiProvidersFocusEngine: null as string | null,
    aiCapabilitiesRequestedTab: null as AiCapabilitiesTabId | null,
    aiCapabilitiesBindingFocusSlot: null as AiBusinessSlotId | null,
    logViewerOpen: false,
    taskCenterOpen: false,
    conversationSearchDialogOpen: false,
    updateDialogMode: null as "intro" | "update" | null,
  };
}

export const useAppUiStore: UseBoundStore<StoreApi<AppUiState>> =
  create<AppUiState>()((set) => ({
    ...createInitialAppUiState(),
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
    requestAiProvidersTab: (tab, target) =>
      set({
        aiProvidersRequestedTab: tab,
        aiProvidersBrandFilter: target?.brand ?? null,
        aiProvidersFocusInstanceId: target?.instanceId ?? null,
        aiProvidersAcpFilter: target?.acpFilter ?? null,
        aiProvidersFocusEngine: target?.focusEngine ?? null,
      }),
    clearAiProvidersRequestedTab: () =>
      set({
        aiProvidersRequestedTab: null,
        aiProvidersBrandFilter: null,
        aiProvidersFocusInstanceId: null,
        aiProvidersAcpFilter: null,
        aiProvidersFocusEngine: null,
      }),
    requestAiCapabilitiesTab: (tab, focusSlot) =>
      set({
        aiCapabilitiesRequestedTab: tab,
        aiCapabilitiesBindingFocusSlot: focusSlot ?? null,
      }),
    clearAiCapabilitiesRequestedTab: () =>
      set({ aiCapabilitiesRequestedTab: null }),
    clearAiCapabilitiesBindingFocusSlot: () =>
      set({ aiCapabilitiesBindingFocusSlot: null }),
    setLogViewerOpen: (open: boolean) => set({ logViewerOpen: open }),
    setTaskCenterOpen: (open: boolean) => set({ taskCenterOpen: open }),
    setConversationSearchDialogOpen: (open: boolean) =>
      set({ conversationSearchDialogOpen: open }),
    openUpdateDialog: (mode: "intro" | "update") =>
      set({ updateDialogMode: mode }),
    closeUpdateDialog: () => set({ updateDialogMode: null }),
    reset: () => set(createInitialAppUiState()),
  }));
