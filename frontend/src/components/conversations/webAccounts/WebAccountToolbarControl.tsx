import * as DropdownMenuPrimitive from "@radix-ui/react-dropdown-menu";
import {
  Check,
  ChevronDown,
  Globe,
  Layers,
  RefreshCw,
  Settings2,
  ShieldAlert,
} from "lucide-react";
import { useMemo, useState } from "react";
import { resolveAppIdentity } from "../../../config/appIdentity";
import type { Translator } from "../../../i18n/I18nProvider";
import { cn } from "../../../lib/utils";
import type { AccountStatus, AccountView } from "../../../types/accounts";
import { AppBrandBadge } from "../../apps/AppBrandBadge";
import { Badge } from "../../foundation/Badge";
import { TruncatedText } from "../../foundation/TruncatedText";
import { Button } from "../../ui/button";
import { LazyTooltip } from "../../ui/tooltip";
import {
  accountPrimaryLabel,
  resolveAccountSiteId,
  statusLabelKey,
} from "./webAccountPresentation";

export interface WebAccountToolbarControlProps {
  accounts: AccountView[];
  loading?: boolean;
  onManageAccounts: () => void;
  onSelectAccount: (account: AccountView | null) => void;
  onSyncAccount: (account: AccountView) => void;
  onSyncAll: () => void;
  onVerifyAccount: (account: AccountView) => void | Promise<void>;
  selectedSourceId: string | null;
  syncRunning: boolean;
  t: Translator;
  className?: string;
  /** 深链：跳到一级「账号 → 网页同步账号」工作区（工单 417）。 */
  onOpenAccountsWorkspace?: () => void;
}

const STATUS_DOT_CLASS: Record<AccountStatus, string> = {
  active:
    "bg-status-create shadow-[0_0_8px_rgb(var(--color-status-create)/0.55)]",
  expiring:
    "bg-status-conflict shadow-[0_0_8px_rgb(var(--color-status-conflict)/0.45)]",
  needs_reauth: "bg-status-update ring-2 ring-status-conflict/65",
  disabled: "bg-outline/65",
  error:
    "bg-status-remove shadow-[0_0_8px_rgb(var(--color-status-remove)/0.55)]",
};

const STATUS_BADGE_TONE: Record<
  AccountStatus,
  "create" | "conflict" | "update" | "neutral" | "remove"
> = {
  active: "create",
  expiring: "conflict",
  needs_reauth: "update",
  disabled: "neutral",
  error: "remove",
};

function ProviderAvatar({ account }: { account: AccountView }) {
  const [imageError, setImageError] = useState(false);
  const avatarUrl = account.account.avatar_url;
  if (avatarUrl && !imageError) {
    return (
      <img
        alt=""
        className="size-4 shrink-0 rounded-full object-cover"
        onError={() => setImageError(true)}
        src={avatarUrl}
      />
    );
  }

  const brandHint = resolveAccountSiteId(account);
  if (!resolveAppIdentity(brandHint)) {
    return (
      <span className="grid size-4 shrink-0 place-items-center rounded-full bg-theme-control-hover/80 text-on-surface-variant">
        <Globe aria-hidden="true" className="size-2.5" />
      </span>
    );
  }

  return (
    <AppBrandBadge
      appKind={brandHint}
      className="size-4 shrink-0"
      displayName={brandHint}
    />
  );
}

function accountProviderLabel(account: AccountView): string {
  return account.web_sync?.site_id || account.account.provider;
}

