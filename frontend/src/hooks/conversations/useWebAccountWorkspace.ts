import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { useOptionalTaskCenter } from "../../app/backgroundTasks/TaskCenterProvider";
import { isWebAccountTask } from "../../app/backgroundTasks/webAccountTasks";
import { accountKeys } from "../../app/query/accountQueries";
import type { QueryScope } from "../../app/query/catalogQueries";
import { useI18n } from "../../i18n/I18nProvider";
import { startWebAccountsSyncTask } from "../../services/accounts";
import { notify } from "../../store/notifications/notificationStore";
import type { AccountView } from "../../types/accounts";
import { isActiveTaskState, type TaskView } from "../../types/taskCenter";
import { canonicalConversationAppId } from "../../utils/conversationIds";
import { formatErrorMessage } from "../../utils/error";
import { useWebAccountTakeover } from "./useWebAccountTakeover";
import { useWebAccounts } from "./useWebAccounts";

/** 任务中心未挂载时的稳定空引用，避免每次渲染都新建数组导致派生状态抖动。 */
const EMPTY_TASKS: TaskView[] = [];
const WEB_ACCOUNT_REAUTH_DEDUPE_KEY = "web-accounts:needs-reauth";

function accountPrimaryLabel(account: AccountView): string {
  return (
    account.account.account_identifier?.trim() ||
    account.account.display_name.trim() ||
    account.web_sync?.site_id?.trim() ||
    account.account.provider.trim()
  );
}

export interface UseWebAccountWorkspaceParams {
  activeScope: QueryScope;
  /** 仅在网页记录页签下装载账号列表与接管判定。 */
  enabled: boolean;
  /** 当前记录类型的会话同步是否在运行：账号流水线运行时与它共享同一组禁用态。 */
  conversationSyncRunning: boolean;
  onNotifyError: (message: string) => void;
  /** 选中账号后联动切换会话应用（站点 id 会先规范化成应用 id）。 */
  onSelectApp?: (appId: string) => void;
}

/**
 * 网页账号工作区的接线：账号列表、同步任务启动、接管感知、账号弹窗开关与
 * 失效横幅所需的数据都在这里装配，页面只负责渲染编排。
 */
export interface WebAccountWorkspaceState {
  accounts: AccountView[];
  accountsLoading: boolean;
  accountsError: string | null;
  selectedSourceId: string | null;
  reauthAccounts: AccountView[];
  /** 是否在网页记录页签下工作（弹窗与失效横幅只在此时渲染）。 */
  enabled: boolean;
  manageOpen: boolean;
  /** 任一账号同步/登录/验证任务在跑，或当前记录类型正在同步。 */
  syncRunning: boolean;
  takeoverTask: TaskView | null;
  takeoverAccount: AccountView | null;
  takeoverAccountLabel: string;
  openManage: () => void;
  closeManage: () => void;
  selectAccount: (account: AccountView | null) => void;
  syncAccount: (account: AccountView) => void;
  syncAll: () => void;
  /** 账号增删改后刷新账号与当前网页记录缓存，不触发任何会话同步任务。 */
  accountsChanged: () => Promise<void>;
  /** 接管续跑式验证：允许交互的账号同步会拉起浏览器登录窗口。 */
  verifyAccount: (account: AccountView) => Promise<void>;
  cancelTakeover: () => Promise<void>;
}

