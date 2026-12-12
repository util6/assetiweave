import { useEffect, useState } from "react";
import {
  Check,
  Copy,
  FolderOpen,
  KeyRound,
  Laptop,
  Loader2,
  Pencil,
  PlugZap,
  RefreshCw,
  Unlink,
} from "lucide-react";
import type { Translator } from "../../../i18n/I18nProvider";
import { cn } from "../../../lib/utils";
import {
  DEFAULT_LOCAL_WEB_BRIDGE_PORT,
  generateLocalWebBridgePairingCode,
  revokeWebCompanionInstance,
  setLocalWebBridgePort,
} from "../../../services/accounts";
import { notify } from "../../../store/notifications/notificationStore";
import { panelRecipe } from "../../../theme/recipes";
import type {
  WebBridgePairingCodeView,
  WebBridgeStatusView,
  WebCompanionInstanceView,
} from "../../../types/accounts";
import { formatErrorMessage } from "../../../utils/error";
import { abbreviateHomePath } from "../../../utils/path";
import { Badge } from "../../foundation/Badge";
import { TruncatedText } from "../../foundation/TruncatedText";
import { Button } from "../../ui/button";
import { Input } from "../../ui/input";
import {
  companionInstanceLabel,
  formatAccountTimestamp,
  formatCountdownSeconds,
} from "./webAccountPresentation";

export interface WebCompanionBridgeSectionProps {
  status: WebBridgeStatusView | null;
  statusLoading?: boolean;
  instances: WebCompanionInstanceView[];
  instancesLoading?: boolean;
  onRefresh: () => Promise<void> | void;
  t: Translator;
}

async function copyToClipboard(text: string): Promise<boolean> {
  if (typeof navigator === "undefined" || !navigator.clipboard?.writeText) {
    return false;
  }
  await navigator.clipboard.writeText(text);
  return true;
}