export function WebAccountToolbarControl({
  accounts,
  loading = false,
  onManageAccounts,
  onSelectAccount,
  onSyncAccount,
  onSyncAll,
  onVerifyAccount,
  selectedSourceId,
  syncRunning,
  t,
  className,
  onOpenAccountsWorkspace,
}: WebAccountToolbarControlProps) {
  const [open, setOpen] = useState(false);

  const selectedAccount = useMemo(
    () =>
      accounts.find((item) => item.web_sync?.source_id === selectedSourceId) ??
      null,
    [accounts, selectedSourceId],
  );
  const reauthCount = useMemo(
    () =>
      accounts.filter((item) => item.account.status === "needs_reauth").length,
    [accounts],
  );

  const selectedLabel = selectedAccount
    ? accountPrimaryLabel(selectedAccount)
    : null;
  const quickSyncLabel =
    selectedAccount?.web_sync?.source_id && selectedLabel
      ? t("conversation.webAccounts.syncCurrentNamed", {
          name: selectedLabel,
        })
      : t("conversation.webAccounts.syncAll");

  function handleQuickSync() {
    if (selectedAccount?.web_sync?.source_id) {
      onSyncAccount(selectedAccount);
      return;
    }
    onSyncAll();
  }

  return (
    <div
      aria-label={t("conversation.webAccounts.switcherAria")}
      className={cn(
        "inline-flex h-10 shrink-0 items-center rounded-2xl border border-theme-control-border/70 bg-theme-control/68 text-theme-control-fg shadow-[var(--theme-shadow-control-inset)] backdrop-blur-md",
        className,
      )}
      data-testid="web-account-toolbar-control"
      role="group"
    >
      <DropdownMenuPrimitive.Root onOpenChange={setOpen} open={open}>
        <DropdownMenuPrimitive.Trigger asChild>
          <Button
            aria-expanded={open}
            aria-label={t("conversation.webAccounts.switcherAria")}
            className={cn(
              "h-full gap-1.5 rounded-l-2xl rounded-r-none px-2.5 text-body-sm font-medium",
              open && "bg-theme-control-hover text-primary",
            )}
            size="sm"
            type="button"
            variant="ghost"
          >
            {selectedAccount ? (
              <>
                <ProviderAvatar account={selectedAccount} />
                <TruncatedText
                  className="max-w-[9rem] text-body-sm"
                  focusable={false}
                >
                  {selectedLabel}
                </TruncatedText>
                <span
                  aria-hidden="true"
                  className={cn(
                    "size-2 shrink-0 rounded-full",
                    STATUS_DOT_CLASS[selectedAccount.account.status],
                  )}
                  data-status-light={selectedAccount.account.status}
                />
              </>
            ) : (
              <>
                <Layers aria-hidden="true" className="size-3.5 shrink-0" />
                <span className="whitespace-nowrap">
                  {t("conversation.webAccounts.allAccounts")}
                </span>
                <Badge className="px-1.5 py-0 text-label-caps" tone="neutral">
                  {accounts.length}
                </Badge>
              </>
            )}
            {reauthCount > 0 ? (
              <LazyTooltip
                content={t("conversation.webAccounts.banner.needsReauthTitle", {
                  count: reauthCount,
                })}
              >
                <Badge
                  className="gap-1 px-1.5 py-0 text-label-caps normal-case"
                  data-testid="web-account-reauth-count"
                  tone="conflict"
                >
                  <ShieldAlert aria-hidden="true" className="size-3" />
                  <span>{reauthCount}</span>
                </Badge>
              </LazyTooltip>
            ) : null}
            <ChevronDown
              aria-hidden="true"
              className={cn(
                "size-3.5 shrink-0 transition-transform duration-200",
                open && "rotate-180",
              )}
            />
          </Button>
        </DropdownMenuPrimitive.Trigger>

        <DropdownMenuPrimitive.Portal>
          <DropdownMenuPrimitive.Content
            align="start"
            className="ui-menu z-[100] w-80 rounded-2xl border border-theme-card-border/75 bg-theme-card/90 p-2 text-theme-control-fg shadow-[var(--theme-shadow-panel)] backdrop-blur-xl"
            collisionPadding={12}
            sideOffset={8}
          >
            <DropdownMenuPrimitive.Item
              className={cn(
                "grid h-9 cursor-default grid-cols-[1rem_minmax(0,1fr)_auto_1rem] items-center gap-2 rounded-xl px-2 text-left text-body-sm outline-none transition-[background-color,color] duration-200",
                selectedSourceId === null
                  ? "bg-theme-control-hover text-primary"
                  : "text-on-surface-variant hover:bg-theme-control-hover hover:text-on-surface",
              )}
              onSelect={() => onSelectAccount(null)}
            >
              <Layers aria-hidden="true" className="size-3.5 shrink-0" />
              <TruncatedText focusable={false}>
                {t("conversation.webAccounts.allAccounts")}
              </TruncatedText>
              <Badge className="px-1.5 py-0 text-label-caps" tone="neutral">
                {accounts.length}
              </Badge>
              {selectedSourceId === null ? (
                <Check
                  aria-hidden="true"
                  className="size-3.5 justify-self-end"
                />
              ) : (
                <span />
              )}
            </DropdownMenuPrimitive.Item>

            <DropdownMenuPrimitive.Separator className="my-1.5 h-px bg-theme-control-border" />

            <div className="flex max-h-[min(20rem,var(--radix-dropdown-menu-content-available-height))] flex-col gap-1 overflow-y-auto pr-1">
              {accounts.length === 0 ? (
                <div className="px-2 py-2 text-body-sm text-outline">
                  {loading
                    ? t("conversation.webAccounts.manage.loading")
                    : t("conversation.webAccounts.emptyHint")}
                </div>
              ) : (
                accounts.map((item) => {
                  const sourceId = item.web_sync?.source_id ?? null;
                  const isSelected = Boolean(
                    sourceId && selectedSourceId === sourceId,
                  );
                  const label = accountPrimaryLabel(item);
                  const provider = accountProviderLabel(item);
                  const status = item.account.status;
                  const statusText = t(statusLabelKey(status));

                  return (
                    <div
                      className="flex items-center gap-1.5"
                      data-account-id={item.account.id}
                      data-account-status={status}
                      data-source-id={sourceId ?? undefined}
                      key={item.account.id}
                    >
                      <DropdownMenuPrimitive.Item
                        aria-label={t("conversation.webAccounts.accountLabel", {
                          name: label,
                          provider,
                          status: statusText,
                        })}
                        className={cn(
                          "flex h-9 min-w-0 flex-1 cursor-default items-center gap-2 rounded-xl px-2 text-left text-body-sm outline-none transition-[background-color,color] duration-200",
                          isSelected
                            ? "bg-theme-control-hover text-primary"
                            : "text-on-surface-variant hover:bg-theme-control-hover hover:text-on-surface",
                          status === "disabled" && !isSelected && "opacity-70",
                        )}
                        onSelect={() => onSelectAccount(item)}
                      >
                        <ProviderAvatar account={item} />
                        <TruncatedText
                          className="min-w-0 flex-1 text-body-sm"
                          focusable={false}
                        >
                          {label}
                        </TruncatedText>
                        <LazyTooltip content={statusText}>
                          <span
                            aria-hidden="true"
                            className={cn(
                              "size-2 shrink-0 rounded-full",
                              STATUS_DOT_CLASS[status],
                            )}
                            data-status-light={status}
                          />
                        </LazyTooltip>
                        {status !== "active" ? (
                          <Badge
                            className="shrink-0 px-1.5 py-0 text-label-caps normal-case"
                            tone={STATUS_BADGE_TONE[status]}
                          >
                            {statusText}
                          </Badge>
                        ) : null}
                        {isSelected ? (
                          <Check
                            aria-hidden="true"
                            className="size-3.5 shrink-0"
                          />
                        ) : null}
                      </DropdownMenuPrimitive.Item>

                      {status === "needs_reauth" ? (
                        <Button
                          aria-label={t(
                            "conversation.webAccounts.banner.verifyNowNamed",
                            { name: label },
                          )}
                          className="h-7 shrink-0 rounded-full px-2.5 text-caption"
                          disabled={syncRunning}
                          onClick={(event) => {
                            event.stopPropagation();
                            setOpen(false);
                            void onVerifyAccount(item);
                          }}
                          size="sm"
                          type="button"
                          variant="outline"
                        >
                          {t("conversation.webAccounts.banner.verifyNow")}
                        </Button>
                      ) : null}
                    </div>
                  );
                })
              )}
            </div>

            <DropdownMenuPrimitive.Separator className="my-1.5 h-px bg-theme-control-border" />

            <div className="flex flex-col gap-1">
              {selectedAccount?.web_sync?.source_id ? (
                <DropdownMenuPrimitive.Item
                  className={cn(
                    "flex h-9 cursor-default items-center gap-2 rounded-xl px-2 text-body-sm text-on-surface-variant outline-none transition-[background-color,color] duration-200 hover:bg-theme-control-hover hover:text-on-surface",
                    syncRunning && "pointer-events-none opacity-50",
                  )}
                  disabled={syncRunning}
                  onSelect={() => onSyncAccount(selectedAccount)}
                >
                  <RefreshCw
                    aria-hidden="true"
                    className={cn(
                      "size-3.5 shrink-0",
                      syncRunning && "animate-spin",
                    )}
                  />
                  <TruncatedText focusable={false}>
                    {syncRunning
                      ? t("conversation.webAccounts.syncing")
                      : t("conversation.webAccounts.syncCurrentNamed", {
                          name: selectedLabel ?? "",
                        })}
                  </TruncatedText>
                </DropdownMenuPrimitive.Item>
              ) : null}

              <DropdownMenuPrimitive.Item
                className={cn(
                  "flex h-9 cursor-default items-center gap-2 rounded-xl px-2 text-body-sm text-on-surface-variant outline-none transition-[background-color,color] duration-200 hover:bg-theme-control-hover hover:text-on-surface",
                  syncRunning && "pointer-events-none opacity-50",
                )}
                disabled={syncRunning}
                onSelect={() => onSyncAll()}
              >
                <RefreshCw
                  aria-hidden="true"
                  className={cn(
                    "size-3.5 shrink-0",
                    syncRunning && "animate-spin",
                  )}
                />
                <span>
                  {syncRunning
                    ? t("conversation.webAccounts.syncing")
                    : t("conversation.webAccounts.syncAll")}
                </span>
              </DropdownMenuPrimitive.Item>

              <DropdownMenuPrimitive.Item
                className="flex h-9 cursor-default items-center gap-2 rounded-xl px-2 text-body-sm text-on-surface-variant outline-none transition-[background-color,color] duration-200 hover:bg-theme-control-hover hover:text-on-surface"
                onSelect={() => onManageAccounts()}
              >
                <Settings2 aria-hidden="true" className="size-3.5 shrink-0" />
                <span>{t("conversation.webAccounts.manage")}</span>
              </DropdownMenuPrimitive.Item>

              {onOpenAccountsWorkspace ? (
                <DropdownMenuPrimitive.Item
                  className="flex h-9 cursor-default items-center gap-2 rounded-xl px-2 text-body-sm text-on-surface-variant outline-none transition-[background-color,color] duration-200 hover:bg-theme-control-hover hover:text-on-surface"
                  onSelect={() => onOpenAccountsWorkspace()}
                >
                  <Layers aria-hidden="true" className="size-3.5 shrink-0" />
                  <span>在「账号」工作区中管理</span>
                </DropdownMenuPrimitive.Item>
              ) : null}
            </div>
          </DropdownMenuPrimitive.Content>
        </DropdownMenuPrimitive.Portal>
      </DropdownMenuPrimitive.Root>

      <span
        aria-hidden="true"
        className="h-5 w-px shrink-0 bg-theme-control-border/70"
      />

      <LazyTooltip
        content={
          syncRunning ? t("conversation.webAccounts.syncing") : quickSyncLabel
        }
      >
        <Button
          aria-label={quickSyncLabel}
          className="size-9 rounded-none px-0"
          disabled={syncRunning}
          onClick={handleQuickSync}
          size="icon-sm"
          type="button"
          variant="ghost"
        >
          <RefreshCw
            aria-hidden="true"
            className={cn("size-4", syncRunning && "animate-spin")}
          />
        </Button>
      </LazyTooltip>

      <span
        aria-hidden="true"
        className="h-5 w-px shrink-0 bg-theme-control-border/70"
      />

      <LazyTooltip content={t("conversation.webAccounts.manage")}>
        <Button
          aria-label={t("conversation.webAccounts.manage")}
          className="size-9 rounded-l-none rounded-r-2xl px-0"
          onClick={onManageAccounts}
          size="icon-sm"
          type="button"
          variant="ghost"
        >
          <Settings2 aria-hidden="true" className="size-4" />
        </Button>
      </LazyTooltip>
    </div>
  );
}
