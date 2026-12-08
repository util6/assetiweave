import { useEffect, useRef, useState } from "react";
import { Plus } from "lucide-react";
import type { Translator } from "../../../i18n/I18nProvider";
import {
  deleteAccount,
  setAccountEnabled,
  setWebAccountKeepalive,
  startWebAccountsSyncTask,
  verifyAccount,
} from "../../../services/accounts";
import { notify } from "../../../store/notifications/notificationStore";
import type { AccountView } from "../../../types/accounts";
import { formatErrorMessage } from "../../../utils/error";
import { AppBrandBadge } from "../../apps/AppBrandBadge";
import { DialogFrame } from "../../foundation/DialogFrame";
import { Badge } from "../../foundation/Badge";
import { Button } from "../../ui/button";
import { WebAccountAddWizard } from "./WebAccountAddWizard";
import { WebAccountCard } from "./WebAccountCard";
import {
  groupWebAccountsBySite,
  siteLabelKey,
} from "./webAccountPresentation";

export interface WebAccountManagerDialogProps {
  open: boolean;
  accounts: AccountView[];
  loading?: boolean;
  error?: string | null;
  initialSiteId?: string | null;
  onClose: () => void;
  onAccountsChanged: () => void | Promise<void>;
  onNotify?: (message: string) => void;
  onNotifyError?: (message: string) => void;
  t: Translator;
}

