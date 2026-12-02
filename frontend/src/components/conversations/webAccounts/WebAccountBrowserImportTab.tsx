import { useCallback, useEffect, useRef, useState } from "react";
import { Download, Loader2, RefreshCw } from "lucide-react";
import type { Translator } from "../../../i18n/I18nProvider";
import type { TranslationKey } from "../../../i18n/messages";
import {
  importWebAccountFromBrowserProfile,
  listSystemBrowserProfiles,
} from "../../../services/accounts";
import type {
  SystemBrowserProfileView,
  WebAccountBrowserImportResult,
  WebAccountImportItemStatus,
} from "../../../types/accounts";
import { Badge } from "../../foundation/Badge";
import { TruncatedText } from "../../foundation/TruncatedText";
import { cn } from "../../../lib/utils";
import { formatErrorMessage } from "../../../utils/error";
import { Button } from "../../ui/button";
import {
  browserEngineLabelKey,
  siteLabelKey,
  WEB_ACCOUNT_SITES,
} from "./webAccountPresentation";

export interface WebAccountBrowserImportTabProps {
  onCompleted: () => void | Promise<void>;
  onNotifyError: (message: string) => void;
  t: Translator;
}

const ITEM_STATUS_TONE: Record<
  WebAccountImportItemStatus,
  "create" | "update" | "remove"
> = {
  created: "create",
  merged: "update",
  failed: "remove",
};

const ITEM_STATUS_KEY: Record<WebAccountImportItemStatus, TranslationKey> = {
  created: "conversation.webAccounts.wizard.item.created",
  merged: "conversation.webAccounts.wizard.item.merged",
  failed: "conversation.webAccounts.wizard.item.failed",
};

/** 浏览器数据读取被系统拒绝时的错误特征（EPERM / permission denied 等）。 */
const PERMISSION_ERROR_PATTERN = /permission|denied|not permitted|EPERM/i;

function profileKey(profile: SystemBrowserProfileView): string {
  return `${profile.browser_engine}:${profile.profile_id}`;
}