export function useWebAccountWorkspace({
  activeScope,
  enabled,
  conversationSyncRunning,
  onNotifyError,
  onSelectApp,
}: UseWebAccountWorkspaceParams): WebAccountWorkspaceState {
  const { t } = useI18n();
  const queryClient = useQueryClient();
  const taskCenter = useOptionalTaskCenter();
  const taskCenterTasks = taskCenter?.tasks ?? EMPTY_TASKS;

  const {
    accounts,
    accountsLoading,
    accountsError,
    selectedSourceId,
    setSelectedSourceId,
    syncAccount,
    syncAll,
  } = useWebAccounts({
    activeScope,
    enabled,
    onError: onNotifyError,
  });

  const [manageOpen, setManageOpen] = useState(false);

  const accountTaskRunning = useMemo(
    () =>
      taskCenterTasks.some(
        (task) => isActiveTaskState(task.state) && isWebAccountTask(task),
      ),
    [taskCenterTasks],
  );

  const {
    task: takeoverTask,
    account: takeoverAccount,
    accountLabel: takeoverAccountLabel,
    cancel: cancelTakeover,
  } = useWebAccountTakeover({
    tasks: taskCenterTasks,
    accounts,
    onCancelError: onNotifyError,
  });

  const reauthAccounts = useMemo(
    () =>
      enabled
        ? accounts.filter(
            (account) => account.account.status === "needs_reauth",
          )
        : [],
    [accounts, enabled],
  );

  const openManage = useCallback(() => setManageOpen(true), []);
  const closeManage = useCallback(() => setManageOpen(false), []);

  const selectAccount = useCallback(
    (account: AccountView | null) => {
      setSelectedSourceId(account?.web_sync?.source_id ?? null);
      const siteId = account?.web_sync?.site_id;
      if (siteId) {
        onSelectApp?.(canonicalConversationAppId(siteId));
      }
    },
    [onSelectApp, setSelectedSourceId],
  );

  const invalidateAccountCache = useCallback(
    () =>
      queryClient.invalidateQueries({
        queryKey: accountKeys.root(activeScope),
      }),
    [activeScope, queryClient],
  );

  const accountsChanged = useCallback(async () => {
    await invalidateAccountCache();
    await queryClient.invalidateQueries({
      predicate: (query) => {
        const key = query.queryKey;
        if (!Array.isArray(key) || key[0] !== "tenant") return false;
        if (key[1] !== activeScope.tenantId || key[2] !== activeScope.epoch) {
          return false;
        }
        if (key[3] !== "conversations") return false;
        if (
          key[4] !== "adapters" &&
          key[4] !== "sessions" &&
          key[4] !== "detail"
        ) {
          return false;
        }
        return key[5] === "web";
      },
    });
  }, [activeScope, invalidateAccountCache, queryClient]);

  const verifyAccount = useCallback(
    async (account: AccountView) => {
      try {
        await startWebAccountsSyncTask({
          account_ids: [account.account.id],
          allow_interactive: true,
        });
        await accountsChanged();
      } catch (error) {
        onNotifyError(formatErrorMessage(error));
      }
    },
    [accountsChanged, onNotifyError],
  );

  const notifiedReauthIdsRef = useRef<Set<string>>(new Set());
  const verifyAccountRef = useRef(verifyAccount);
  verifyAccountRef.current = verifyAccount;
  const openManageRef = useRef(openManage);
  openManageRef.current = openManage;
  const tRef = useRef(t);
  tRef.current = t;

  useEffect(() => {
    if (!enabled) {
      return;
    }

    if (reauthAccounts.length === 0) {
      if (notifiedReauthIdsRef.current.size > 0) {
        notifiedReauthIdsRef.current.clear();
        notify.dismissByDedupeKey(WEB_ACCOUNT_REAUTH_DEDUPE_KEY);
      }
      return;
    }

    const hasNewReauthAccount = reauthAccounts.some(
      (item) => !notifiedReauthIdsRef.current.has(item.account.id),
    );
    notifiedReauthIdsRef.current = new Set(
      reauthAccounts.map((item) => item.account.id),
    );
    if (!hasNewReauthAccount) {
      return;
    }

    const names = reauthAccounts
      .map(accountPrimaryLabel)
      .join(tRef.current("conversation.webAccounts.banner.nameSeparator"));

    notify.warning(
      {
        messageKey: "conversation.webAccounts.banner.needsReauthDescription",
        messageParams: { names },
      },
      {
        dedupeKey: WEB_ACCOUNT_REAUTH_DEDUPE_KEY,
        action:
          reauthAccounts.length === 1
            ? {
                labelKey: "conversation.webAccounts.banner.verifyNow",
                onClick: () => verifyAccountRef.current(reauthAccounts[0]!),
              }
            : {
                labelKey: "conversation.webAccounts.manage",
                onClick: () => openManageRef.current(),
              },
      },
    );
  }, [enabled, reauthAccounts]);

  return {
    accounts,
    accountsLoading,
    accountsError,
    selectedSourceId,
    reauthAccounts,
    enabled,
    manageOpen,
    syncRunning: conversationSyncRunning || accountTaskRunning,
    takeoverTask,
    takeoverAccount,
    takeoverAccountLabel,
    openManage,
    closeManage,
    selectAccount,
    syncAccount,
    syncAll,
    accountsChanged,
    verifyAccount,
    cancelTakeover,
  };
}
