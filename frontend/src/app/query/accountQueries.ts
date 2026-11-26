import { queryOptions } from "@tanstack/react-query";
import { getAccount, listAccounts } from "../../services/accounts";
import type { AccountListParams, AccountView } from "../../types/accounts";
import type { QueryScope } from "./catalogQueries";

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

const DEFAULT_ACCOUNT_STALE_TIME = 1000 * 30;

export function accountsQueryOptions(
  scope: QueryScope,
  filter: AccountListParams = {},
) {
  return queryOptions({
    queryKey: accountKeys.list(scope, filter),
    queryFn: (): Promise<AccountView[]> => listAccounts(filter),
    networkMode: "always",
    retry: false,
    staleTime: DEFAULT_ACCOUNT_STALE_TIME,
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
    staleTime: DEFAULT_ACCOUNT_STALE_TIME,
  });
}
