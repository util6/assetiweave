import { useId, useState } from "react";
import { Loader2, RefreshCw, Unlink } from "lucide-react";
import type { Translator } from "../../../i18n/I18nProvider";
import { cn } from "../../../lib/utils";
import { panelRecipe } from "../../../theme/recipes";
import type { AccountStatus, AccountView } from "../../../types/accounts";
import { AppBrandBadge } from "../../apps/AppBrandBadge";
import { Badge } from "../../foundation/Badge";
import { DialogFrame } from "../../foundation/DialogFrame";
import { TruncatedText } from "../../foundation/TruncatedText";
import { Button } from "../../ui/button";
import { Switch } from "../../ui/switch";
import {
  accountPrimaryLabel,
  authTypeLabelKey,
  formatAccountTimestamp,
  isAccountEnabled,
  parseSyncedSessionCount,
  resolveAccountSiteId,
  statusLabelKey,
} from "./webAccountPresentation";

export interface WebAccountCardProps {
  account: AccountView;
  onSync: (account: AccountView) => Promise<void> | void;
  onToggleEnabled: (
    account: AccountView,
    enabled: boolean,
  ) => Promise<void> | void;
  onUnbind: (
    account: AccountView,
    purgeHistory: boolean,
  ) => Promise<void> | void;
  t: Translator;
}

type PendingAction = "sync" | "enabled" | "unbind" | null;

export const WEB_ACCOUNT_STATUS_TONE: Record<
  AccountStatus,
  "create" | "conflict" | "update" | "neutral" | "remove"
> = {
  active: "create",
  expiring: "conflict",
  needs_reauth: "update",
  disabled: "neutral",
  error: "remove",
};

function AccountAvatar({
  account,
  siteId,
  fallbackName,
}: {
  account: AccountView;
  siteId: string;
  fallbackName: string;
}) {
  const [imageFailed, setImageFailed] = useState(false);
  const avatarUrl = account.account.avatar_url;
  if (avatarUrl && !imageFailed) {
    return (
      <img
        alt=""
        className="size-10 shrink-0 rounded-full border border-theme-control-border object-cover"
        onError={() => setImageFailed(true)}
        src={avatarUrl}
      />
    );
  }
  return (
    <AppBrandBadge
      appKind={siteId}
      className="size-10 shrink-0"
      displayName={fallbackName}
    />
  );
}

