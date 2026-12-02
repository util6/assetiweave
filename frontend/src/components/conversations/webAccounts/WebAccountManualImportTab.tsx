import { useState } from "react";
import { ClipboardPaste, Loader2 } from "lucide-react";
import type { Translator } from "../../../i18n/I18nProvider";
import { importWebAccountFromManualInput } from "../../../services/accounts";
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
  const [error, setError] = useState<string | null>(null);
  const [formatHint, setFormatHint] = useState(false);

  async function handleSubmit() {
    const trimmed = input.trim();
    if (!trimmed) {
      return;
    }
    if (MASKED_CREDENTIAL_PATTERN.test(trimmed)) {
      setError(t("conversation.webAccounts.wizard.manualMasked"));
      setFormatHint(false);
      return;
    }
    setSubmitting(true);
    setError(null);
    setFormatHint(false);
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
      setError(
        formatErrorMessage(
          cause,
          t("conversation.webAccounts.common.actionFailed"),
        ),
      );
      setFormatHint(true);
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
          if (error) {
            setError(null);
            setFormatHint(false);
          }
        }}
        placeholder={t("conversation.webAccounts.wizard.manualPlaceholder")}
        value={input}
      />

      {error ? (
        <div
          className="grid gap-1 rounded-xl border border-status-remove/30 bg-status-remove/10 px-3 py-2"
          role="alert"
        >
          <span className="text-body-sm text-status-remove">{error}</span>
          {formatHint ? (
            <span className="text-caption text-on-surface-variant">
              {t("conversation.webAccounts.wizard.manualFormatUnknown")}
            </span>
          ) : null}
        </div>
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
