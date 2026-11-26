import { useState } from "react";
import {
  Bot,
  Globe,
  Layers,
  MessageSquareText,
  RefreshCw,
  Settings2,
  Sparkles,
} from "lucide-react";
import type { Translator } from "../../i18n/I18nProvider";
import type { TranslationKey } from "../../i18n/messages";
import { cn } from "../../lib/utils";
import { panelRecipe } from "../../theme/recipes";
import type { AccountStatus, AccountView } from "../../types/accounts";
import { Badge } from "../foundation/Badge";
import { TruncatedText } from "../foundation/TruncatedText";
import { Button } from "../ui/button";
import {
  Tooltip,
  TooltipContent,
  TooltipProvider,
  TooltipTrigger,
} from "../ui/tooltip";

export interface WebAccountSwitcherBarProps {
  accounts: AccountView[];
  loading?: boolean;
  onManageAccounts: () => void;
  onSelectAccount: (account: AccountView | null) => void;
  onSyncAccount: (account: AccountView) => void;
  onSyncAll: () => void;
  selectedSourceId: string | null;
  syncRunning: boolean;
  t: Translator;
  className?: string;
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

  const hint = (
    account.web_sync?.site_id ||
    account.account.provider ||
    ""
  ).toLowerCase();

  let Icon = Globe;
  if (hint.includes("chatgpt") || hint.includes("openai")) {
    Icon = Bot;
  } else if (hint.includes("gemini") || hint.includes("google")) {
    Icon = Sparkles;
  } else if (hint.includes("qwen")) {
    Icon = MessageSquareText;
  }

  return (
    <span className="grid size-4 shrink-0 place-items-center rounded-full bg-theme-control-hover/80 text-on-surface-variant">
      <Icon aria-hidden="true" className="size-2.5" />
    </span>
  );
}

function accountStatusLabel(status: AccountStatus, t: Translator): string {
  const key = `conversation.webAccounts.status.${status}` as TranslationKey;
  return t(key);
}

function accountPrimaryLabel(item: AccountView): string {
  return (
    item.account.account_identifier?.trim() ||
    item.account.display_name.trim() ||
    item.web_sync?.site_id ||
    item.account.provider
  );
}

function accountProviderLabel(item: AccountView): string {
  return item.web_sync?.site_id || item.account.provider;
}

