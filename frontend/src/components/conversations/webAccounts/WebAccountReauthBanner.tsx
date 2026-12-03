import { useState } from "react";
import {
  ChevronDown,
  ChevronUp,
  Settings2,
  ShieldAlert,
} from "lucide-react";
import type { Translator } from "../../../i18n/I18nProvider";
import { cn } from "../../../lib/utils";
import type { AccountView } from "../../../types/accounts";
import { Button } from "../../ui/button";
import { accountPrimaryLabel } from "./webAccountPresentation";

export interface WebAccountReauthBannerProps {
  accounts: AccountView[];
  onVerify: (account: AccountView) => void | Promise<void>;
  onManage: () => void;
  t: Translator;
  className?: string;
}

export function WebAccountReauthBanner({
  accounts,
  onVerify,
  onManage,
  t,
  className,
}: WebAccountReauthBannerProps) {
  const [collapsed, setCollapsed] = useState(false);

  if (accounts.length === 0) {
    return null;
  }

  const separator = t("conversation.webAccounts.banner.nameSeparator");
  const names = accounts.map(accountPrimaryLabel).join(separator);

  return (
    <section
      aria-label={t("conversation.webAccounts.banner.listAria")}
      className={cn(
        "rounded-2xl border border-status-update/30 bg-status-update/10 p-3",
        className,
      )}
      data-testid="web-account-reauth-banner"
    >
      <div className="flex min-w-0 items-start gap-2.5">
        <span className="mt-0.5 grid size-8 shrink-0 place-items-center rounded-full border border-status-update/35 bg-status-update/15 text-status-update">
          <ShieldAlert aria-hidden="true" className="size-4" />
        </span>
        <div className="min-w-0 flex-1">
          <p className="text-body-sm font-semibold text-on-surface">
            {t("conversation.webAccounts.banner.needsReauthTitle", {
              count: accounts.length,
            })}
          </p>
          <p className="mt-0.5 text-body-sm text-on-surface-variant">
            {t("conversation.webAccounts.banner.needsReauthDescription", {
              names,
            })}
          </p>

          {!collapsed ? (
            <ul className="mt-2 grid gap-1.5">
              {accounts.map((account) => {
                const label = accountPrimaryLabel(account);
                return (
                  <li
                    className="flex flex-wrap items-center justify-between gap-2 rounded-xl bg-theme-card/55 px-2.5 py-1.5"
                    key={account.account.id}
                  >
                    <span className="min-w-0 text-body-sm text-on-surface">
                      {label}
                    </span>
                    <Button
                      aria-label={t(
                        "conversation.webAccounts.banner.verifyNowNamed",
                        { name: label },
                      )}
                      className="h-8 rounded-full px-3"
                      onClick={() => void onVerify(account)}
                      size="sm"
                      type="button"
                      variant="outline"
                    >
                      {t("conversation.webAccounts.banner.verifyNow")}
                    </Button>
                  </li>
                );
              })}
            </ul>
          ) : null}
        </div>

        <div className="flex shrink-0 items-center gap-1">
          <Button
            className="h-8 rounded-full px-2.5"
            onClick={onManage}
            size="sm"
            type="button"
            variant="ghost"
          >
            <Settings2 aria-hidden="true" className="size-3.5" />
            <span>{t("conversation.webAccounts.manage")}</span>
          </Button>
          <Button
            aria-expanded={!collapsed}
            aria-label={
              collapsed
                ? t("conversation.webAccounts.banner.expand")
                : t("conversation.webAccounts.banner.collapse")
            }
            className="size-8 rounded-full"
            onClick={() => setCollapsed((current) => !current)}
            size="icon-sm"
            type="button"
            variant="ghost"
          >
            {collapsed ? (
              <ChevronDown aria-hidden="true" className="size-4" />
            ) : (
              <ChevronUp aria-hidden="true" className="size-4" />
            )}
          </Button>
        </div>
      </div>
    </section>
  );
}
