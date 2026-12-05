import clsx from "clsx";
import {
  CircleAlert,
  Download,
  ExternalLink,
  GitBranch,
  Info,
  PowerOff,
  ShieldCheck,
  Trash2,
  WifiOff,
  Wrench,
} from "lucide-react";
import { useI18n } from "../../i18n/I18nProvider";
import type { ConversationAdapterPackageCatalogEntry } from "../../services/conversations";
import { Badge } from "../foundation/Badge";
import { TruncatedText } from "../foundation/TruncatedText";
import { Button } from "../ui/button";
import { Switch } from "../ui/switch";
import {
  actionLabelKey,
  deriveScriptUpdateView,
  formatCatalogCacheTime,
  manifestDisplayPathForEntry,
  packageActionForEntry,
  packageLifecycleAction,
  statusBadgeTone,
  statusLabelKey,
  updateStateBadgeTone,
  updateStateLabelKey,
} from "./conversationScriptResourceModel";

export function ConversationScriptResourceRow({
  changeDisabled,
  disabled,
  enabled,
  entry,
  onInstall,
  onInspect,
  onLifecycle,
  onToggleEnabled,
  togglingEnabled = false,
}: {
  changeDisabled: boolean;
  disabled: boolean;
  /** Effective enablement from SQLite `plugin_enablements`; absent for uninstalled items. */
  enabled?: boolean;
  entry: ConversationAdapterPackageCatalogEntry;
  onInstall: () => void;
  onInspect: () => void;
  onLifecycle: () => void;
  onToggleEnabled?: (enabled: boolean) => void;
  togglingEnabled?: boolean;
}) {
  const { t } = useI18n();
  const manifestDisplayPath = manifestDisplayPathForEntry(entry);
  const packageAction = packageActionForEntry(entry);
  const lifecycleAction = packageLifecycleAction(entry);
  const updateView = deriveScriptUpdateView(entry);
  const cacheTime = formatCatalogCacheTime(updateView.cachedAt);
  // 「已最新」是四态新增的信息；「可更新」在遗留状态本身已是 update_available 时
  // 由那一枚胶囊表达，不重复叠徽章。「开发领先 / 离线」带版本与缓存时间，
  // 用整句说明比挤进胶囊更可读。
  const showUpdateStateBadge =
    entry.installed &&
    (updateView.state === "upToDate" ||
      (updateView.state === "updateAvailable" &&
        entry.status !== "update_available"));
  const primaryActionLabel =
    packageAction === "update" && updateView.latestVersion
      ? t("conversation.scriptMarket.updateToVersion", {
          version: updateView.latestVersion,
        })
      : packageAction
        ? t(actionLabelKey(packageAction))
        : null;

  return (
    <article className="grid grid-cols-[minmax(0,1fr)_auto] items-center gap-3 rounded-xl border border-theme-card-border bg-theme-card px-3 py-2 max-[640px]:grid-cols-1">
      <div className="min-w-0">
        <div className="flex min-w-0 flex-wrap items-center gap-2">
          <TruncatedText
            as="h4"
            className="min-w-0 text-body-sm font-semibold text-on-surface"
          >
            {entry.item.name}
          </TruncatedText>
          <Badge tone={statusBadgeTone(entry.status)}>
            {t(statusLabelKey(entry.status))}
          </Badge>
          {showUpdateStateBadge ? (
            <Badge tone={updateStateBadgeTone(updateView.state)}>
              {t(
                updateStateLabelKey(updateView.state, updateView.installSource),
              )}
            </Badge>
          ) : null}
        </div>
        {entry.item.description ? (
          <TruncatedText
            as="p"
            className="mt-1 text-body-sm text-on-surface-variant"
            lines={2}
          >
            {entry.item.description}
          </TruncatedText>
        ) : null}
        <div className="mt-2 flex min-w-0 flex-wrap items-center gap-x-3 gap-y-1 text-body-xs text-on-surface-variant">
          <span>{entry.item.provider ?? entry.item.id}</span>
          <span>{entry.item.version}</span>
          {manifestDisplayPath ? (
            <TruncatedText className="max-w-sm">
              {manifestDisplayPath}
            </TruncatedText>
          ) : null}
          {entry.item.repository_url ? (
            <a
              className="inline-flex items-center gap-1 text-primary hover:underline"
              href={entry.item.repository_url}
              rel="noreferrer"
              target="_blank"
            >
              <ExternalLink size={12} />
              {t("conversation.scriptMarket.repository")}
            </a>
          ) : null}
        </div>
        {entry.installed && updateView.state === "aheadOfRemote" ? (
          <div className="mt-2 flex items-start gap-2 rounded-xl border border-status-create/30 bg-status-create/10 px-2 py-1.5 text-body-xs text-status-create">
            <GitBranch className="mt-0.5 shrink-0" size={13} />
            <span className="min-w-0 break-words">
              {t("conversation.scriptMarket.updateState.aheadOfRemoteDetail", {
                local: updateView.localVersion ?? entry.item.version,
                remote: updateView.remoteVersion ?? entry.item.version,
              })}
            </span>
          </div>
        ) : null}
        {entry.installed && updateView.state === "offline" ? (
          <div className="mt-2 flex items-start gap-2 rounded-xl border border-theme-card-border bg-theme-control/40 px-2 py-1.5 text-body-xs text-on-surface-variant">
            <WifiOff className="mt-0.5 shrink-0" size={13} />
            <div className="min-w-0">
              <p className="break-words">
                {cacheTime
                  ? t("conversation.scriptMarket.updateState.offlineDetail", {
                      cachedAt: cacheTime,
                    })
                  : t(
                      "conversation.scriptMarket.updateState.offlineCachedAtUnknown",
                    )}
              </p>
              <p className="mt-0.5">
                {t("conversation.scriptMarket.updateState.offlineBrowseHint")}
              </p>
            </div>
          </div>
        ) : null}
        {entry.error_message ? (
          <div className="mt-2 flex items-start gap-2 rounded-xl border border-status-remove/30 bg-status-remove/10 px-2 py-1.5 text-body-xs text-status-remove">
            <CircleAlert className="mt-0.5 shrink-0" size={13} />
            <span className="min-w-0 break-words">{entry.error_message}</span>
          </div>
        ) : null}
      </div>
      <div className="flex flex-wrap items-center justify-end gap-2">
        {entry.installed && onToggleEnabled ? (
          <div className="flex items-center gap-2">
            <Badge tone={enabled ? "create" : "neutral"}>
              {t(
                enabled
                  ? "conversation.scriptMarket.adapterEnabled"
                  : "conversation.scriptMarket.adapterDisabled",
              )}
            </Badge>
            <Switch
              aria-label={t("conversation.scriptMarket.adapterToggleAria", {
                name: entry.item.name,
              })}
              checked={Boolean(enabled)}
              disabled={disabled || changeDisabled || togglingEnabled}
              onCheckedChange={(next) => onToggleEnabled(next)}
            />
          </div>
        ) : null}
        <Button
          aria-label={t("conversation.scriptMarket.details")}
          className="inline-flex h-9 items-center gap-2 px-3 text-body-sm"
          disabled={disabled}
          onClick={onInspect}
          type="button"
          variant="outline"
        >
          <Info size={15} />
          {t("conversation.scriptMarket.details")}
        </Button>
        {lifecycleAction ? (
          <Button
            className="inline-flex h-9 items-center gap-2 px-3 text-body-sm"
            disabled={changeDisabled}
            onClick={onLifecycle}
            type="button"
            variant="outline"
          >
            <PowerOff size={15} />
            {t(actionLabelKey(lifecycleAction))}
          </Button>
        ) : null}
        {entry.installed_package?.origin === "managed_release" ? (
          <Button
            className="inline-flex h-9 items-center gap-2 px-3 text-body-sm"
            disabled={disabled}
            onClick={onInspect}
            type="button"
            variant="outline"
          >
            <Trash2 size={15} />
            {t("conversation.scriptMarket.manageVersions")}
          </Button>
        ) : null}
        {packageAction ? (
          <Button
            className="inline-flex h-9 items-center gap-2 px-3 text-body-sm"
            disabled={changeDisabled}
            onClick={onInstall}
            type="button"
          >
            <PackageActionIcon action={packageAction} />
            {primaryActionLabel}
          </Button>
        ) : null}
      </div>
    </article>
  );
}

export function PackageActionIcon({
  action,
  size = 15,
}: {
  action: "install" | "update" | "repair";
  size?: number;
}) {
  if (action === "repair") {
    return <Wrench size={size} />;
  }
  if (action === "update") {
    return <ShieldCheck size={size} />;
  }
  return <Download size={size} />;
}

export function DetailField({
  label,
  value,
  wide = false,
}: {
  label: string;
  value: string;
  wide?: boolean;
}) {
  return (
    <div className={clsx("min-w-0", wide && "sm:col-span-2")}>
      <p className="text-body-xs font-medium text-on-surface-variant">
        {label}
      </p>
      <p className="mt-0.5 break-all font-mono text-body-xs text-on-surface">
        {value}
      </p>
    </div>
  );
}
