import { create, type StoreApi, type UseBoundStore } from "zustand";
import type { ConversationRecordKind } from "../../types";
import type { SettingsPanelId } from "../settings/settingsSchema";
import type { AiBusinessSlotId } from "../settings/aiBindings";

export type RuntimeTabId = "installed" | "market" | "bindings";

/** 一级「账号」工作区的两个胶囊分段（工单 417）。 */
export type AccountsTabId = "agent" | "web";

export interface AppUiState {
  settingsPanel: SettingsPanelId | null;
  iconCenterTargetBrand: string | null;
  scriptMarketRecordKind: ConversationRecordKind | null;
  runtimeRequestedTab: RuntimeTabId | null;
  /** 深链跳转后需要在「AI 业务绑定」视图里高亮的槽位。 */
  runtimeBindingFocusSlot: AiBusinessSlotId | null;
  /** 深链跳转后需要落到一级「账号」的哪个分段。 */
  accountsRequestedTab: AccountsTabId | null;
  /** 深链跳转后「Agent 账号与凭证」需要过滤到的引擎品牌。 */
  accountsBrandFilter: string | null;
  /** 深链跳转后需要定位到的账号实例。 */
  accountsFocusInstanceId: string | null;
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
  requestAccountsTab(
    tab: AccountsTabId,
    target?: { brand?: string | null; instanceId?: string | null },
  ): void;
  clearAccountsRequestedTab(): void;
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
    accountsRequestedTab: null,
    accountsBrandFilter: null,
    accountsFocusInstanceId: null,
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
    requestAccountsTab: (tab, target) =>
      set({
        accountsRequestedTab: tab,
        accountsBrandFilter: target?.brand ?? null,
        accountsFocusInstanceId: target?.instanceId ?? null,
      }),
    clearAccountsRequestedTab: () =>
      set({
        accountsRequestedTab: null,
        accountsBrandFilter: null,
        accountsFocusInstanceId: null,
      }),
    setLogViewerOpen: (open: boolean) => set({ logViewerOpen: open }),
    setTaskCenterOpen: (open: boolean) => set({ taskCenterOpen: open }),
    setConversationSearchDialogOpen: (open: boolean) =>
      set({ conversationSearchDialogOpen: open }),
    openUpdateDialog: (mode: "intro" | "update") =>
      set({ updateDialogMode: mode }),
    closeUpdateDialog: () => set({ updateDialogMode: null }),
  }));
