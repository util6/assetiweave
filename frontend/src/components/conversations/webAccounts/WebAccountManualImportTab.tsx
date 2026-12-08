import { useState } from "react";
import { ClipboardPaste, Loader2 } from "lucide-react";
import type { Translator } from "../../../i18n/I18nProvider";
import { importWebAccountFromManualInput } from "../../../services/accounts";
import { notify } from "../../../store/notifications/notificationStore";
import { cn } from "../../../lib/utils";
import { controlRecipe } from "../../../theme/recipes";
import { formatErrorMessage } from "../../../utils/error";
import { Button } from "../../ui/button";
import { SimpleSelect } from "../../ui/select";
import {
  isWebAccountSiteId,
  siteLabelKey,
  WEB_ACCOUNT_SITES,
} from "./webAccountPresentation";

export interface WebAccountManualImportTabProps {
  initialSiteId?: string | null;
  onCompleted: () => void | Promise<void>;
  onNotify?: (message: string) => void;
  t: Translator;
}

const MASKED_CREDENTIAL_PATTERN = /•|\*{3,}/;
const SITE_OPTIONS = WEB_ACCOUNT_SITES.map((siteId) => ({
  labelKey: siteLabelKey(siteId),
  value: siteId,
}));

export function WebAccountManualImportTab({
  initialSiteId = null,
  onCompleted,
  onNotify,
  t,
}: WebAccountManualImportTabProps) {
  const [siteId, setSiteId] = useState<string>(
    initialSiteId && isWebAccountSiteId(initialSiteId)
      ? initialSiteId
      : WEB_ACCOUNT_SITES[0],
  );
  const [input, setInput] = useState("");
  const [submitting, setSubmitting] = useState(false);
  const [validationError, setValidationError] = useState<string | null>(null);

  async function handleSubmit() {
    const trimmed = input.trim();
    if (!trimmed) {
      return;
    }
    if (MASKED_CREDENTIAL_PATTERN.test(trimmed)) {
      setValidationError(t("conversation.webAccounts.wizard.manualMasked"));
      return;
    }
    setSubmitting(true);
    setValidationError(null);
    notify.dismissByDedupeKey("web-accounts:manual-import:error");
    try {
      const result = await importWebAccountFromManualInput({
        site_id: siteId,
        input: trimmed,
      });
      const name =
        result.account.account.account_identifier?.trim() ||
        result.account.account.display_name;
      onNotify?.(
        t("conversation.webAccounts.wizard.manualSuccess", { name }),
      );
      setInput("");
      await onCompleted();
    } catch (cause) {
      const rawMessage = formatErrorMessage(
        cause,
        t("conversation.webAccounts.common.actionFailed"),
      );
      notify.error(
        `${rawMessage}\n${t("conversation.webAccounts.wizard.manualFormatUnknown")}`,
        { dedupeKey: "web-accounts:manual-import:error" },
      );
    } finally {
      setSubmitting(false);
    }
  }

  return (
    <div className="grid gap-3">
      <div className="grid gap-1.5">
        <span className="text-label-caps uppercase text-outline">
          {t("conversation.webAccounts.wizard.siteLabel")}
        </span>
        <SimpleSelect
          ariaLabel={t("conversation.webAccounts.wizard.siteSelectAria")}
          disabled={submitting}
          onChange={(value) => setSiteId(value)}
          options={SITE_OPTIONS.map((option) => ({
            label: t(option.labelKey),
            value: option.value,
          }))}
          value={siteId}
        />
      </div>

      <textarea
        aria-label={t("conversation.webAccounts.wizard.manualPlaceholder")}
        className={cn(
          controlRecipe({ variant: "textarea" }),
          "min-h-32 w-full resize-y rounded-xl font-mono",
        )}
        disabled={submitting}
        onChange={(event) => {
          setInput(event.target.value);
          if (validationError) {
            setValidationError(null);
          }
        }}
        placeholder={t("conversation.webAccounts.wizard.manualPlaceholder")}
        value={input}
      />

      {validationError ? (
        <p className="text-body-sm text-status-remove" role="alert">
          {validationError}
        </p>
      ) : null}

      <Button
        className="h-10 justify-self-start"
        disabled={submitting || input.trim().length === 0}
        onClick={() => void handleSubmit()}
        type="button"
        variant="default"
      >
        {submitting ? (
          <Loader2 aria-hidden="true" className="size-4 animate-spin" />
        ) : (
          <ClipboardPaste aria-hidden="true" className="size-4" />
        )}
        <span>{t("conversation.webAccounts.wizard.manualSubmit")}</span>
      </Button>
    </div>
  );
}
