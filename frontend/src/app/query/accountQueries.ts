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
import type { QueryScope } from "./catalogQueries";
import { ACCOUNT_STALE_TIME_MS, LOCAL_GC_TIME_MS } from "./cachePolicy";

export const webBridgeStatusKey = ["settings", "web-bridge", "status"] as const;
export const webCompanionInstancesKey = [
  "settings",
  "web-bridge",
  "instances",
] as const;

export const accountKeys = {
  root: (scope: QueryScope) =>
    ["tenant", scope.tenantId, scope.epoch, "accounts"] as const,
  list: (scope: QueryScope, filter: AccountListParams = {}) =>
    [
      ...accountKeys.root(scope),
      "list",
      filter.domain ?? "all",
      filter.provider ?? "",
      filter.site_id ?? "",
      filter.status ?? "",
    ] as const,
  detail: (scope: QueryScope, accountId: string) =>
    [...accountKeys.root(scope), "detail", accountId] as const,
};

export function accountsQueryOptions(
  scope: QueryScope,
  filter: AccountListParams = {},
) {
  return queryOptions({
    queryKey: accountKeys.list(scope, filter),
    queryFn: (): Promise<AccountView[]> => listAccounts(filter),
    networkMode: "always",
    retry: false,
    gcTime: LOCAL_GC_TIME_MS,
    staleTime: ACCOUNT_STALE_TIME_MS,
  });
}

export function webAccountsQueryOptions(
  scope: QueryScope,
  filter: Omit<AccountListParams, "domain"> = {},
) {
  return accountsQueryOptions(scope, {
    ...filter,
    domain: "web",
  });
}

export function accountDetailQueryOptions(
  scope: QueryScope,
  accountId: string,
) {
  return queryOptions({
    queryKey: accountKeys.detail(scope, accountId),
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
