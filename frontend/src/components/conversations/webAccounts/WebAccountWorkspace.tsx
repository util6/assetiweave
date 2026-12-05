import type { Translator } from "../../../i18n/I18nProvider";
import type { ConversationSessionView } from "../../../store/ui/conversationUiStore";
import type { WebAccountWorkspaceState } from "../../../hooks/conversations/useWebAccountWorkspace";
import { WebAccountSwitcherBar } from "../WebAccountSwitcherBar";
import { WebAccountManagerDialog } from "./WebAccountManagerDialog";
import { WebAccountReauthBanner } from "./WebAccountReauthBanner";
import { WebAccountTakeoverNotice } from "./WebAccountTakeoverNotice";

export interface WebAccountWorkspaceProps {
  /** 账号工作区接线，来自 `useWebAccountWorkspace`。 */
  workspace: WebAccountWorkspaceState;
  sessionView: ConversationSessionView;
  /** 成功提示（账号弹窗内的操作回执）。 */
  onNotifySuccess: (message: string) => void;
  onNotifyError: (message: string) => void;
  t: Translator;
}

/**
 * 网页账号工作区面板：账号管理弹窗、接管提示、失效横幅与账号切换条的装配。
 * 页面只负责把 hook 结果与当前会话视图传进来，不再逐个拼装它们的状态与回调。
 */
export function WebAccountWorkspace({
  workspace,
  sessionView,
  onNotifySuccess,
  onNotifyError,
  t,
}: WebAccountWorkspaceProps) {
  const {
    accounts,
    accountsLoading,
    accountsError,
    selectedSourceId,
    reauthAccounts,
    enabled,
    manageOpen,
    syncRunning,
    takeoverTask,
    takeoverAccount,
    takeoverAccountLabel,
    closeManage,
    openManage,
    selectAccount,
    syncAccount,
    syncAll,
    accountsChanged,
    verifyAccount,
    cancelTakeover,
  } = workspace;

  return (
    <>
      {enabled ? (
        <WebAccountManagerDialog
          accounts={accounts}
          error={accountsError}
          loading={accountsLoading}
          onAccountsChanged={accountsChanged}
          onClose={closeManage}
          onNotify={onNotifySuccess}
          onNotifyError={onNotifyError}
          open={manageOpen}
          t={t}
        />
      ) : null}

      {takeoverTask && takeoverAccountLabel ? (
        <WebAccountTakeoverNotice
          accountLabel={takeoverAccountLabel}
          browserEngine={takeoverAccount?.web_sync?.browser_engine ?? null}
          onCancel={cancelTakeover}
          t={t}
        />
      ) : null}

      {enabled && sessionView === "browser" ? (
        <>
          {reauthAccounts.length > 0 ? (
            <WebAccountReauthBanner
              accounts={reauthAccounts}
              className="mt-4"
              onManage={openManage}
              onVerify={verifyAccount}
              t={t}
            />
          ) : null}
          <WebAccountSwitcherBar
            accounts={accounts}
            className={reauthAccounts.length > 0 ? "mt-3" : "mt-4"}
            loading={accountsLoading}
            onManageAccounts={openManage}
            onSelectAccount={selectAccount}
            onSyncAccount={(account) => void syncAccount(account)}
            onSyncAll={() => void syncAll()}
            selectedSourceId={selectedSourceId}
            syncRunning={syncRunning}
            t={t}
          />
        </>
      ) : null}
    </>
  );
}
