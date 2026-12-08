import type { Translator } from "../../../i18n/I18nProvider";
import type { WebAccountWorkspaceState } from "../../../hooks/conversations/useWebAccountWorkspace";
import { WebAccountManagerDialog } from "./WebAccountManagerDialog";
import { WebAccountTakeoverNotice } from "./WebAccountTakeoverNotice";

export interface WebAccountWorkspaceProps {
  /** 账号工作区接线，来自 `useWebAccountWorkspace`。 */
  workspace: WebAccountWorkspaceState;
  /** 成功提示（账号弹窗内的操作回执）。 */
  onNotifySuccess: (message: string) => void;
  onNotifyError: (message: string) => void;
  t: Translator;
}

/**
 * 网页账号工作区弹窗承载层：账号管理弹窗与浏览器接管提示。
 * 工具栏切换控件已收口至 `WebAccountToolbarControl`，不再在工具栏下方渲染独立横条或横幅。
 */
export function WebAccountWorkspace({
  workspace,
  onNotifySuccess,
  onNotifyError,
  t,
}: WebAccountWorkspaceProps) {
  const {
    accounts,
    accountsLoading,
    accountsError,
    enabled,
    manageOpen,
    takeoverTask,
    takeoverAccount,
    takeoverAccountLabel,
    closeManage,
    accountsChanged,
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
    </>
  );
}
