import { Loader2 } from "lucide-react";
import type { Translator } from "../../../i18n/I18nProvider";
import type { WebBrowserEngine } from "../../../types/accounts";
import { DialogFrame } from "../../foundation/DialogFrame";
import { TruncatedText } from "../../foundation/TruncatedText";
import { Button } from "../../ui/button";
import { browserEngineLabelKey } from "./webAccountPresentation";

export interface WebAccountTakeoverNoticeProps {
  accountLabel: string;
  browserEngine: WebBrowserEngine | null;
  onCancel: () => void | Promise<void>;
  t: Translator;
}

export function WebAccountTakeoverNotice({
  accountLabel,
  browserEngine,
  onCancel,
  t,
}: WebAccountTakeoverNoticeProps) {
  const engine: WebBrowserEngine = browserEngine ?? "chrome";

  function handleCancel() {
    void onCancel();
  }

  return (
    <DialogFrame
      busy
      description={t("conversation.webAccounts.takeover.description", {
        browser: t(browserEngineLabelKey(engine)),
      })}
      footer={
        <>
          <Button
            className="h-10"
            onClick={handleCancel}
            type="button"
            variant="outline"
          >
            {t("conversation.webAccounts.takeover.cancel")}
          </Button>
          <Button
            className="h-10"
            onClick={handleCancel}
            type="button"
            variant="ghost"
          >
            {t("conversation.webAccounts.takeover.skip")}
          </Button>
        </>
      }
      icon={
        <Loader2
          aria-hidden="true"
          className="size-5 animate-spin text-primary"
        />
      }
      layer="nested"
      size="sm"
      title={t("conversation.webAccounts.takeover.title")}
    >
      <div className="grid gap-2 rounded-xl border border-theme-card-border bg-theme-card/55 px-3 py-2.5">
        <span className="text-label-caps uppercase text-outline">
          {t("conversation.webAccounts.manage.title")}
        </span>
        <TruncatedText
          as="p"
          className="text-body-sm text-on-surface"
          focusable={false}
          lines={2}
        >
          {accountLabel}
        </TruncatedText>
      </div>
    </DialogFrame>
  );
}
