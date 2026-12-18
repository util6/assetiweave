import clsx from "clsx";
import { Pencil, Trash2 } from "lucide-react";
import {
  assetKindLabel,
  skillInvocationModeLabel,
} from "../../i18n/domain";
import { useI18n } from "../../i18n/I18nProvider";
import type {
  AppShortcut,
  Asset,
  AssetMountStatus,
  Source,
  TargetProfile,
} from "../../types";
import { getAssetMountSummaryState } from "../../utils/mountState";
import { isDirectMountBlockedSource } from "../../utils/mountPolicy";
import { displayAssetPath } from "../../utils/path";
import { assetSourceHref, assetSourceLabel } from "../../utils/assetSource";
import { kindBadgeClass } from "../../utils/styles";
import { AssetMountPanel } from "./AssetMountPanel";
import { InlineMeta } from "./InlineMeta";
import { MountStatePill } from "./MountStatePill";
import { QuickMountButtons } from "./QuickMountButtons";
import { SkillBackupBadge } from "./SkillBackupBadge";
import { TruncatedText } from "../foundation/TruncatedText";

export function AssetRow({
  asset,
  source,
  mountStatuses,
  profiles,
  appShortcuts,
  expanded,
  onToggleExpanded,
  onToggleMount,
  onRevealPath,
  onEdit,
  onDelete,
}: {
  asset: Asset;
  source?: Source;
  mountStatuses: AssetMountStatus[];
  profiles: TargetProfile[];
  appShortcuts: AppShortcut[];
  expanded: boolean;
  onToggleExpanded: () => void;
  onToggleMount: (profileId: string) => void;
  onRevealPath: (path: string) => void;
  onEdit?: () => void;
  onDelete?: () => void;
}) {
  const { t } = useI18n();
  const mountBlockedReason = isDirectMountBlockedSource(source)
    ? t("mount.blocked")
    : undefined;
  const mountSummaryState = getAssetMountSummaryState(mountStatuses);
  const hasVisibleMountShortcuts = appShortcuts.some(
    (shortcut) => shortcut.enabled,
  );
  const sourceHref = assetSourceHref(asset);
  const invocationMode =
    asset.invocation_mode && asset.invocation_mode !== "auto"
      ? asset.invocation_mode
      : null;
  const budgetExceeded = Boolean(
    asset.metadata &&
      (asset.metadata.exceeds_line_budget ||
        asset.metadata.exceeds_byte_budget ||
        asset.metadata.exceeds_preload_budget),
  );
  const hasScripts = Boolean(asset.metadata?.has_scripts);
  const hasReferences = Boolean(asset.metadata?.has_references);

  return (
    <article
      className={clsx(
        "ui-list-row group cursor-pointer",
        expanded && "asset-expanded",
      )}
      data-asset-id={asset.id}
      data-expanded={expanded}
      onClick={onToggleExpanded}
    >
      <div className="grid min-h-[116px] grid-cols-[minmax(0,1fr)_auto] items-start gap-5 px-5 py-4 max-[980px]:grid-cols-1 max-[980px]:gap-3">
        <div className="min-w-0">
          <div className="flex min-w-0 flex-wrap items-center gap-2">
            <TruncatedText className="max-w-full font-mono text-[14px] font-semibold leading-5 text-on-surface">
              {asset.name}
            </TruncatedText>
            <span
              className={clsx(
                "rounded-full border px-2.5 py-1 text-label-caps uppercase shadow-[inset_0_1px_0_rgb(var(--theme-inset-highlight)/0.14)]",
                kindBadgeClass(asset.kind),
              )}
            >
              {assetKindLabel(asset.kind, t)}
            </span>
            <SkillBackupBadge asset={asset} />
            <MountStatePill state={mountSummaryState} />
            <span className="rounded-full border border-theme-control-border/65 bg-theme-control-hover/55 px-2.5 py-1 text-[10px] font-bold text-on-surface-variant">
              {t("asset.origin.local")}
            </span>
            {invocationMode && (
              <span className="rounded-full border border-status-update/30 bg-status-update/10 px-2.5 py-1 text-[10px] font-bold uppercase text-status-update">
                {skillInvocationModeLabel(invocationMode, t)}
              </span>
            )}
            {budgetExceeded && (
              <span
                aria-label={
                  asset.metadata
                    ? `${asset.metadata.entry_lines}L / ${asset.metadata.entry_bytes}B`
                    : t("asset.metadata.budgetExceeded")
                }
                className="rounded-full border border-status-conflict/35 bg-status-conflict/10 px-2.5 py-1 text-[10px] font-bold uppercase text-status-conflict"
              >
                {t("asset.metadata.budgetExceeded")}
              </span>
            )}
            {hasScripts && (
              <span className="rounded-full border border-theme-control-border/65 bg-theme-control/80 px-2.5 py-1 font-mono text-[10px] font-semibold text-on-surface-variant">
                {t("asset.metadata.hasScripts")}
              </span>
            )}
            {hasReferences && (
              <span className="rounded-full border border-theme-control-border/65 bg-theme-control/80 px-2.5 py-1 font-mono text-[10px] font-semibold text-on-surface-variant">
                {t("asset.metadata.hasReferences")}
              </span>
            )}
          </div>
          <button
            aria-label={t("asset.revealPath")}
            className="mt-2 block max-w-full text-left"
            onClick={(event) => {
              event.stopPropagation();
              onRevealPath(asset.stored_path);
            }}
            type="button"
          >
            <TruncatedText
              className={clsx(
                "font-mono text-body-sm transition-colors group-hover:text-primary hover:text-primary",
                expanded ? "text-primary" : "text-on-surface-variant/80",
              )}
            >
              {displayAssetPath(asset)}
            </TruncatedText>
          </button>
          <div className="mt-3 flex min-w-0 items-start gap-5 max-[980px]:flex-col max-[980px]:gap-2">
            <InlineMeta
              label={t("asset.description")}
              value={asset.description ?? t("asset.noDescription")}
            />
            <InlineMeta
              href={sourceHref}
              label={t("asset.source")}
              value={assetSourceLabel(asset, source)}
              mono
            />
          </div>
        </div>
        <div
          className="inline-flex w-fit max-w-full shrink-0 flex-wrap items-center justify-end gap-2 rounded-2xl border border-theme-control-border/65 bg-theme-control p-1.5 shadow-[var(--theme-shadow-control-inset)] max-[980px]:justify-start"
          onClick={(event) => event.stopPropagation()}
        >
          <QuickMountButtons
            asset={asset}
            mountBlockedReason={mountBlockedReason}
            mountStatuses={mountStatuses}
            profiles={profiles}
            shortcuts={appShortcuts}
            onToggle={onToggleMount}
          />
          {hasVisibleMountShortcuts && (onEdit || onDelete) && (
            <span
              className="h-6 w-px bg-theme-control-border/80"
              aria-hidden="true"
            />
          )}
          {onEdit && (
            <button
              className="grid size-8 place-items-center rounded-xl text-theme-control-fg transition-[transform,background-color,border-color,box-shadow,color] duration-200 hover:bg-theme-control-hover hover:text-primary"
              aria-label={t("asset.edit")}
              onClick={onEdit}
              type="button"
            >
              <Pencil size={17} />
            </button>
          )}
          {onDelete && (
            <button
              className="grid size-8 place-items-center rounded-xl text-theme-control-fg transition-[transform,background-color,border-color,box-shadow,color] duration-200 hover:bg-theme-control-hover hover:text-status-remove"
              aria-label={t("asset.delete")}
              onClick={onDelete}
              type="button"
            >
              <Trash2 size={17} />
            </button>
          )}
        </div>
      </div>

      {expanded && (
        <AssetMountPanel
          appShortcuts={appShortcuts}
          asset={asset}
          mountBlockedReason={mountBlockedReason}
          mountStatuses={mountStatuses}
          profiles={profiles}
          onToggle={onToggleMount}
        />
      )}
    </article>
  );
}