export function WebCompanionBridgeSection({
  status,
  statusLoading = false,
  instances,
  instancesLoading = false,
  onRefresh,
  t,
}: WebCompanionBridgeSectionProps) {
  const currentPort = status?.port || DEFAULT_LOCAL_WEB_BRIDGE_PORT;
  const [editingPort, setEditingPort] = useState(false);
  const [portDraft, setPortDraft] = useState(String(currentPort));
  const [savingPort, setSavingPort] = useState(false);
  const [portError, setPortError] = useState<string | null>(null);

  const [pairingCode, setPairingCode] =
    useState<WebBridgePairingCodeView | null>(null);
  const [remainingSeconds, setRemainingSeconds] = useState(0);
  const [generatingCode, setGeneratingCode] = useState(false);
  const [copiedTarget, setCopiedTarget] = useState<"code" | "dir" | null>(null);
  const [revokingId, setRevokingId] = useState<string | null>(null);

  useEffect(() => {
    if (!editingPort) {
      setPortDraft(String(currentPort));
      setPortError(null);
    }
  }, [currentPort, editingPort]);

  useEffect(() => {
    if (!pairingCode || remainingSeconds <= 0) {
      return;
    }
    const timer = window.setInterval(() => {
      setRemainingSeconds((prev) => (prev <= 1 ? 0 : prev - 1));
    }, 1000);
    return () => window.clearInterval(timer);
  }, [pairingCode, remainingSeconds]);

  const fallbackError = t("conversation.webAccounts.common.actionFailed");
  const hasPortConflict = Boolean(status && !status.running && status.diagnostic);
  const statusTone = status?.running
    ? "create"
    : hasPortConflict
      ? "remove"
      : "neutral";
  const statusLabel = status?.running
    ? t("conversation.webAccounts.companion.listening")
    : hasPortConflict
      ? t("conversation.webAccounts.companion.portConflict")
      : t("conversation.webAccounts.companion.stopped");

  async function handleSavePort() {
    const parsed = Number(portDraft.trim());
    if (!Number.isInteger(parsed) || parsed < 1024 || parsed > 65535) {
      setPortError(t("conversation.webAccounts.companion.portInvalid"));
      return;
    }
    setSavingPort(true);
    setPortError(null);
    try {
      await setLocalWebBridgePort(parsed);
      setEditingPort(false);
      notify.success(
        t("conversation.webAccounts.companion.portUpdated", { port: parsed }),
      );
      await onRefresh();
    } catch (error) {
      notify.error(formatErrorMessage(error, fallbackError));
    } finally {
      setSavingPort(false);
    }
  }

  async function handleGenerateCode() {
    setGeneratingCode(true);
    try {
      const issued = await generateLocalWebBridgePairingCode();
      setPairingCode(issued);
      setRemainingSeconds(issued.expires_in_seconds);
      setCopiedTarget(null);
      await onRefresh();
    } catch (error) {
      notify.error(formatErrorMessage(error, fallbackError));
    } finally {
      setGeneratingCode(false);
    }
  }

  async function handleCopyCode() {
    if (!pairingCode || remainingSeconds <= 0) {
      return;
    }
    try {
      await copyToClipboard(pairingCode.code);
      setCopiedTarget("code");
      notify.success(t("conversation.webAccounts.companion.codeCopied"));
    } catch (error) {
      notify.error(formatErrorMessage(error, fallbackError));
    }
  }

  async function handleCopyExtensionDir() {
    const dir = status?.extension_dir?.trim();
    if (!dir) {
      return;
    }
    try {
      await copyToClipboard(dir);
      setCopiedTarget("dir");
      notify.success(t("conversation.webAccounts.companion.extensionDirCopied"));
    } catch (error) {
      notify.error(formatErrorMessage(error, fallbackError));
    }
  }

  async function handleRevoke(instance: WebCompanionInstanceView) {
    setRevokingId(instance.instance_id);
    try {
      await revokeWebCompanionInstance(instance.instance_id);
      notify.success(
        t("conversation.webAccounts.companion.revokeSuccess", {
          name: companionInstanceLabel(instance),
        }),
      );
      await onRefresh();
    } catch (error) {
      notify.error(formatErrorMessage(error, fallbackError));
    } finally {
      setRevokingId(null);
    }
  }

  const extensionDir = status?.extension_dir?.trim() || null;

  return (
    <section
      aria-label={t("conversation.webAccounts.companion.sectionTitle")}
      className="grid gap-3"
      data-testid="web-companion-bridge-section"
    >
      <div
        className={cn(
          panelRecipe({ variant: "muted", padding: "md" }),
          "grid gap-3",
        )}
      >
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex min-w-0 flex-wrap items-center gap-2">
            <PlugZap aria-hidden="true" className="size-4 shrink-0 text-primary" />
            <h3 className="text-title-sm font-semibold text-on-surface">
              {t("conversation.webAccounts.companion.sectionTitle")}
            </h3>
            <Badge className="px-2.5 py-0.5 normal-case" tone={statusTone}>
              {statusLabel}
            </Badge>
            <Badge className="px-2.5 py-0.5 normal-case" tone="neutral">
              {`127.0.0.1:${currentPort}`}
            </Badge>
            {status ? (
              <Badge className="px-2.5 py-0.5 normal-case" tone="neutral">
                {t("conversation.webAccounts.companion.onlineCount", {
                  count: status.online_instance_count,
                })}
              </Badge>
            ) : null}
          </div>

          <div className="flex flex-wrap items-center gap-2">
            {!editingPort ? (
              <Button
                className="h-9"
                disabled={statusLoading}
                onClick={() => {
                  setPortDraft(String(currentPort));
                  setPortError(null);
                  setEditingPort(true);
                }}
                type="button"
                variant="outline"
              >
                <Pencil aria-hidden="true" className="size-4" />
                <span>{t("conversation.webAccounts.companion.editPort")}</span>
              </Button>
            ) : null}
            <Button
              aria-label={t("conversation.webAccounts.common.refresh")}
              className="h-9"
              disabled={statusLoading}
              onClick={() => void onRefresh()}
              type="button"
              variant="outline"
            >
              <RefreshCw
                aria-hidden="true"
                className={cn("size-4", statusLoading && "animate-spin")}
              />
              <span>{t("conversation.webAccounts.common.refresh")}</span>
            </Button>
          </div>
        </div>

        {status?.diagnostic ? (
          <TruncatedText
            as="p"
            className="rounded-xl border border-status-remove/30 bg-status-remove/10 px-3 py-2 text-body-sm text-status-remove"
            focusable={false}
            lines={2}
          >
            {status.diagnostic}
          </TruncatedText>
        ) : null}

        {editingPort ? (
          <div className="grid gap-2 rounded-xl border border-theme-control-border/70 bg-theme-control/45 p-3">
            <div className="flex flex-wrap items-center gap-2">
              <label
                className="text-body-sm font-medium text-on-surface-variant"
                htmlFor="web-bridge-port-input"
              >
                {t("conversation.webAccounts.companion.portLabel")}
              </label>
              <Input
                aria-label={t("conversation.webAccounts.companion.portLabel")}
                className="h-10 w-32 font-mono"
                id="web-bridge-port-input"
                inputMode="numeric"
                onChange={(event) => setPortDraft(event.target.value)}
                value={portDraft}
              />
              <Button
                className="h-10"
                disabled={savingPort}
                onClick={() => void handleSavePort()}
                type="button"
                variant="default"
              >
                {savingPort ? (
                  <Loader2 aria-hidden="true" className="size-4 animate-spin" />
                ) : null}
                <span>{t("conversation.webAccounts.companion.savePort")}</span>
              </Button>
              <Button
                className="h-10"
                disabled={savingPort}
                onClick={() => setEditingPort(false)}
                type="button"
                variant="outline"
              >
                {t("conversation.webAccounts.companion.cancelPort")}
              </Button>
            </div>
            {portError ? (
              <p className="text-body-sm text-status-remove">{portError}</p>
            ) : null}
          </div>
        ) : null}

        <div className="grid gap-3 rounded-xl border border-theme-card-border/75 bg-theme-card/55 p-3">
          <div className="flex flex-wrap items-start justify-between gap-3">
            <div className="grid min-w-0 flex-1 gap-1">
              <span className="text-body-sm font-semibold text-on-surface">
                {t("conversation.webAccounts.companion.addTitle")}
              </span>
              <p className="text-body-sm text-on-surface-variant">
                {t("conversation.webAccounts.companion.addHint")}
              </p>
            </div>
            <Button
              className="h-10 shrink-0"
              disabled={generatingCode}
              onClick={() => void handleGenerateCode()}
              type="button"
              variant="default"
            >
              {generatingCode ? (
                <Loader2 aria-hidden="true" className="size-4 animate-spin" />
              ) : (
                <KeyRound aria-hidden="true" className="size-4" />
              )}
              <span>
                {pairingCode
                  ? t("conversation.webAccounts.companion.regenerateCode")
                  : t("conversation.webAccounts.companion.generateCode")}
              </span>
            </Button>
          </div>

          {pairingCode ? (
            <div
              className="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-theme-control-border/75 bg-theme-control/60 px-3 py-2.5"
              data-testid="web-companion-pairing-code-box"
            >
              <div className="flex flex-wrap items-center gap-3">
                <span className="font-mono text-title-md font-semibold tracking-widest text-on-surface">
                  {pairingCode.code}
                </span>
                {remainingSeconds > 0 ? (
                  <Badge className="px-2.5 py-0.5 normal-case" tone="primary">
                    {t("conversation.webAccounts.companion.codeCountdown", {
                      time: formatCountdownSeconds(remainingSeconds),
                    })}
                  </Badge>
                ) : (
                  <Badge className="px-2.5 py-0.5 normal-case" tone="conflict">
                    {t("conversation.webAccounts.companion.codeExpired")}
                  </Badge>
                )}
              </div>
              <Button
                className="h-9"
                disabled={remainingSeconds <= 0}
                onClick={() => void handleCopyCode()}
                type="button"
                variant="outline"
              >
                {copiedTarget === "code" ? (
                  <Check aria-hidden="true" className="size-4 text-status-create" />
                ) : (
                  <Copy aria-hidden="true" className="size-4" />
                )}
                <span>{t("conversation.webAccounts.companion.copyCode")}</span>
              </Button>
            </div>
          ) : null}

          <div className="flex flex-wrap items-center justify-between gap-2 rounded-xl border border-theme-control-border/60 bg-theme-control/35 px-3 py-2">
            <div className="flex min-w-0 flex-1 items-center gap-2 text-body-sm text-on-surface-variant">
              <FolderOpen aria-hidden="true" className="size-4 shrink-0" />
              {extensionDir ? (
                <TruncatedText className="min-w-0 flex-1 font-mono text-caption" focusable={false}>
                  {abbreviateHomePath(extensionDir)}
                </TruncatedText>
              ) : (
                <span>
                  {t("conversation.webAccounts.companion.extensionDirMissing")}
                </span>
              )}
            </div>
            {extensionDir ? (
              <Button
                aria-label={t(
                  "conversation.webAccounts.companion.copyExtensionDir",
                )}
                className="h-9 shrink-0"
                onClick={() => void handleCopyExtensionDir()}
                type="button"
                variant="outline"
              >
                {copiedTarget === "dir" ? (
                  <Check aria-hidden="true" className="size-4 text-status-create" />
                ) : (
                  <Copy aria-hidden="true" className="size-4" />
                )}
                <span>
                  {t("conversation.webAccounts.companion.copyExtensionDir")}
                </span>
              </Button>
            ) : null}
          </div>
        </div>

        <div className="grid gap-2">
          <div className="flex items-center justify-between gap-2">
            <span className="text-body-sm font-semibold text-on-surface">
              {t("conversation.webAccounts.companion.instancesTitle")}
            </span>
            <Badge className="px-2 py-0.5 normal-case" tone="neutral">
              {t("conversation.webAccounts.companion.pairedCount", {
                count: instances.length,
              })}
            </Badge>
          </div>

          {!instancesLoading && instances.length === 0 ? (
            <p className="rounded-xl border border-dashed border-theme-card-border/80 px-3 py-3 text-body-sm text-on-surface-variant">
              {t("conversation.webAccounts.companion.instancesEmpty")}
            </p>
          ) : (
            <div className="grid gap-2">
              {instances.map((instance) => {
                const instanceName = companionInstanceLabel(instance);
                const lastSeen = formatAccountTimestamp(instance.last_seen_at);
                const revoking = revokingId === instance.instance_id;
                return (
                  <div
                    className="flex flex-wrap items-center justify-between gap-2 rounded-xl border border-theme-control-border/65 bg-theme-card/65 px-3 py-2"
                    data-instance-id={instance.instance_id}
                    data-testid="web-companion-instance-row"
                    key={instance.instance_id}
                  >
                    <div className="flex min-w-0 flex-1 flex-wrap items-center gap-2">
                      <Laptop
                        aria-hidden="true"
                        className="size-4 shrink-0 text-on-surface-variant"
                      />
                      <TruncatedText
                        className="max-w-[16rem] text-body-sm font-medium text-on-surface"
                        focusable={false}
                      >
                        {instanceName}
                      </TruncatedText>
                      <Badge
                        className="px-2 py-0.5 normal-case"
                        tone={instance.online ? "create" : "neutral"}
                      >
                        {instance.online
                          ? t("conversation.webAccounts.companion.instanceOnline")
                          : t("conversation.webAccounts.companion.instanceOffline")}
                      </Badge>
                      <Badge className="px-2 py-0.5 normal-case" tone="neutral">
                        {t("conversation.webAccounts.companion.instanceVersion", {
                          version: instance.extension_version,
                        })}
                      </Badge>
                      {lastSeen ? (
                        <span className="text-caption text-on-surface-variant">
                          {t(
                            "conversation.webAccounts.companion.instanceLastSeen",
                            { time: lastSeen },
                          )}
                        </span>
                      ) : null}
                    </div>
                    <Button
                      aria-label={`${t("conversation.webAccounts.companion.revokeInstance")} ${instanceName}`}
                      className="h-9 shrink-0"
                      disabled={revoking}
                      onClick={() => void handleRevoke(instance)}
                      type="button"
                      variant="outline"
                    >
                      {revoking ? (
                        <Loader2
                          aria-hidden="true"
                          className="size-4 animate-spin"
                        />
                      ) : (
                        <Unlink aria-hidden="true" className="size-4" />
                      )}
                      <span>
                        {t("conversation.webAccounts.companion.revokeInstance")}
                      </span>
                    </Button>
                  </div>
                );
              })}
            </div>
          )}
        </div>
      </div>
    </section>
  );
}
