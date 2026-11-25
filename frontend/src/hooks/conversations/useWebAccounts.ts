import { useCallback, useEffect, useMemo, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { webAccountsQueryOptions } from "../../app/query/accountQueries";
import type { QueryScope } from "../../app/query/catalogQueries";
import { syncAllWebAccounts, syncWebAccount } from "../../services/accounts";
import type { AccountView } from "../../types/accounts";

export interface UseWebAccountsOptions {
  activeScope: QueryScope;
  enabled: boolean;
  onError?: (message: string) => void;
  onStartWebSync?: (params: {
    sourceId: string | null;
    adapterId?: string | null;
  }) => Promise<unknown>;
}

export function useWebAccounts({
  activeScope,
  enabled,
  onError,
  onStartWebSync,
}: UseWebAccountsOptions) {
  const [selectedSourceId, setSelectedSourceId] = useState<string | null>(null);

  const accountsQuery = useQuery({
    ...webAccountsQueryOptions(activeScope),
    enabled,
  });

  const accounts = useMemo(
    () => (enabled ? (accountsQuery.data ?? []) : []),
    [accountsQuery.data, enabled],
  );

  useEffect(() => {
    if (!enabled) {
      setSelectedSourceId(null);
    }
  }, [enabled]);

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
  }, [accountsQuery.data, enabled, selectedSourceId]);

  const selectedAccount = useMemo<AccountView | null>(() => {
    if (!selectedSourceId) return null;
    return (
      accounts.find((item) => item.web_sync?.source_id === selectedSourceId) ??
      null
    );
  }, [accounts, selectedSourceId]);

  const syncAccount = useCallback(
    async (account: AccountView) => {
      const sourceId = account.web_sync?.source_id;
      if (!sourceId) return;
      try {
        if (onStartWebSync) {
          await onStartWebSync({
            sourceId,
            adapterId: account.web_sync?.site_id ?? null,
          });
        } else {
          await syncWebAccount({
            sourceId,
            adapterId: account.web_sync?.site_id ?? null,
          });
        }
      } catch (error) {
        onError?.(error instanceof Error ? error.message : String(error));
      }
    },
    [onError, onStartWebSync],
  );

  const syncAll = useCallback(async () => {
    try {
      if (onStartWebSync) {
        await onStartWebSync({ sourceId: null, adapterId: null });
      } else {
        await syncAllWebAccounts();
      }
    } catch (error) {
      onError?.(error instanceof Error ? error.message : String(error));
    }
  }, [onError, onStartWebSync]);

  return {
    accounts,
    accountsLoading: accountsQuery.isLoading,
    selectedSourceId,
    selectedAccount,
    setSelectedSourceId,
    syncAccount,
    syncAll,
  };
}