export function WebAccountManagerDialog({
  open,
  accounts,
  loading = false,
  error = null,
  initialSiteId = null,
  onClose,
  onAccountsChanged,
  onNotify,
  onNotifyError,
  t,
}: WebAccountManagerDialogProps) {
  const [wizardOpen, setWizardOpen] = useState(false);
  const lastReportedErrorRef = useRef<string | null>(null);

  useEffect(() => {
    if (!open || !error) {
      lastReportedErrorRef.current = null;
      return;
    }
    if (lastReportedErrorRef.current !== error) {
      lastReportedErrorRef.current = error;
      notify.error(
        t("conversation.webAccounts.manage.loadFailed", { message: error }),
        { dedupeKey: "web-accounts:manage:load-error" },
      );
    }
  }, [error, open, t]);

  if (!open) {
    return null;
  }

  const groups = groupWebAccountsBySite(accounts);
  const fallbackError = t("conversation.webAccounts.common.actionFailed");

  function reportError(cause: unknown) {
    notify.error(formatErrorMessage(cause, fallbackError));
  }

  async function handleTest(account: AccountView) {
    try {
      const result = await verifyAccount(account.account.id);
      if (result.verified) {
        onNotify?.(t("conversation.webAccounts.action.testSuccess"));
      } else {
        notify.error(
          result.message?.trim() ||
            t("conversation.webAccounts.action.testFailed"),
        );
      }
      await onAccountsChanged();
    } catch (cause) {
      reportError(cause);
    }
  }

  async function handleSync(account: AccountView) {
    try {
      // 立即同步是后台静默同步：遇拦截只会把账号标为 needs_reauth，不弹浏览器。
      await startWebAccountsSyncTask({
        account_ids: [account.account.id],
        allow_interactive: false,
      });
      onNotify?.(t("conversation.webAccounts.action.syncStarted"));
      await onAccountsChanged();
    } catch (cause) {
      reportError(cause);
    }
  }

  async function handleVerify(account: AccountView) {
    try {
      // 去验证 = 接管续跑：走账号同步流水线并允许交互，由任务中心弹浏览器完成登录。
      await startWebAccountsSyncTask({
        account_ids: [account.account.id],
        allow_interactive: true,
      });
      onNotify?.(t("conversation.webAccounts.action.verifyStarted"));
      await onAccountsChanged();
    } catch (cause) {
      reportError(cause);
    }
  }

  async function handleToggleKeepalive(
    account: AccountView,
    enabled: boolean,
  ) {
    try {
      await setWebAccountKeepalive({
        account_id: account.account.id,
        enabled,
        interval_hours: 24,
      });
      await onAccountsChanged();
    } catch (cause) {
      reportError(cause);
    }
  }

  async function handleToggleEnabled(account: AccountView, enabled: boolean) {
    try {
      await setAccountEnabled({
        account_id: account.account.id,
        enabled,
      });
      await onAccountsChanged();
    } catch (cause) {
      reportError(cause);
    }
  }

  async function handleUnbind(account: AccountView, purgeHistory: boolean) {
    try {
      await deleteAccount({
        account_id: account.account.id,
        purge_history: purgeHistory,
      });
      onNotify?.(
        t("conversation.webAccounts.unbind.success", {
          name:
            account.account.account_identifier?.trim() ||
            account.account.display_name,
        }),
      );
      await onAccountsChanged();
    } catch (cause) {
      reportError(cause);
      throw cause;
    }
  }

  return (
    <>
      <DialogFrame
        closeLabel={t("conversation.webAccounts.manage.close")}
        description={t("conversation.webAccounts.manage.description")}
        headerActions={
          <Button
            aria-label={t("conversation.webAccounts.manage.addAccount")}
            className="h-10"
            onClick={() => setWizardOpen(true)}
            type="button"
            variant="default"
          >
            <Plus aria-hidden="true" className="size-4" />
            <span>{t("conversation.webAccounts.manage.addAccount")}</span>
          </Button>
        }
        onClose={onClose}
        size="xl"
        title={t("conversation.webAccounts.manage.title")}
      >
        <div className="max-h-[min(60vh,32rem)] overflow-y-auto pr-1">
          {loading ? (
            <p className="text-body-sm text-on-surface-variant">
              {t("conversation.webAccounts.manage.loading")}
            </p>
          ) : null}

          {!loading && !error && accounts.length === 0 ? (
            <div className="grid justify-items-center gap-3 rounded-2xl border border-dashed border-theme-card-border bg-theme-card/45 px-4 py-10 text-center">
              <p className="text-body-sm text-on-surface-variant">
                {t("conversation.webAccounts.manage.empty")}
              </p>
              <Button
                className="h-10"
                onClick={() => setWizardOpen(true)}
                type="button"
                variant="outline"
              >
                <Plus aria-hidden="true" className="size-4" />
                <span>{t("conversation.webAccounts.manage.addAccount")}</span>
              </Button>
            </div>
          ) : null}

          {groups.map((group) => (
            <section
              className="mt-4 first:mt-0"
              data-site-id={group.siteId}
              key={group.siteId}
            >
              <header className="mb-2 flex items-center gap-2">
                <AppBrandBadge
                  appKind={group.siteId}
                  className="size-7"
                  displayName={group.siteId}
                />
                <h3 className="min-w-0 text-title-sm font-semibold text-on-surface">
                  {t(siteLabelKey(group.siteId))}
                </h3>
                <Badge className="px-2 py-0.5" tone="neutral">
                  {group.accounts.length}
                </Badge>
              </header>
              <div className="grid gap-3 sm:grid-cols-2">
                {group.accounts.map((account) => (
                  <WebAccountCard
                    account={account}
                    key={account.account.id}
                    onSync={handleSync}
                    onTest={handleTest}
                    onToggleEnabled={handleToggleEnabled}
                    onToggleKeepalive={handleToggleKeepalive}
                    onUnbind={handleUnbind}
                    onVerify={handleVerify}
                    t={t}
                  />
                ))}
              </div>
            </section>
          ))}
        </div>
      </DialogFrame>

      {wizardOpen ? (
        <WebAccountAddWizard
          initialSiteId={initialSiteId}
          onClose={() => setWizardOpen(false)}
          onCompleted={async () => {
            await onAccountsChanged();
          }}
          onNotify={onNotify}
          onNotifyError={onNotifyError ?? ((message) => notify.error(message))}
          open
          t={t}
        />
      ) : null}
    </>
  );
}
