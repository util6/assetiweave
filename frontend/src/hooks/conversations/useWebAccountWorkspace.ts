import { useCallback, useMemo, useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { useOptionalTaskCenter } from "../../app/backgroundTasks/TaskCenterProvider";
import { isWebAccountTask } from "../../app/backgroundTasks/webAccountTasks";
import {
  accountKeys,
  webBridgeStatusKey,
  webCompanionInstancesKey,
} from "../../app/query/accountQueries";
import type { QueryScope } from "../../app/query/catalogQueries";
import type { AccountView } from "../../types/accounts";
import { isActiveTaskState, type TaskView } from "../../types/taskCenter";
import { canonicalConversationAppId } from "../../utils/conversationIds";
import { useWebAccounts } from "./useWebAccounts";

/** 任务中心未挂载时的稳定空引用，避免每次渲染都新建数组导致派生状态抖动。 */
const EMPTY_TASKS: TaskView[] = [];

export interface UseWebAccountWorkspaceParams {
  activeScope: QueryScope;
  /** 仅在网页记录页签或网页账号面板下装载账号列表。 */
  enabled: boolean;
  /** 当前记录类型的会话同步是否在运行：账号流水线运行时与它共享同一组禁用态。 */
  conversationSyncRunning: boolean;
  /** 选中账号后联动切换会话应用（站点 id 会先规范化成应用 id）。 */
  onSelectApp?: (appId: string) => void;
}

/**
 * 网页账号工作区接线：伴侣同步触发、账号筛选、桥接/账号管理弹窗开关与
 * 精准缓存失效收口于此，页面只负责渲染编排。
 */
export interface WebAccountWorkspaceState {
  accounts: AccountView[];
  accountsLoading: boolean;
  accountsError: string | null;
  selectedSourceId: string | null;
  enabled: boolean;
  manageOpen: boolean;
  /** 任一网页伴侣/账号同步任务在跑，或当前记录类型正在同步。 */
  syncRunning: boolean;
  openManage: () => void;
  closeManage: () => void;
  selectAccount: (account: AccountView | null) => void;
  syncAccount: (account: AccountView) => Promise<void>;
  syncAll: () => Promise<void>;
  /** 账号或伴侣实例变更后刷新账号、桥接与当前网页记录缓存，不触发同步任务。 */
  accountsChanged: () => Promise<void>;
}

export function useWebAccountWorkspace({
  activeScope,
  enabled,
  conversationSyncRunning,
  onSelectApp,
}: UseWebAccountWorkspaceParams): WebAccountWorkspaceState {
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
  });

  const [manageOpen, setManageOpen] = useState(false);

  const accountTaskRunning = useMemo(
    () =>
      taskCenterTasks.some(
        (task) => isActiveTaskState(task.state) && isWebAccountTask(task),
      ),
    [taskCenterTasks],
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

  const accountsChanged = useCallback(async () => {
    await Promise.all([
      queryClient.invalidateQueries({
        queryKey: accountKeys.root(activeScope),
      }),
      queryClient.invalidateQueries({
        queryKey: webBridgeStatusKey,
      }),
      queryClient.invalidateQueries({
        queryKey: webCompanionInstancesKey,
      }),
      queryClient.invalidateQueries({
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
      }),
    ]);
  }, [activeScope, queryClient]);

  return {
    accounts,
    accountsLoading,
    accountsError,
    selectedSourceId,
    enabled,
    manageOpen,
    syncRunning: conversationSyncRunning || accountTaskRunning,
    openManage,
    closeManage,
    selectAccount,
    syncAccount,
    syncAll,
    accountsChanged,
  };
}