export function WebAccountBrowserImportTab({
  onCompleted,
  onNotifyError,
  t,
}: WebAccountBrowserImportTabProps) {
  const [profiles, setProfiles] = useState<SystemBrowserProfileView[]>([]);
  const [loading, setLoading] = useState(false);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [selectedKey, setSelectedKey] = useState<string | null>(null);
  const [selectedSites, setSelectedSites] = useState<string[]>([
    ...WEB_ACCOUNT_SITES,
  ]);
  const [importing, setImporting] = useState(false);
  const [formError, setFormError] = useState<string | null>(null);
  const [importError, setImportError] = useState<string | null>(null);
  const [result, setResult] = useState<WebAccountBrowserImportResult | null>(
    null,
  );

  const enumerate = useCallback(async () => {
    setLoading(true);
    setLoadError(null);
    try {
      const next = await listSystemBrowserProfiles();
      setProfiles(next);
      setSelectedKey((current) => {
        if (current && next.some((item) => profileKey(item) === current)) {
          return current;
        }
        return next.length > 0 ? profileKey(next[0]) : null;
      });
    } catch (cause) {
      setLoadError(
        formatErrorMessage(cause, t("conversation.webAccounts.common.actionFailed")),
      );
    } finally {
      setLoading(false);
    }
  }, [t]);

  /**
   * 仅在首次进入该 Tab 时静默枚举一次；再次进入不重复调用。
   * 用 ref 固定首次渲染的 `enumerate`，避免把一次性副作用写成依赖豁免。
   */
  const initialEnumerateRef = useRef(enumerate);
  initialEnumerateRef.current = enumerate;
  useEffect(() => {
    void initialEnumerateRef.current();
  }, []);

  const selectedProfile =
    profiles.find((profile) => profileKey(profile) === selectedKey) ?? null;

  function toggleSite(siteId: string) {
    setFormError(null);
    setSelectedSites((current) =>
      current.includes(siteId)
        ? current.filter((item) => item !== siteId)
        : [...current, siteId],
    );
  }

  async function runImport(siteIds: string[]) {
    if (!selectedProfile) {
      setFormError(
        t("conversation.webAccounts.wizard.profileRequired"),
      );
      return;
    }
    if (siteIds.length === 0) {
      setFormError(
        t("conversation.webAccounts.wizard.importSiteRequired"),
      );
      return;
    }
    setImporting(true);
    setFormError(null);
    setImportError(null);
    try {
      const next = await importWebAccountFromBrowserProfile({
        browser_engine: selectedProfile.browser_engine,
        profile_id: selectedProfile.profile_id,
        site_ids: siteIds,
        keep_alive_enabled: false,
      });
      setResult(next);
      if (next.created_count + next.merged_count > 0) {
        await onCompleted();
      }
    } catch (cause) {
      // 保留脱敏后的原始错误，同时按特征提示系统授权被拒的处置方式。
      const message = formatErrorMessage(
        cause,
        t("conversation.webAccounts.common.actionFailed"),
      );
      setImportError(message);
      onNotifyError(message);
    } finally {
      setImporting(false);
    }
  }

  const failedSiteIds = result
    ? result.items
        .filter((item) => item.status === "failed")
        .map((item) => item.site_id)
    : [];

  return (
    <div className="grid gap-3">
      <div className="flex items-center justify-between gap-2">
        <span className="flex items-center gap-2 text-body-sm text-on-surface-variant">
          {t("conversation.webAccounts.wizard.profileLabel")}
          {loading ? (
            <span className="flex items-center gap-1.5 text-caption text-outline">
              <Loader2 aria-hidden="true" className="size-3.5 animate-spin" />
              {t("conversation.webAccounts.wizard.enumerating")}
            </span>
          ) : null}
        </span>
        <Button
          className="h-9"
          disabled={loading || importing}
          onClick={() => void enumerate()}
          type="button"
          variant="outline"
        >
          <RefreshCw aria-hidden="true" className="size-4" />
          <span>{t("conversation.webAccounts.common.refresh")}</span>
        </Button>
      </div>

      {loadError ? (
        <p
          className="rounded-xl border border-status-remove/30 bg-status-remove/10 px-3 py-2 text-body-sm text-status-remove"
          role="alert"
        >
          {loadError}
        </p>
      ) : null}

      {!loading && !loadError && profiles.length === 0 ? (
        <p className="rounded-xl border border-theme-card-border bg-theme-card/55 px-3 py-2 text-body-sm text-on-surface-variant">
          {t("conversation.webAccounts.wizard.profileEmpty")}
        </p>
      ) : null}

      <div className="grid gap-2">
        {profiles.map((profile) => {
          const key = profileKey(profile);
          const isSelected = key === selectedKey;
          const label =
            profile.profile_name?.trim() || profile.profile_id;
          return (
            <Button
              aria-label={t("conversation.webAccounts.wizard.profileSelectAria", {
                name: label,
              })}
              aria-pressed={isSelected}
              className={cn(
                "h-auto min-h-11 w-full justify-start gap-2 rounded-xl border px-3 py-2 text-left",
                isSelected
                  ? "border-primary/55 bg-primary/10 text-on-surface"
                  : "border-theme-control-border/70 bg-theme-control/55 text-on-surface-variant",
              )}
              key={key}
              onClick={() => {
                setFormError(null);
                setSelectedKey(key);
              }}
              type="button"
              variant="ghost"
            >
              <Badge className="px-2 py-0.5 normal-case" tone="neutral">
                {t(browserEngineLabelKey(profile.browser_engine))}
              </Badge>
              <span className="grid min-w-0 flex-1 gap-0.5">
                <TruncatedText
                  as="span"
                  className="text-body-sm font-medium"
                  focusable={false}
                >
                  {label}
                </TruncatedText>
                {profile.account_email ? (
                  <TruncatedText
                    as="span"
                    className="text-caption text-on-surface-variant"
                    focusable={false}
                  >
                    {profile.account_email}
                  </TruncatedText>
                ) : null}
              </span>
              {profile.is_default_browser ? (
                <Badge className="px-2 py-0.5 normal-case" tone="primary">
                  {t("conversation.webAccounts.wizard.profileDefault")}
                </Badge>
              ) : null}
              {profile.is_last_used ? (
                <Badge className="px-2 py-0.5 normal-case" tone="update">
                  {t("conversation.webAccounts.wizard.profileLastUsed")}
                </Badge>
              ) : null}
            </Button>
          );
        })}
      </div>

      <div className="grid gap-1.5">
        <span className="text-label-caps uppercase text-outline">
          {t("conversation.webAccounts.wizard.importSites")}
        </span>
        <div className="flex flex-wrap gap-1.5">
          {WEB_ACCOUNT_SITES.map((siteId) => {
            const active = selectedSites.includes(siteId);
            return (
              <Button
                aria-pressed={active}
                className={cn(
                  "h-8 rounded-full border px-3",
                  active
                    ? "border-primary/50 bg-primary/15 text-primary"
                    : "border-theme-control-border/70 bg-theme-control/55 text-on-surface-variant",
                )}
                key={siteId}
                onClick={() => toggleSite(siteId)}
                size="sm"
                type="button"
                variant="ghost"
              >
                {t(siteLabelKey(siteId))}
              </Button>
            );
          })}
        </div>
      </div>

      {formError ? (
        <p className="text-body-sm text-status-remove" role="alert">
          {formError}
        </p>
      ) : null}

      <Button
        className="h-10 justify-self-start"
        disabled={importing}
        onClick={() => void runImport(selectedSites)}
        type="button"
        variant="default"
      >
        {importing ? (
          <Loader2 aria-hidden="true" className="size-4 animate-spin" />
        ) : (
          <Download aria-hidden="true" className="size-4" />
        )}
        <span>
          {importing
            ? t("conversation.webAccounts.wizard.importRunning")
            : t("conversation.webAccounts.wizard.importSubmit")}
        </span>
      </Button>

      <p className="text-caption text-on-surface-variant">
        {t("conversation.webAccounts.wizard.importAuthorizationHint")}
      </p>

      {importError ? (
        <div
          className="grid gap-1 rounded-xl border border-status-remove/30 bg-status-remove/10 px-3 py-2 text-body-sm text-status-remove"
          role="alert"
        >
          <span>{importError}</span>
          {PERMISSION_ERROR_PATTERN.test(importError) ? (
            <span>{t("conversation.webAccounts.wizard.result.permissionDenied")}</span>
          ) : null}
        </div>
      ) : null}

      {result ? (
        <div className="grid gap-2 rounded-xl border border-theme-card-border bg-theme-card/55 p-3">
          <span className="text-body-sm font-semibold text-on-surface">
            {t("conversation.webAccounts.wizard.result.title")}
          </span>
          <div className="flex flex-wrap gap-1.5">
            <Badge tone="create">
              {t("conversation.webAccounts.wizard.result.created", {
                count: result.created_count,
              })}
            </Badge>
            <Badge tone="update">
              {t("conversation.webAccounts.wizard.result.merged", {
                count: result.merged_count,
              })}
            </Badge>
            <Badge tone="remove">
              {t("conversation.webAccounts.wizard.result.failed", {
                count: result.failed_count,
              })}
            </Badge>
          </div>
          <div className="grid gap-1.5">
            {result.items.map((item) => (
              <div
                className="grid gap-0.5 rounded-xl bg-theme-control/45 px-2.5 py-2"
                key={`${item.site_id}:${item.status}`}
              >
                <span className="flex items-center gap-2">
                  <Badge
                    className="px-2 py-0.5 normal-case"
                    tone={ITEM_STATUS_TONE[item.status]}
                  >
                    {t(ITEM_STATUS_KEY[item.status])}
                  </Badge>
                  <span className="text-body-sm text-on-surface">
                    {t(siteLabelKey(item.site_id))}
                  </span>
                </span>
                {item.error_message ? (
                  <TruncatedText
                    as="span"
                    className="text-caption text-status-remove"
                    focusable={false}
                    lines={2}
                  >
                    {item.error_message}
                  </TruncatedText>
                ) : null}
                {item.recovery_hint ? (
                  <TruncatedText
                    as="span"
                    className="text-caption text-on-surface-variant"
                    focusable={false}
                    lines={2}
                  >
                    {item.recovery_hint}
                  </TruncatedText>
                ) : null}
              </div>
            ))}
          </div>
          {result.failed_count > 0 ? (
            <div className="flex flex-wrap items-center gap-2">
              <span className="text-body-sm text-status-conflict">
                {t("conversation.webAccounts.wizard.result.partial")}
              </span>
              <Button
                className="h-9"
                disabled={importing}
                onClick={() => void runImport(failedSiteIds)}
                type="button"
                variant="outline"
              >
                {t("conversation.webAccounts.wizard.importRetryFailed")}
              </Button>
            </div>
          ) : null}
        </div>
      ) : null}
    </div>
  );
}
