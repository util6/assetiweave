import { create, type StoreApi, type UseBoundStore } from "zustand";
import type {
  AccountBrandFilter,
  AccountStatusFilter,
  AccountViewMode,
} from "../../components/accounts/accountsModel";
import type { MarketDistributionFilter } from "../../components/runtime/market/runtimeMarketModel";
import type { AcpStatusFilter } from "./appUiStore";

export interface AcpProvidersUiSlice {
  statusFilter: AcpStatusFilter;
  distribution: MarketDistributionFilter;
  updatesOnly: boolean;
  query: string;
  selectedId: string | null;
  selectedAccountByDriver: Record<string, string>;
  listScrollTop: number;
  detailScrollTop: number;
}

export interface DirectHttpApiUiSlice {
  query: string;
  status: AccountStatusFilter;
  viewMode: AccountViewMode;
  focusInstanceId: string | null;
  scrollTop: number;
}

export interface AgentAccountsUiSlice {
  brand: AccountBrandFilter;
  query: string;
  status: AccountStatusFilter;
  viewMode: AccountViewMode;
  collapsed: Record<string, boolean>;
  focusInstanceId: string | null;
  scrollTop: number;
}

export interface AiProvidersUiState {
  acp: AcpProvidersUiSlice;
  api: DirectHttpApiUiSlice;
  accounts: AgentAccountsUiSlice;

  setAcpStatusFilter(statusFilter: AcpStatusFilter): void;
  setAcpDistribution(distribution: MarketDistributionFilter): void;
  setAcpUpdatesOnly(updatesOnly: boolean): void;
  setAcpQuery(query: string): void;
  setAcpSelectedId(selectedId: string | null): void;
  setAcpSelectedAccount(driver: string, instanceId: string): void;
  setAcpListScrollTop(top: number): void;
  setAcpDetailScrollTop(top: number): void;
  applyAcpDeepLink(target: {
    statusFilter?: AcpStatusFilter | null;
    focusEngine?: string | null;
  }): void;

  setApiQuery(query: string): void;
  setApiStatus(status: AccountStatusFilter): void;
  setApiViewMode(viewMode: AccountViewMode): void;
  setApiFocusInstanceId(instanceId: string | null): void;
  setApiScrollTop(top: number): void;

  setAccountsBrand(brand: AccountBrandFilter): void;
  setAccountsQuery(query: string): void;
  setAccountsStatus(status: AccountStatusFilter): void;
  setAccountsViewMode(viewMode: AccountViewMode): void;
  toggleAccountsBrandCollapsed(brand: string): void;
  setAccountsFocusInstanceId(instanceId: string | null): void;
  setAccountsScrollTop(top: number): void;
  applyAccountsDeepLink(target: {
    brand?: string | null;
    instanceId?: string | null;
  }): void;

  reset(): void;
}

function createInitialAiProvidersUiState() {
  return {
    acp: {
      statusFilter: "installed" as AcpStatusFilter,
      distribution: "all" as MarketDistributionFilter,
      updatesOnly: false,
      query: "",
      selectedId: null as string | null,
      selectedAccountByDriver: {} as Record<string, string>,
      listScrollTop: 0,
      detailScrollTop: 0,
    },
    api: {
      query: "",
      status: "all" as AccountStatusFilter,
      viewMode: "grid" as AccountViewMode,
      focusInstanceId: null as string | null,
      scrollTop: 0,
    },
    accounts: {
      brand: "all" as AccountBrandFilter,
      query: "",
      status: "all" as AccountStatusFilter,
      viewMode: "grid" as AccountViewMode,
      collapsed: {} as Record<string, boolean>,
      focusInstanceId: null as string | null,
      scrollTop: 0,
    },
  };
}

export const useAiProvidersUiStore: UseBoundStore<
  StoreApi<AiProvidersUiState>
> = create<AiProvidersUiState>()((set) => ({
  ...createInitialAiProvidersUiState(),

  setAcpStatusFilter: (statusFilter) =>
    set((state) => ({ acp: { ...state.acp, statusFilter } })),
  setAcpDistribution: (distribution) =>
    set((state) => ({ acp: { ...state.acp, distribution } })),
  setAcpUpdatesOnly: (updatesOnly) =>
    set((state) => ({ acp: { ...state.acp, updatesOnly } })),
  setAcpQuery: (query) => set((state) => ({ acp: { ...state.acp, query } })),
  setAcpSelectedId: (selectedId) =>
    set((state) => ({ acp: { ...state.acp, selectedId } })),
  setAcpSelectedAccount: (driver, instanceId) =>
    set((state) => ({
      acp: {
        ...state.acp,
        selectedAccountByDriver: {
          ...state.acp.selectedAccountByDriver,
          [driver]: instanceId,
        },
      },
    })),
  setAcpListScrollTop: (listScrollTop) =>
    set((state) =>
      state.acp.listScrollTop === listScrollTop
        ? state
        : { acp: { ...state.acp, listScrollTop } },
    ),
  setAcpDetailScrollTop: (detailScrollTop) =>
    set((state) =>
      state.acp.detailScrollTop === detailScrollTop
        ? state
        : { acp: { ...state.acp, detailScrollTop } },
    ),
  applyAcpDeepLink: (target) =>
    set((state) => ({
      acp: {
        ...state.acp,
        statusFilter: target.statusFilter ?? state.acp.statusFilter,
        selectedId:
          target.focusEngine !== undefined
            ? target.focusEngine
            : state.acp.selectedId,
      },
    })),

  setApiQuery: (query) => set((state) => ({ api: { ...state.api, query } })),
  setApiStatus: (status) => set((state) => ({ api: { ...state.api, status } })),
  setApiViewMode: (viewMode) =>
    set((state) => ({ api: { ...state.api, viewMode } })),
  setApiFocusInstanceId: (focusInstanceId) =>
    set((state) => ({ api: { ...state.api, focusInstanceId } })),
  setApiScrollTop: (scrollTop) =>
    set((state) =>
      state.api.scrollTop === scrollTop
        ? state
        : { api: { ...state.api, scrollTop } },
    ),

  setAccountsBrand: (brand) =>
    set((state) => ({ accounts: { ...state.accounts, brand } })),
  setAccountsQuery: (query) =>
    set((state) => ({ accounts: { ...state.accounts, query } })),
  setAccountsStatus: (status) =>
    set((state) => ({ accounts: { ...state.accounts, status } })),
  setAccountsViewMode: (viewMode) =>
    set((state) => ({ accounts: { ...state.accounts, viewMode } })),
  toggleAccountsBrandCollapsed: (brand) =>
    set((state) => ({
      accounts: {
        ...state.accounts,
        collapsed: {
          ...state.accounts.collapsed,
          [brand]: !state.accounts.collapsed[brand],
        },
      },
    })),
  setAccountsFocusInstanceId: (focusInstanceId) =>
    set((state) => ({ accounts: { ...state.accounts, focusInstanceId } })),
  setAccountsScrollTop: (scrollTop) =>
    set((state) =>
      state.accounts.scrollTop === scrollTop
        ? state
        : { accounts: { ...state.accounts, scrollTop } },
    ),
  applyAccountsDeepLink: (target) =>
    set((state) => ({
      accounts: {
        ...state.accounts,
        brand:
          target.brand && target.brand.trim().length > 0
            ? (target.brand as AccountBrandFilter)
            : state.accounts.brand,
        focusInstanceId:
          target.instanceId !== undefined
            ? target.instanceId
            : state.accounts.focusInstanceId,
      },
    })),

  reset: () => set(createInitialAiProvidersUiState()),
}));