export function WebAccountCard({
  account,
  onSync,
  onToggleEnabled,
  onUnbind,
  t,
}: WebAccountCardProps) {
  const [pendingAction, setPendingAction] = useState<PendingAction>(null);
  const [unbindOpen, setUnbindOpen] = useState(false);
  const [purgeHistory, setPurgeHistory] = useState(false);
  const purgeOptionLabelId = useId();

  const siteId = resolveAccountSiteId(account);
  const status = account.account.status;
  const label = accountPrimaryLabel(account);
  const syncedSessions = parseSyncedSessionCount(account);
  const enabled = isAccountEnabled(account);
  const busy = pendingAction !== null;

  const lastSynced = formatAccountTimestamp(account.web_sync?.last_synced_at);

  async function runAction(
    action: Exclude<PendingAction, null>,
    handler: () => Promise<void> | void,
  ): Promise<boolean> {
    if (busy) {
      return false;
    }
    setPendingAction(action);
    try {
      await handler();
      return true;
    } catch {
      return false;
    } finally {
      setPendingAction(null);
    }
  }

  function openUnbindDialog() {
    setPurgeHistory(false);
    setUnbindOpen(true);
  }

  async function handleConfirmUnbind() {
    const ok = await runAction("unbind", () =>
      onUnbind(account, purgeHistory),
    );
    if (ok) {
      setUnbindOpen(false);
    }
  }

  return (
    <article
      className={cn(
        panelRecipe({ variant: "muted", padding: "md" }),
        "flex min-w-0 flex-col gap-3",
      )}
      data-account-id={account.account.id}
      data-account-status={status}
      data-testid="web-account-card"
    >
      <div className="flex min-w-0 items-start gap-3">
        <AccountAvatar
          account={account}
          fallbackName={siteId}
          siteId={siteId}
        />
        <div className="min-w-0 flex-1">
          <TruncatedText
            as="div"
            className="text-title-sm font-semibold text-on-surface"
            focusable={false}
          >
            {label}
          </TruncatedText>
          {account.account.display_name &&
          account.account.display_name !== label ? (
            <TruncatedText
              as="div"
              className="mt-0.5 text-body-sm text-on-surface-variant"
              focusable={false}
            >
              {account.account.display_name}
            </TruncatedText>
          ) : null}
          <div className="mt-2 flex flex-wrap items-center gap-1.5">
            <Badge className="px-2.5 py-0.5 normal-case" tone="neutral">
              {t(authTypeLabelKey(account.account.auth_type))}
            </Badge>
            <Badge
              className="px-2.5 py-0.5 normal-case"
              tone={WEB_ACCOUNT_STATUS_TONE[status]}
            >
              {t(statusLabelKey(status))}
            </Badge>
          </div>
        </div>
      </div>

      <div className="grid gap-1 text-body-sm text-on-surface-variant">
        {syncedSessions !== null ? (
          <span>
            {t("conversation.webAccounts.card.syncedSessions", {
              count: syncedSessions,
            })}
          </span>
        ) : null}
        <span>
          {lastSynced
            ? t("conversation.webAccounts.card.lastSynced", {
                time: lastSynced,
              })
            : t("conversation.webAccounts.card.neverSynced")}
        </span>
      </div>

      {account.account.last_error_message ? (
        <TruncatedText
          as="p"
          className="rounded-xl border border-status-remove/30 bg-status-remove/10 px-2.5 py-2 text-body-sm text-status-remove"
          focusable={false}
          lines={2}
        >
          {t("conversation.webAccounts.card.failureDiagnostic", {
            message: account.account.last_error_message,
          })}
        </TruncatedText>
      ) : null}

      <div className="grid grid-cols-2 gap-2">
        <Button
          aria-label={t("conversation.webAccounts.action.syncNow")}
          className="h-9"
          disabled={busy || !enabled}
          onClick={() => void runAction("sync", () => onSync(account))}
          type="button"
          variant="outline"
        >
          <RefreshCw
            aria-hidden="true"
            className={cn(
              "size-4",
              pendingAction === "sync" && "animate-spin",
            )}
          />
          <span>{t("conversation.webAccounts.action.syncNow")}</span>
        </Button>
        <Button
          aria-label={t("conversation.webAccounts.action.unbind")}
          className="h-9"
          disabled={busy}
          onClick={openUnbindDialog}
          type="button"
          variant="outline"
        >
          <Unlink aria-hidden="true" className="size-4" />
          <span>{t("conversation.webAccounts.action.unbind")}</span>
        </Button>
      </div>

      <label className="flex items-center justify-between gap-3 rounded-xl border border-theme-control-border/60 bg-theme-control/45 px-3 py-2">
        <span className="min-w-0 text-body-sm text-on-surface-variant">
          {enabled
            ? t("conversation.webAccounts.action.disable")
            : t("conversation.webAccounts.action.enable")}
        </span>
        <Switch
          aria-label={t("conversation.webAccounts.action.enable")}
          checked={enabled}
          disabled={busy}
          onCheckedChange={(next) => {
            void runAction("enabled", () => onToggleEnabled(account, next));
          }}
        />
      </label>

      {unbindOpen ? (
        <DialogFrame
          busy={pendingAction === "unbind"}
          closeLabel={t("conversation.webAccounts.unbind.cancel")}
          description={t("conversation.webAccounts.unbind.description")}
          footer={
            <>
              <Button
                className="h-10"
                disabled={pendingAction === "unbind"}
                onClick={() => setUnbindOpen(false)}
                type="button"
                variant="outline"
              >
                {t("conversation.webAccounts.unbind.cancel")}
              </Button>
              <Button
                className="h-10"
                disabled={pendingAction === "unbind"}
                onClick={() => void handleConfirmUnbind()}
                type="button"
                variant="destructive"
              >
                {pendingAction === "unbind" ? (
                  <Loader2 aria-hidden="true" className="size-4 animate-spin" />
                ) : null}
                {t("conversation.webAccounts.unbind.confirm")}
              </Button>
            </>
          }
          layer="nested"
          onClose={() => setUnbindOpen(false)}
          size="sm"
          title={t("conversation.webAccounts.unbind.title")}
        >
          <div className="grid gap-3">
            <TruncatedText
              as="p"
              className="text-body-sm text-on-surface"
              focusable={false}
              lines={2}
            >
              {label}
            </TruncatedText>
            <p className="text-body-sm text-on-surface-variant">
              {t("conversation.webAccounts.unbind.keepHistoryDefault")}
            </p>
            <div className="flex items-center justify-between gap-3 rounded-xl border border-theme-card-border bg-theme-card/65 p-3 text-body-sm text-on-surface-variant">
              <span className="min-w-0" id={purgeOptionLabelId}>
                {t("conversation.webAccounts.unbind.purgeOption")}
              </span>
              <Switch
                aria-labelledby={purgeOptionLabelId}
                checked={purgeHistory}
                disabled={pendingAction === "unbind"}
                onCheckedChange={(next) => setPurgeHistory(next)}
              />
            </div>
          </div>
        </DialogFrame>
      ) : null}
    </article>
  );
}
