import { queryOptions } from "@tanstack/react-query";
import {
  getAccount,
  getLocalWebBridgeStatus,
  listAccounts,
  listWebCompanionInstances,
} from "../../services/accounts";
import type {
  AccountListParams,
  AccountView,
  WebBridgeStatusView,
  WebCompanionInstanceView,
} from "../../types/accounts";
import { ACCOUNT_STALE_TIME_MS, LOCAL_GC_TIME_MS } from "./cachePolicy";

export const webBridgeStatusKey = ["settings", "web-bridge", "status"] as const;
export const webCompanionInstancesKey = [
  "settings",
  "web-bridge",
  "instances",
] as const;

export const accountKeys = {
  root: () => ["accounts"] as const,
  list: (filter: AccountListParams = {}) =>
    [
      ...accountKeys.root(),
      "list",
      filter.domain ?? "all",
      filter.provider ?? "",
      filter.site_id ?? "",
      filter.status ?? "",
    ] as const,
  detail: (accountId: string) =>
    [...accountKeys.root(), "detail", accountId] as const,
};

export function accountsQueryOptions(filter: AccountListParams = {}) {
  return queryOptions({
    queryKey: accountKeys.list(filter),
    queryFn: (): Promise<AccountView[]> => listAccounts(filter),
    networkMode: "always",
    retry: false,
    gcTime: LOCAL_GC_TIME_MS,
    staleTime: ACCOUNT_STALE_TIME_MS,
  });
}

export function webAccountsQueryOptions(
  filter: Omit<AccountListParams, "domain"> = {},
) {
  return accountsQueryOptions({
    ...filter,
    domain: "web",
  });
}

export function accountDetailQueryOptions(accountId: string) {
  return queryOptions({
    queryKey: accountKeys.detail(accountId),
    queryFn: (): Promise<AccountView> => getAccount(accountId),
    networkMode: "always",
    retry: false,
    gcTime: LOCAL_GC_TIME_MS,
    staleTime: ACCOUNT_STALE_TIME_MS,
  });
}

export function webBridgeStatusQueryOptions() {
  return queryOptions({
    queryKey: webBridgeStatusKey,
    queryFn: (): Promise<WebBridgeStatusView> => getLocalWebBridgeStatus(),
    networkMode: "always",
    retry: false,
    gcTime: LOCAL_GC_TIME_MS,
    staleTime: ACCOUNT_STALE_TIME_MS,
  });
}

export function webCompanionInstancesQueryOptions() {
  return queryOptions({
    queryKey: webCompanionInstancesKey,
    queryFn: (): Promise<WebCompanionInstanceView[]> =>
      listWebCompanionInstances(),
    networkMode: "always",
    retry: false,
    gcTime: LOCAL_GC_TIME_MS,
    staleTime: ACCOUNT_STALE_TIME_MS,
  });
}
