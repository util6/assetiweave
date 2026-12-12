import { useCallback, useEffect, useMemo, useRef } from "react";
import { useQuery } from "@tanstack/react-query";
import { useOptionalTaskCenter } from "../../app/backgroundTasks/TaskCenterProvider";
import { webAccountsQueryOptions } from "../../app/query/accountQueries";
import type { QueryScope } from "../../app/query/catalogQueries";
import {
  decodeWebCompanionSyncResult,
  startWebCompanionSyncTask,
} from "../../services/accounts";
import { notify } from "../../store/notifications/notificationStore";
import { useConversationUiStore } from "../../store/ui/conversationUiStore";
import type { AccountView } from "../../types/accounts";
import { isActiveTaskState, type TaskView } from "../../types/taskCenter";

const COMPANION_OFFLINE_DEDUPE_KEY = "web-companion:offline";
const COMPANION_NO_SITES_DEDUPE_KEY = "web-companion:no-enabled-sites";
const EMPTY_TASKS: TaskView[] = [];

export interface UseWebAccountsOptions {
  activeScope: QueryScope;
  enabled: boolean;
}

function handleCompanionTerminalOutcome(task: TaskView): boolean {
  const result = decodeWebCompanionSyncResult(task.result);
  if (!result) {
    return false;
  }
  if (result.outcome === "companion_offline") {
    notify.info(
      { messageKey: "conversation.webAccounts.companion.offlineNotice" },
      { dedupeKey: COMPANION_OFFLINE_DEDUPE_KEY },
    );
    return true;
  }
  if (result.outcome === "no_enabled_sites") {
    notify.info(
      {
        messageKey: "conversation.webAccounts.companion.noEnabledSitesNotice",
      },
      { dedupeKey: COMPANION_NO_SITES_DEDUPE_KEY },
    );
    return true;
  }
  return false;
}

export function useWebAccounts({
  activeScope,
  enabled,
}: UseWebAccountsOptions) {
  const taskCenter = useOptionalTaskCenter();
  const taskCenterTasks = taskCenter?.tasks ?? EMPTY_TASKS;
  const pendingTaskIdsRef = useRef<Set<string>>(new Set());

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

  useEffect(() => {
    if (pendingTaskIdsRef.current.size === 0) {
      return;
    }
    for (const task of taskCenterTasks) {
      if (!pendingTaskIdsRef.current.has(task.id)) {
        continue;
      }
      if (isActiveTaskState(task.state)) {
        continue;
      }
      pendingTaskIdsRef.current.delete(task.id);
      if (handleCompanionTerminalOutcome(task)) {
        taskCenter?.suppressTaskNotification(task.id);
      }
    }
  }, [taskCenter, taskCenterTasks]);

  const selectedAccount = useMemo<AccountView | null>(() => {
    if (!selectedSourceId) return null;
    return (
      accounts.find((item) => item.web_sync?.source_id === selectedSourceId) ??
      null
    );
  }, [accounts, selectedSourceId]);

  const dispatchCompanionSync = useCallback(
    async (params: Parameters<typeof startWebCompanionSyncTask>[0]) => {
      try {
        const task = await startWebCompanionSyncTask(params);
        if (!isActiveTaskState(task.state)) {
          if (handleCompanionTerminalOutcome(task)) {
            taskCenter?.suppressTaskNotification(task.id);
          }
          return;
        }
        pendingTaskIdsRef.current.add(task.id);
      } catch (error) {
        notify.error(error instanceof Error ? error.message : String(error));
      }
    },
    [taskCenter],
  );

  const syncAccount = useCallback(
    async (account: AccountView) => {
      const siteId = account.web_sync?.site_id?.trim();
      const identifier = account.account.account_identifier?.trim();
      await dispatchCompanionSync({
        site_ids: siteId ? [siteId] : [],
        account_identifiers: identifier ? [identifier] : null,
        mode: "incremental",
      });
    },
    [dispatchCompanionSync],
  );

  const syncAll = useCallback(async () => {
    await dispatchCompanionSync({ mode: "incremental" });
  }, [dispatchCompanionSync]);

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
