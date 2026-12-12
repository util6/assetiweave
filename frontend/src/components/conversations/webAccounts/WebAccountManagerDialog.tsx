import { useEffect, useRef } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import {
  webBridgeStatusKey,
  webBridgeStatusQueryOptions,
  webCompanionInstancesKey,
  webCompanionInstancesQueryOptions,
} from "../../../app/query/accountQueries";
import type { Translator } from "../../../i18n/I18nProvider";
import {
  deleteAccount,
  setAccountEnabled,
  startWebCompanionSyncTask,
} from "../../../services/accounts";
import { notify } from "../../../store/notifications/notificationStore";
import type { AccountView } from "../../../types/accounts";
import { formatErrorMessage } from "../../../utils/error";
import { AppBrandBadge } from "../../apps/AppBrandBadge";
import { Badge } from "../../foundation/Badge";
import { DialogFrame } from "../../foundation/DialogFrame";
import { Button } from "../../ui/button";
import { WebAccountCard } from "./WebAccountCard";
import { WebCompanionBridgeSection } from "./WebCompanionBridgeSection";
import { groupWebAccountsBySite, siteLabelKey } from "./webAccountPresentation";

export interface WebAccountManagerDialogProps {
  open: boolean;
  accounts: AccountView[];
  loading?: boolean;
  error?: string | null;
  onClose: () => void;
  onAccountsChanged: () => void | Promise<void>;
  onSyncAccount?: (account: AccountView) => Promise<void> | void;
  t: Translator;
}

export function WebAccountManagerDialog({
  open,
  accounts,
  loading = false,
  error = null,
  onClose,
  onAccountsChanged,
  onSyncAccount,
  t,
}: WebAccountManagerDialogProps) {
  const queryClient = useQueryClient();
  const lastReportedErrorRef = useRef<string | null>(null);

  const bridgeStatusQuery = useQuery({
    ...webBridgeStatusQueryOptions(),
    enabled: open,
  });
  const instancesQuery = useQuery({
    ...webCompanionInstancesQueryOptions(),
    enabled: open,
  });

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

  async function refreshBridgeAndAccounts() {
    await Promise.all([
      queryClient.invalidateQueries({ queryKey: webBridgeStatusKey }),
      queryClient.invalidateQueries({ queryKey: webCompanionInstancesKey }),
      onAccountsChanged(),
    ]);
  }

  async function handleSync(account: AccountView) {
    try {
      if (onSyncAccount) {
        await onSyncAccount(account);
      } else {
        const siteId = account.web_sync?.site_id?.trim();
        const identifier = account.account.account_identifier?.trim();
        await startWebCompanionSyncTask({
          site_ids: siteId ? [siteId] : [],
          account_identifiers: identifier ? [identifier] : null,
          mode: "incremental",
        });
      }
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
      notify.success(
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
    <DialogFrame
      closeLabel={t("common.close")}
      description={t("conversation.webAccounts.manage.description")}
      footer={
        <Button
          className="h-10"
          onClick={onClose}
          type="button"
          variant="outline"
        >
          {t("conversation.webAccounts.manage.close")}
        </Button>
      }
      onClose={onClose}
      size="xl"
      title={t("conversation.webAccounts.manage.title")}
    >
      <div className="grid max-h-[min(65vh,36rem)] gap-5 overflow-y-auto pr-1">
        <WebCompanionBridgeSection
          instances={instancesQuery.data ?? []}
          instancesLoading={instancesQuery.isLoading}
          onRefresh={refreshBridgeAndAccounts}
          status={bridgeStatusQuery.data ?? null}
          statusLoading={bridgeStatusQuery.isFetching}
          t={t}
        />

        <section
          aria-label={t(
            "conversation.webAccounts.companion.accountsSectionTitle",
          )}
          className="grid gap-3"
        >
          <div className="flex items-center justify-between gap-2">
            <h3 className="text-title-sm font-semibold text-on-surface">
              {t("conversation.webAccounts.companion.accountsSectionTitle")}
            </h3>
            <Badge className="px-2.5 py-0.5 normal-case" tone="neutral">
              {accounts.length}
            </Badge>
          </div>

          {loading ? (
            <p className="text-body-sm text-on-surface-variant">
              {t("conversation.webAccounts.manage.loading")}
            </p>
          ) : null}

          {!loading && !error && accounts.length === 0 ? (
            <div className="grid justify-items-center gap-2 rounded-2xl border border-dashed border-theme-card-border bg-theme-card/45 px-4 py-8 text-center">
              <p className="text-body-sm text-on-surface-variant">
                {t("conversation.webAccounts.manage.empty")}
              </p>
            </div>
          ) : null}

          {groups.map((group) => (
            <section
              className="grid gap-2"
              data-site-id={group.siteId}
              key={group.siteId}
            >
              <header className="flex items-center gap-2">
                <AppBrandBadge
                  appKind={group.siteId}
                  className="size-7"
                  displayName={group.siteId}
                />
                <h4 className="min-w-0 text-body-md font-semibold text-on-surface">
                  {t(siteLabelKey(group.siteId))}
                </h4>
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
                    onToggleEnabled={handleToggleEnabled}
                    onUnbind={handleUnbind}
                    t={t}
                  />
                ))}
              </div>
            </section>
          ))}
        </section>
      </div>
    </DialogFrame>
  );
}
