import clsx from "clsx";
import { FolderOpen, GitFork, Pencil, Trash2 } from "lucide-react";
import {
  sourceKindLabel,
  sourceOriginLabel,
  translateScanStatus,
} from "../../i18n/domain";
import { useI18n } from "../../i18n/I18nProvider";
import { useAppSettings } from "../../store/settings/useAppSettings";
import type {
  AppShortcut,
  Asset,
  AssetMountStatus,
  Source,
  TargetProfile,
} from "../../types";
import { getAssetMountSummaryState } from "../../utils/mountState";
import { isDirectMountBlockedSource } from "../../utils/mountPolicy";
import { abbreviateHomePath, displayAssetPath } from "../../utils/path";
import { isManagedSkillSource } from "../../utils/sourcePolicy";
import { kindBadgeClass } from "../../utils/styles";
import { MountStatePill } from "../assets/MountStatePill";
import { QuickMountButtons } from "../assets/QuickMountButtons";
import { SkillBackupBadge } from "../assets/SkillBackupBadge";
import { RenderSafeScrollSurface } from "../common/rendering/RenderSafeScrollSurface";
import {
  WorkbenchColumnHeader,
  WorkbenchDetailRow,
  WorkbenchRuleList,
} from "../common/WorkbenchColumnPrimitives";
import { ResizableColumns } from "../layout/ResizableColumns";
import { TruncatedText } from "../foundation/TruncatedText";
import { SourceBulkMountControls } from "./SourceBulkMountControls";

