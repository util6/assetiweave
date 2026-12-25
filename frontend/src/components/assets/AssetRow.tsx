import clsx from "clsx";
import { Pencil, Trash2 } from "lucide-react";
import { assetKindLabel, skillInvocationModeLabel } from "../../i18n/domain";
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
import type { SkillInvocationCountEntry } from "../../types/skillInvocations";
import { AssetInvocationMetric } from "./AssetInvocationMetric";
import { AssetMountPanel } from "./AssetMountPanel";
import { InlineMeta } from "./InlineMeta";
import { MountStatePill } from "./MountStatePill";
import { QuickMountButtons } from "./QuickMountButtons";
import { SkillBackupBadge } from "./SkillBackupBadge";
import { Badge } from "../foundation/Badge";
import { TruncatedText } from "../foundation/TruncatedText";

export function AssetRow({
  asset,
  source,
  mountStatuses,
  profiles,
  appShortcuts,
  expanded,
  invocationStats,
  invocationStatsError = false,
  invocationStatsLoading = false,
  invocationTargetSkillId,
  invocationTracked = true,
  showInvocationMetric = false,
  onOpenSkillInvocations,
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
  invocationStats?: SkillInvocationCountEntry;
  invocationStatsError?: boolean;
  invocationStatsLoading?: boolean;
  invocationTargetSkillId?: string;
  invocationTracked?: boolean;
  showInvocationMetric?: boolean;
  onOpenSkillInvocations?: (skillId: string) => void;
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
  const renderInvocationMetric =
    showInvocationMetric && asset.kind === "skill";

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
      <div
        className={clsx(
          "grid min-h-[116px] items-center gap-4 px-5 py-4 max-[980px]:grid-cols-1 max-[980px]:items-start max-[980px]:gap-3",
          renderInvocationMetric
            ? "grid-cols-[minmax(0,1fr)_auto_auto]"
            : "grid-cols-[minmax(0,1fr)_auto]",
        )}
      >
        <div className="min-w-0">
          <div className="flex min-w-0 flex-wrap items-center gap-2">
            <TruncatedText className="max-w-full font-mono text-[14px] font-semibold leading-5 text-on-surface">
              {asset.name}
            </TruncatedText>
            <span className={kindBadgeClass(asset.kind)}>
              {assetKindLabel(asset.kind, t)}
            </span>
            <SkillBackupBadge asset={asset} />
            <MountStatePill state={mountSummaryState} />
            <Badge tone="neutral">{t("asset.origin.local")}</Badge>
            {invocationMode && (
              <Badge tone="update">
                {skillInvocationModeLabel(invocationMode, t)}
              </Badge>
            )}
            {budgetExceeded && (
              <Badge
                aria-label={
                  asset.metadata
                    ? `${asset.metadata.entry_lines}L / ${asset.metadata.entry_bytes}B`
                    : t("asset.metadata.budgetExceeded")
                }
                tone="conflict"
              >
                {t("asset.metadata.budgetExceeded")}
              </Badge>
            )}
            {hasScripts && (
              <Badge className="font-mono" tone="neutral">
                {t("asset.metadata.hasScripts")}
              </Badge>
            )}
            {hasReferences && (
              <Badge className="font-mono" tone="neutral">
                {t("asset.metadata.hasReferences")}
              </Badge>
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
        {renderInvocationMetric ? (
          <AssetInvocationMetric
            assetId={invocationTargetSkillId ?? asset.id}
            assetName={asset.name}
            error={invocationStatsError}
            loading={invocationStatsLoading}
            onOpenSkillInvocations={onOpenSkillInvocations}
            stats={invocationStats}
            tracked={invocationTracked}
          />
        ) : null}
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