export function WebAccountSwitcherBar({
  accounts,
  loading = false,
  onManageAccounts,
  onSelectAccount,
  onSyncAccount,
  onSyncAll,
  selectedSourceId,
  syncRunning,
  t,
  className,
}: WebAccountSwitcherBarProps) {
  const selectedAccount =
    accounts.find((item) => item.web_sync?.source_id === selectedSourceId) ??
    null;

  return (
    <TooltipProvider>
      <section
        aria-label={t("conversation.webAccounts.switcherAria")}
        className={cn(
          panelRecipe({ padding: "sm", variant: "toolbar" }),
          "flex flex-wrap items-center justify-between gap-2.5 rounded-2xl",
          className,
        )}
        data-testid="web-account-switcher-bar"
      >
        <div className="flex min-w-0 flex-1 items-center gap-1.5 overflow-x-auto py-0.5">
          <Button
            aria-pressed={selectedSourceId === null}
            className={cn(
              "h-8 shrink-0 gap-1.5 rounded-full border px-3 text-body-sm transition-all duration-200",
              selectedSourceId === null
                ? "border-theme-nav-active-border/55 bg-theme-nav-active/85 font-semibold text-theme-nav-active-fg shadow-[0_6px_18px_rgb(var(--theme-glow)/0.14),inset_0_1px_0_rgb(var(--theme-inset-highlight)/0.22)] hover:bg-theme-nav-active/90 hover:text-theme-nav-active-fg"
                : "border-theme-control-border/75 bg-theme-control/65 text-on-surface-variant hover:bg-theme-control-hover hover:text-on-surface",
            )}
            onClick={() => onSelectAccount(null)}
            size="sm"
            type="button"
            variant="ghost"
          >
            <Layers aria-hidden="true" className="size-3.5 shrink-0" />
            <span>{t("conversation.webAccounts.allAccounts")}</span>
            <Badge
              className="px-1.5 py-0 text-label-caps"
              tone={selectedSourceId === null ? "primary" : "neutral"}
            >
              {accounts.length}
            </Badge>
          </Button>

          {accounts.map((item) => {
            const sourceId = item.web_sync?.source_id ?? null;
            const isSelected = Boolean(
              sourceId && selectedSourceId === sourceId,
            );
            const label = accountPrimaryLabel(item);
            const provider = accountProviderLabel(item);
            const status = item.account.status;
            const statusText = accountStatusLabel(status, t);

            return (
              <Button
                aria-label={t("conversation.webAccounts.accountLabel", {
                  name: label,
                  provider,
                  status: statusText,
                })}
                aria-pressed={isSelected}
                className={cn(
                  "h-8 max-w-[16rem] shrink-0 gap-2 rounded-full border px-2.5 text-body-sm transition-all duration-200",
                  isSelected
                    ? "border-theme-nav-active-border/55 bg-theme-nav-active/85 font-semibold text-theme-nav-active-fg shadow-[0_6px_18px_rgb(var(--theme-glow)/0.14),inset_0_1px_0_rgb(var(--theme-inset-highlight)/0.22)] hover:bg-theme-nav-active/90 hover:text-theme-nav-active-fg"
                    : "border-theme-control-border/75 bg-theme-control/65 text-on-surface-variant hover:bg-theme-control-hover hover:text-on-surface",
                  status === "disabled" && !isSelected && "opacity-70",
                )}
                data-account-id={item.account.id}
                data-account-status={status}
                data-source-id={sourceId ?? undefined}
                key={item.account.id}
                onClick={() => onSelectAccount(item)}
                size="sm"
                type="button"
                variant="ghost"
              >
                <ProviderAvatar account={item} />
                <TruncatedText
                  className="max-w-[9.5rem] text-body-sm"
                  focusable={false}
                >
                  {label}
                </TruncatedText>
                <Tooltip>
                  <TooltipTrigger asChild>
                    <span
                      aria-hidden="true"
                      className={cn(
                        "size-2 shrink-0 rounded-full",
                        STATUS_DOT_CLASS[status],
                      )}
                      data-status-light={status}
                    />
                  </TooltipTrigger>
                  <TooltipContent>{statusText}</TooltipContent>
                </Tooltip>
                {status !== "active" ? (
                  <Badge
                    className="px-1.5 py-0 text-label-caps normal-case"
                    tone={STATUS_BADGE_TONE[status]}
                  >
                    {statusText}
                  </Badge>
                ) : null}
              </Button>
            );
          })}

          {!loading && accounts.length === 0 ? (
            <span className="px-2 text-body-sm text-on-surface-variant">
              {t("conversation.webAccounts.emptyHint")}
            </span>
          ) : null}
        </div>

        <div className="flex shrink-0 items-center gap-2">
          {selectedAccount && selectedAccount.web_sync?.source_id ? (
            <Button
              aria-label={t("conversation.webAccounts.syncCurrentNamed", {
                name: accountPrimaryLabel(selectedAccount),
              })}
              className="h-8 gap-1.5 rounded-xl px-3"
              disabled={syncRunning}
              onClick={() => onSyncAccount(selectedAccount)}
              size="sm"
              type="button"
              variant="outline"
            >
              <RefreshCw
                aria-hidden="true"
                className={cn("size-3.5", syncRunning && "animate-spin")}
              />
              <span>
                {syncRunning
                  ? t("conversation.webAccounts.syncing")
                  : t("conversation.webAccounts.syncCurrent")}
              </span>
            </Button>
          ) : null}

          <Button
            className="h-8 gap-1.5 rounded-xl px-3"
            disabled={syncRunning}
            onClick={onSyncAll}
            size="sm"
            type="button"
            variant="outline"
          >
            <RefreshCw
              aria-hidden="true"
              className={cn("size-3.5", syncRunning && "animate-spin")}
            />
            <span>
              {syncRunning
                ? t("conversation.webAccounts.syncing")
                : t("conversation.webAccounts.syncAll")}
            </span>
          </Button>

          <Button
            className="h-8 gap-1.5 rounded-xl px-3"
            onClick={onManageAccounts}
            size="sm"
            type="button"
            variant="outline"
          >
            <Settings2 aria-hidden="true" className="size-3.5" />
            <span>{t("conversation.webAccounts.manage")}</span>
          </Button>
        </div>
      </section>
    </TooltipProvider>
  );
}