export function SourceColumnView({
  appShortcuts,
  assetsBySourceId,
  busy,
  mountStatusesByAssetId,
  onAssetReveal,
  onDelete,
  onDeleteAsset,
  onEdit,
  onEditAsset,
  onReveal,
  onSelectSource,
  onSetSourceMountProfile,
  onSplit,
  onToggleMount,
  profiles,
  selectedSource,
  sources,
}: {
  appShortcuts: AppShortcut[];
  assetsBySourceId: Map<string, Asset[]>;
  busy: boolean;
  mountStatusesByAssetId: Map<string, AssetMountStatus[]>;
  onAssetReveal: (path: string) => void;
  onDelete: (source: Source) => void;
  onDeleteAsset: (asset: Asset) => void;
  onEdit: (source: Source) => void;
  onEditAsset: (asset: Asset) => void;
  onReveal: (path: string) => void;
  onSelectSource: (sourceId: string) => void;
  onSetSourceMountProfile: (
    assetIds: string[],
    profileId: string,
    enabled: boolean,
  ) => void;
  onSplit?: (source: Source) => void;
  onToggleMount: (assetId: string, profileId: string) => void;
  profiles: TargetProfile[];
  selectedSource: Source;
  sources: Source[];
}) {
  const { t } = useI18n();
  const { settings } = useAppSettings();
  const selectedAssets = assetsBySourceId.get(selectedSource.id) ?? [];
  const mountBlockedReason = isDirectMountBlockedSource(selectedSource)
    ? t("mount.blocked")
    : undefined;
  const hasVisibleMountShortcuts = appShortcuts.some(
    (shortcut) => shortcut.enabled,
  );

  return (
    <ResizableColumns
      ariaLabel={t("layout.resizeColumns")}
      className="ui-workbench-surface h-full min-h-0 flex-1"
      columns={[
        { defaultWeight: 0.72 },
        { defaultWeight: 0.9, minWidthScale: 1.1 },
        { defaultWeight: 1.45, minWidthScale: 1.45 },
      ]}
      handleClassName="max-[1120px]:hidden"
      minimumWidth={settings.columnMinWidth}
      responsiveClassName="max-[1120px]:w-full max-[1120px]:grid-cols-[minmax(240px,0.8fr)_minmax(0,1.2fr)]"
      scrollBarLabel={t("layout.scrollColumns")}
      scrollLeftLabel={t("layout.scrollColumnsLeft")}
      scrollRightLabel={t("layout.scrollColumnsRight")}
      storageKey="assetiweave.sourceColumns.v2"
    >
      <section className="ui-workbench-column flex h-full min-h-0 flex-col">
        <WorkbenchColumnHeader
          title={t("source.column.sources")}
          meta={t("source.column.sourceCount", { count: sources.length })}
        />
        <RenderSafeScrollSurface
          className="min-h-0 flex-1 py-1"
          role="listbox"
          aria-label={t("source.column.sources")}
          tabIndex={0}
        >
          {sources.map((source) => {
            const sourceAssets = assetsBySourceId.get(source.id) ?? [];
            const active = source.id === selectedSource.id;
            return (
              <button
                aria-label={t("source.column.selectSource", {
                  name: source.name,
                })}
                aria-selected={active}
                className={clsx(
                  "ui-workbench-item flex min-h-[68px] w-[calc(100%-0.7rem)] items-start gap-3 px-3 py-3 text-left",
                  active ? "text-on-surface" : "text-on-surface-variant",
                )}
                data-selected={active}
                key={source.id}
                onClick={() => onSelectSource(source.id)}
                role="option"
                type="button"
              >
                <span
                  className={clsx(
                    "mt-1 size-2 shrink-0 rounded-full",
                    source.enabled ? "bg-status-create" : "bg-outline",
                  )}
                  aria-hidden="true"
                />
                <span className="min-w-0 flex-1">
                  <TruncatedText className="font-mono text-code-md font-semibold">
                    {source.name}
                  </TruncatedText>
                  <TruncatedText className="mt-1 font-mono text-body-sm text-outline">
                    {abbreviateHomePath(source.root_path)}
                  </TruncatedText>
                  <span className="mt-1 text-body-sm text-on-surface-variant">
                    {t("source.assetCount", { count: sourceAssets.length })}
                  </span>
                </span>
              </button>
            );
          })}
        </RenderSafeScrollSurface>
      </section>

      <section className="ui-workbench-column flex h-full min-h-0 flex-col">
        <WorkbenchColumnHeader
          actionIcon={<FolderOpen size={16} />}
          title={selectedSource.name}
          meta={t("source.assetCount", { count: selectedAssets.length })}
          actionLabel={t("source.action.reveal")}
          onAction={() => onReveal(selectedSource.root_path)}
        />
        <RenderSafeScrollSurface
          aria-label={selectedSource.name}
          className="min-h-0 flex-1"
          scrollRole="primary"
          tabIndex={0}
        >
          {selectedAssets.length === 0 ? (
            <div className="px-4 py-5 text-body-sm text-on-surface-variant">
              {t("source.emptySkills")}
            </div>
          ) : (
            selectedAssets.map((asset) => {
              const mountStatuses = mountStatusesByAssetId.get(asset.id) ?? [];
              return (
                <article
                  className="ui-workbench-item grid min-h-[88px] grid-cols-[minmax(0,1fr)_auto] items-center gap-3 px-4 py-3"
                  key={asset.id}
                >
                  <div className="min-w-0">
                    <div className="flex min-w-0 items-center gap-2">
                      <TruncatedText className="font-mono text-code-md font-semibold text-on-surface">
                        {asset.name}
                      </TruncatedText>
                      <span className={kindBadgeClass(asset.kind)}>
                        {t("assetKind.skill")}
                      </span>
                      <SkillBackupBadge asset={asset} />
                      <MountStatePill
                        compact
                        state={getAssetMountSummaryState(mountStatuses)}
                      />
                    </div>
                    <button
                      aria-label={t("asset.revealPath")}
                      className="mt-1 block max-w-full text-left font-mono text-body-sm text-on-surface-variant transition-colors hover:text-primary"
                      onClick={() => onAssetReveal(asset.stored_path)}
                      type="button"
                    >
                      <TruncatedText>{displayAssetPath(asset)}</TruncatedText>
                    </button>
                  </div>
                  <div className="inline-flex w-fit max-w-full shrink-0 flex-wrap items-center justify-end gap-2 rounded-xl border border-theme-control-border bg-theme-control/55 p-1.5 shadow-[inset_0_1px_0_rgb(var(--theme-inset-highlight)/0.38)]">
                    <QuickMountButtons
                      asset={asset}
                      mountBlockedReason={mountBlockedReason}
                      mountStatuses={mountStatuses}
                      profiles={profiles}
                      shortcuts={appShortcuts}
                      onToggle={(profileId) =>
                        onToggleMount(asset.id, profileId)
                      }
                    />
                    {hasVisibleMountShortcuts && (
                      <span
                        className="h-6 w-px bg-theme-control-border/80"
                        aria-hidden="true"
                      />
                    )}
                    <ColumnAssetIconButton
                      label={t("asset.edit")}
                      onClick={() => onEditAsset(asset)}
                    >
                      <Pencil size={16} />
                    </ColumnAssetIconButton>
                    <ColumnAssetIconButton
                      danger
                      label={t("asset.delete")}
                      onClick={() => onDeleteAsset(asset)}
                    >
                      <Trash2 size={16} />
                    </ColumnAssetIconButton>
                  </div>
                </article>
              );
            })
          )}
        </RenderSafeScrollSurface>
      </section>

      <section className="ui-workbench-column flex h-full min-h-0 flex-col max-[1120px]:col-span-2">
        <WorkbenchColumnHeader
          title={t("source.column.mountTargets")}
          meta={translateScanStatus(selectedSource.last_scan_status, t)}
        />
        <RenderSafeScrollSurface
          aria-label={t("source.column.mountTargets")}
          className="min-h-0 flex-1 p-4"
          tabIndex={0}
        >
          <div className="mb-4 flex flex-wrap items-center gap-2">
            <button
              className="inline-flex h-9 items-center justify-center gap-2 rounded-xl border border-theme-control-border bg-theme-control px-3 text-body-sm font-semibold text-on-surface-variant transition-[transform,background-color,border-color,box-shadow,color] duration-200 hover:bg-theme-control-hover hover:text-primary disabled:cursor-not-allowed disabled:opacity-50"
              disabled={busy}
              onClick={() => onEdit(selectedSource)}
              type="button"
            >
              <Pencil size={15} />
              {t("source.action.edit")}
            </button>
            {selectedSource.source_origin === "local_folder" && onSplit && (
              <button
                className="inline-flex h-9 items-center justify-center gap-2 rounded-xl border border-theme-control-border bg-theme-control px-3 text-body-sm font-semibold text-on-surface-variant transition-[transform,background-color,border-color,box-shadow,color] duration-200 hover:bg-theme-control-hover hover:text-primary disabled:cursor-not-allowed disabled:opacity-50"
                disabled={busy}
                onClick={() => onSplit(selectedSource)}
                title={t("source.action.split")}
                type="button"
              >
                <GitFork size={15} />
                {t("source.action.split")}
              </button>
            )}
            <button
              className="inline-flex h-9 items-center justify-center gap-2 rounded-xl border border-status-remove/45 bg-status-remove/10 px-3 text-body-sm font-semibold text-status-remove transition-[transform,background-color,border-color,box-shadow,color] duration-200 hover:bg-status-remove/15 disabled:cursor-not-allowed disabled:opacity-50"
              disabled={busy || isProtectedSource(selectedSource)}
              onClick={() => onDelete(selectedSource)}
              type="button"
              title={
                isProtectedSource(selectedSource)
                  ? t("source.delete.protected")
                  : t("source.action.delete")
              }
            >
              <Trash2 size={15} />
              {isProtectedSource(selectedSource)
                ? t("source.delete.protected")
                : t("source.action.delete")}
            </button>
          </div>
          <SourceBulkMountControls
            appShortcuts={appShortcuts}
            assets={selectedAssets}
            busy={busy}
            mountStatusesByAssetId={mountStatusesByAssetId}
            onSetSourceMountProfile={onSetSourceMountProfile}
            profiles={profiles}
            source={selectedSource}
            variant="panel"
          />

          <div className="ui-detail-surface mt-4 space-y-3 p-3">
            <WorkbenchDetailRow
              label={t("source.field.kind")}
              value={sourceKindLabel(selectedSource.kind, t)}
            />
            <WorkbenchDetailRow
              label={t("source.field.rootPath")}
              value={abbreviateHomePath(selectedSource.root_path)}
              mono
            />
            <WorkbenchDetailRow
              label={t("source.field.origin")}
              value={sourceOriginLabel(selectedSource.source_origin, t)}
            />
            <WorkbenchRuleList
              emptyLabel={t("source.rules.empty")}
              label={t("source.rules.include")}
              rules={selectedSource.include_globs}
            />
            <WorkbenchRuleList
              emptyLabel={t("source.rules.empty")}
              label={t("source.rules.exclude")}
              rules={selectedSource.exclude_globs}
            />
          </div>
        </RenderSafeScrollSurface>
      </section>
    </ResizableColumns>
  );
}

function ColumnAssetIconButton({
  children,
  danger = false,
  label,
  onClick,
}: {
  children: React.ReactNode;
  danger?: boolean;
  label: string;
  onClick: () => void;
}) {
  return (
    <button
      aria-label={label}
      className={clsx(
        "grid size-8 place-items-center rounded-xl text-theme-control-fg transition-[transform,background-color,border-color,box-shadow,color] duration-200 hover:bg-theme-control-hover hover:text-primary",
        danger && "hover:text-status-remove",
      )}
      onClick={onClick}
      title={label}
      type="button"
    >
      {children}
    </button>
  );
}

function isProtectedSource(source: Source) {
  return isManagedSkillSource(source);
}
