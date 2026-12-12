import type { Translator } from "../../../i18n/I18nProvider";
import type { WebAccountWorkspaceState } from "../../../hooks/conversations/useWebAccountWorkspace";
import { WebAccountManagerDialog } from "./WebAccountManagerDialog";

export interface WebAccountWorkspaceProps {
  /** 账号工作区接线，来自 `useWebAccountWorkspace`。 */
  workspace: WebAccountWorkspaceState;
  t: Translator;
}

/**
 * 网页账号工作区弹窗承载层：伴侣配对与已发现站点账号管理弹窗。
 */
export function WebAccountWorkspace({
  workspace,
  t,
}: WebAccountWorkspaceProps) {
  const {
    accounts,
    accountsLoading,
    accountsError,
    enabled,
    manageOpen,
    closeManage,
    accountsChanged,
    syncAccount,
  } = workspace;

  if (!enabled) {
    return null;
  }

  return (
    <WebAccountManagerDialog
      accounts={accounts}
      error={accountsError}
      loading={accountsLoading}
      onAccountsChanged={accountsChanged}
      onClose={closeManage}
      onSyncAccount={syncAccount}
      open={manageOpen}
      t={t}
    />
  );
}
