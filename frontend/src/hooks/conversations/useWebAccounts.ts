import { useCallback, useEffect, useMemo } from "react";
import { useQuery } from "@tanstack/react-query";
import { webAccountsQueryOptions } from "../../app/query/accountQueries";
import type { QueryScope } from "../../app/query/catalogQueries";
import { startWebAccountsSyncTask } from "../../services/accounts";
import { useConversationUiStore } from "../../store/ui/conversationUiStore";
import type { AccountView } from "../../types/accounts";

export interface UseWebAccountsOptions {
  activeScope: QueryScope;
  enabled: boolean;
  onError?: (message: string) => void;
}

export function useWebAccounts({
  activeScope,
  enabled,
  onError,
}: UseWebAccountsOptions) {
  // 选中账号放在 web 槽位的 UI Store 里：切回网页记录时仍保持上次的账号筛选。
  const selectedSourceId = useConversationUiStore(
    (state) => state.slices.web.selectedWebSourceId,
  );
  const setSelectedSourceId = useCallback((value: string | null) => {
    useConversationUiStore
      .getState()
      .updateSlice("web", (current) =>
        current.selectedWebSourceId === value
          ? current
          : { ...current, selectedWebSourceId: value },
      );
  }, []);

  const accountsQuery = useQuery({
    ...webAccountsQueryOptions(activeScope),
    enabled,
  });

  const accounts = useMemo(
    () => (enabled ? (accountsQuery.data ?? []) : []),
    [accountsQuery.data, enabled],
  );

  const accountsError = useMemo<string | null>(() => {
    if (!accountsQuery.error) return null;
    return accountsQuery.error instanceof Error
      ? accountsQuery.error.message
      : String(accountsQuery.error);
  }, [accountsQuery.error]);

  useEffect(() => {
    if (!enabled || accountsQuery.data === undefined || !selectedSourceId) {
      return;
    }
    const exists = accountsQuery.data.some(
      (item) => item.web_sync?.source_id === selectedSourceId,
    );
    if (!exists) {
      setSelectedSourceId(null);
    }
  }, [accountsQuery.data, enabled, selectedSourceId, setSelectedSourceId]);

  const selectedAccount = useMemo<AccountView | null>(() => {
    if (!selectedSourceId) return null;
    return (
      accounts.find((item) => item.web_sync?.source_id === selectedSourceId) ??
      null
    );
  }, [accounts, selectedSourceId]);

  /**
   * 单账号同步统一走账号流水线：勾选账号 id，允许在浏览器窗口中接管；
   * 轮询与刷新由任务中心的事件驱动，页面不再自建同步任务。
   */
  const syncAccount = useCallback(
    async (account: AccountView) => {
      try {
        await startWebAccountsSyncTask({
          account_ids: [account.account.id],
          allow_interactive: true,
        });
      } catch (error) {
        onError?.(error instanceof Error ? error.message : String(error));
      }
    },
    [onError],
  );

  const syncAll = useCallback(async () => {
    try {
      await startWebAccountsSyncTask({ allow_interactive: true });
    } catch (error) {
      onError?.(error instanceof Error ? error.message : String(error));
    }
  }, [onError]);

  return {
    accounts,
    accountsLoading: accountsQuery.isLoading,
    accountsError,
    selectedSourceId,
    selectedAccount,
    setSelectedSourceId,
    syncAccount,
    syncAll,
  };
}
