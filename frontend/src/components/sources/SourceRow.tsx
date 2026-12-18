import clsx from "clsx";
import {
  ChevronDown,
  ChevronRight,
  FolderOpen,
  GitBranch,
  GitFork,
  Pencil,
  RotateCcw,
  Trash2,
} from "lucide-react";
import { AssetRow } from "../assets/AssetRow";
import {
  gitSyncStatusLabel,
  sourceKindLabel,
  sourceOriginLabel,
  translateScanStatus,
} from "../../i18n/domain";
import { useI18n } from "../../i18n/I18nProvider";
import type {
  AppShortcut,
  Asset,
  AssetMountStatus,
  Source,
  TargetProfile,
} from "../../types";
import { abbreviateHomePath } from "../../utils/path";
import { isManagedSkillSource } from "../../utils/sourcePolicy";
import { TruncatedText } from "../foundation/TruncatedText";
import { SourceBulkMountControls } from "./SourceBulkMountControls";

export function SourceRow({
  appShortcuts,
  assets,
  mountStatusesByAssetId,
  busy,
  expanded,
  expandedAssetIds,
  onDelete,
  onDeleteAsset,
  onEdit,
  onEditAsset,
  onAssetReveal,
  onRehydrate,
  onReveal,
  onSetSourceMountProfile,
  onSplit,
  onToggleAsset,
  onToggleExpanded,
  onToggleMount,
  profiles,
  source,
}: {
  appShortcuts: AppShortcut[];
  assets: Asset[];
  mountStatusesByAssetId: Map<string, AssetMountStatus[]>;
  busy: boolean;
  expanded: boolean;
  expandedAssetIds: Set<string>;
  onDelete: () => void;
  onDeleteAsset: (asset: Asset) => void;
  onEdit: () => void;
  onEditAsset: (asset: Asset) => void;
  onAssetReveal: (path: string) => void;
  onRehydrate?: () => void;
  onReveal: () => void;
  onSetSourceMountProfile: (
    assetIds: string[],
    profileId: string,
    enabled: boolean,
  ) => void;
  onSplit?: () => void;
  onToggleAsset: (assetId: string) => void;
  onToggleExpanded: () => void;
  onToggleMount: (assetId: string, profileId: string) => void;
  profiles: TargetProfile[];
  source: Source;
}) {
  const { t } = useI18n();
  const statusTone = source.last_scan_status?.startsWith("error:")
    ? "conflict"
    : source.last_scan_status?.startsWith("ok:")
      ? "create"
      : "idle";
  const showGitMeta =
    source.source_origin === "git_repo" ||
    Boolean(source.git_remote_url) ||
    Boolean(source.git_branch) ||
    Boolean(source.git_sync_status);
  const showUnmanagedArchiveHint =
    source.kind === "import" ||
    source.source_origin === "app_local" ||
    source.source_origin === "app_target";

  return (
    <article
      className={clsx("ui-list-row group", expanded && "source-expanded")}
      data-expanded={expanded}
    >
      <div className="grid min-h-20 grid-cols-[minmax(0,1fr)_auto] items-center gap-4 px-4 py-3.5 transition-colors hover:bg-theme-card-header/55">
        <div className="min-w-0">
          <div className="flex min-w-0 items-center gap-2">
            <span
              className={clsx(
                "size-2 rounded-full",
                source.enabled
                  ? "bg-status-create shadow-[0_0_12px_rgb(var(--color-status-create)/0.45)]"
                  : "bg-outline",
              )}
              aria-hidden="true"
            />
            <TruncatedText
              as="h3"
              className="font-mono text-code-md text-on-surface"
            >
              {source.name}
            </TruncatedText>
            <span className="rounded-full border border-theme-control-border/65 bg-theme-control/65 px-2.5 py-1 text-label-caps uppercase text-on-surface-variant">
              {sourceKindLabel(source.kind, t)}
            </span>
            <span
              className={clsx(
                "rounded-full border px-2.5 py-1 text-label-caps uppercase",
                source.source_origin === "app_target" ||
                  source.source_origin === "app_local"
                  ? "border-status-conflict/30 bg-status-conflict/10 text-status-conflict"
                  : "border-theme-control-border bg-theme-control text-on-surface-variant",
              )}
            >
              {sourceOriginLabel(source.source_origin, t)}
            </span>
            <span
              className={clsx(
                "rounded-full border border-transparent px-2.5 py-1 text-label-caps uppercase",
                statusTone === "create" &&
                  "bg-status-create/15 text-status-create",
                statusTone === "conflict" &&
                  "bg-status-conflict/15 text-status-conflict",
                statusTone === "idle" && "bg-theme-control-hover text-outline",
              )}
              title={translateScanStatus(source.last_scan_status, t)}
            >
              {t("source.assetCount", { count: assets.length })}
            </span>
            {showUnmanagedArchiveHint && (
              <span className="rounded-full border border-status-update/30 bg-status-update/10 px-2.5 py-1 text-label-caps text-status-update">
                {t("source.unmanagedArchiveHint")}
              </span>
            )}
          </div>

          {showGitMeta && (
            <div className="mt-2 flex min-w-0 flex-wrap items-center gap-2 text-body-sm">
              {source.git_remote_url && (
                <TruncatedText className="max-w-md font-mono text-code-sm text-on-surface-variant">
                  {source.git_remote_url}
                </TruncatedText>
              )}
              {source.git_branch && (
                <span className="inline-flex items-center gap-1 rounded-full border border-theme-control-border/70 bg-theme-control px-2.5 py-0.5 font-mono text-label-caps text-on-surface-variant">
                  <GitBranch size={12} />
                  <span>{source.git_branch}</span>
                </span>
              )}
              {source.git_sync_status && (
                <span
                  className={clsx(
                    "rounded-full border px-2.5 py-0.5 text-label-caps uppercase",
                    gitSyncStatusBadgeClass(source.git_sync_status),
                  )}
                >
                  {gitSyncStatusLabel(source.git_sync_status, t)}
                </span>
              )}
              {source.git_sync_status === "missing_local" && onRehydrate && (
                <button
                  className="inline-flex items-center gap-1.5 rounded-xl border border-status-conflict/40 bg-status-conflict/10 px-2.5 py-1 text-label-sm font-semibold text-status-conflict transition-[background-color,border-color,color] duration-200 hover:bg-status-conflict/20 disabled:cursor-not-allowed disabled:opacity-45"
                  disabled={busy}
                  onClick={onRehydrate}
                  type="button"
                >
                  <RotateCcw size={13} />
                  <span>{t("source.action.rehydrate")}</span>
                </button>
              )}
            </div>
          )}

          <button
            aria-label={t("source.action.reveal")}
            className="mt-2 block max-w-full text-left font-mono text-body-sm text-on-surface-variant transition-colors hover:text-primary"
            onClick={onReveal}
            type="button"
          >
            <TruncatedText>
              {abbreviateHomePath(source.root_path)}
            </TruncatedText>
          </button>
        </div>

        <div className="flex items-start gap-3 max-[1180px]:flex-col max-[1180px]:items-end">
          <SourceBulkMountControls
            appShortcuts={appShortcuts}
            assets={assets}
            busy={busy}
            mountStatusesByAssetId={mountStatusesByAssetId}
            onSetSourceMountProfile={onSetSourceMountProfile}
            profiles={profiles}
            source={source}
          />
          <div className="flex items-start gap-1.5">
            <SourceIconButton
              disabled={busy}
              label={t("source.action.edit")}
              onClick={onEdit}
            >
              <Pencil size={16} />
            </SourceIconButton>
            <SourceIconButton
              label={t("source.action.reveal")}
              onClick={onReveal}
            >
              <FolderOpen size={16} />
            </SourceIconButton>
            {source.source_origin === "local_folder" && onSplit && (
              <SourceIconButton
                disabled={busy}
                label={t("source.action.split")}
                onClick={onSplit}
              >
                <GitFork size={16} />
              </SourceIconButton>
            )}
            <SourceIconButton
              disabled={busy || isProtectedSource(source)}
              label={
                isProtectedSource(source)
                  ? t("source.delete.protected")
                  : t("source.action.delete")
              }
              onClick={onDelete}
              danger
            >
              <Trash2 size={16} />
            </SourceIconButton>
            <SourceIconButton
              label={t(
                expanded ? "source.action.collapse" : "source.action.expand",
              )}
              onClick={onToggleExpanded}
            >
              {expanded ? (
                <ChevronDown size={17} />
              ) : (
                <ChevronRight size={17} />
              )}
            </SourceIconButton>
          </div>
        </div>
      </div>

      {expanded && (
        <div className="ui-list-row-detail py-2 pl-4 pr-3">
          <div className="pl-3">
            {assets.length === 0 ? (
              <div className="px-4 py-4 text-body-sm text-on-surface-variant">
                {t("source.emptySkills")}
              </div>
            ) : (
              <div className="ui-list-surface !gap-2 !p-2">
                {assets.map((asset) => {
                  const mountStatuses =
                    mountStatusesByAssetId.get(asset.id) ?? [];
                  return (
                    <AssetRow
                      appShortcuts={appShortcuts}
                      asset={asset}
                      expanded={expandedAssetIds.has(asset.id)}
                      key={asset.id}
                      onDelete={() => onDeleteAsset(asset)}
                      onEdit={() => onEditAsset(asset)}
                      onRevealPath={onAssetReveal}
                      onToggleExpanded={() => onToggleAsset(asset.id)}
                      onToggleMount={(profileId) =>
                        onToggleMount(asset.id, profileId)
                      }
                      profiles={profiles}
                      source={source}
                      mountStatuses={mountStatuses}
                    />
                  );
                })}
              </div>
            )}
          </div>
        </div>
      )}
    </article>
  );
}

function isProtectedSource(source: Source) {
  return isManagedSkillSource(source);
}

function gitSyncStatusBadgeClass(
  status: NonNullable<Source["git_sync_status"]>,
) {
  if (status === "clean") {
    return "border-status-create/30 bg-status-create/10 text-status-create";
  }
  if (status === "ahead" || status === "behind") {
    return "border-status-update/30 bg-status-update/10 text-status-update";
  }
  return "border-status-conflict/35 bg-status-conflict/10 text-status-conflict";
}

function SourceIconButton({
  children,
  danger = false,
  disabled = false,
  label,
  onClick,
}: {
  children: React.ReactNode;
  danger?: boolean;
  disabled?: boolean;
  label: string;
  onClick: () => void;
}) {
  return (
    <button
      aria-label={label}
      className={clsx(
        "grid size-8 place-items-center rounded-xl text-on-surface-variant transition-[transform,background-color,border-color,box-shadow,color] duration-200 hover:bg-theme-control-hover hover:text-primary disabled:cursor-not-allowed disabled:opacity-45",
        danger && "hover:text-status-remove",
      )}
      disabled={disabled}
      onClick={onClick}
      title={label}
      type="button"
    >
      {children}
    </button>
  );
}
