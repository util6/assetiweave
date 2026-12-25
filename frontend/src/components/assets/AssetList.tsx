import { useI18n } from "../../i18n/I18nProvider";
import type {
  AppShortcut,
  Asset,
  AssetMountStatus,
  Source,
  TargetProfile,
} from "../../types";
import type { SkillInvocationCountEntry } from "../../types/skillInvocations";
import { groupMountStatusesByAssetId } from "../../utils/mountState";
import { resolveAssetInvocationDisplay } from "../../utils/skillInvocationStats";
import type { AssetViewMode } from "./AssetToolbar";
import { AssetGridView } from "./AssetGridView";
import { AssetRow } from "./AssetRow";

export function AssetList({
  assets,
  assetMountStatuses,
  sources,
  profiles,
  appShortcuts,
  expandedIds,
  invocationStatsBySkillId,
  invocationStatsError = false,
  invocationStatsLoading = false,
  showInvocationMetric = false,
  viewMode,
  onOpenSkillInvocations,
  onToggleAsset,
  onToggleMount,
  onRevealPath,
  onEditAsset,
  onDeleteAsset,
}: {
  assets: Asset[];
  assetMountStatuses: AssetMountStatus[];
  sources: Source[];
  profiles: TargetProfile[];
  appShortcuts: AppShortcut[];
  expandedIds: Set<string>;
  invocationStatsBySkillId?: Readonly<Record<string, SkillInvocationCountEntry>>;
  invocationStatsError?: boolean;
  invocationStatsLoading?: boolean;
  showInvocationMetric?: boolean;
  viewMode: AssetViewMode;
  onOpenSkillInvocations?: (skillId: string) => void;
  onToggleAsset: (assetId: string) => void;
  onToggleMount: (assetId: string, profileId: string) => void;
  onRevealPath: (path: string) => void;
  onEditAsset: (asset: Asset) => void;
  onDeleteAsset: (asset: Asset) => void;
}) {
  const { t } = useI18n();
  const sourceById = new Map(sources.map((source) => [source.id, source]));
  const mountStatusesByAssetId =
    groupMountStatusesByAssetId(assetMountStatuses);

  if (viewMode === "grid") {
    return (
      <AssetGridView
        appShortcuts={appShortcuts}
        assets={assets}
        invocationStatsBySkillId={invocationStatsBySkillId}
        invocationStatsError={invocationStatsError}
        invocationStatsLoading={invocationStatsLoading}
        mountStatusesByAssetId={mountStatusesByAssetId}
        onOpenSkillInvocations={onOpenSkillInvocations}
        onRevealPath={onRevealPath}
        onDeleteAsset={onDeleteAsset}
        onEditAsset={onEditAsset}
        onToggleMount={onToggleMount}
        profiles={profiles}
        showInvocationMetric={showInvocationMetric}
        sourceById={sourceById}
      />
    );
  }

  return (
    <div
      className="asset-list-surface ui-list-surface"
      aria-label={t("asset.list.aria")}
    >
      {assets.map((asset) => {
        const mountStatuses = mountStatusesByAssetId.get(asset.id) ?? [];
        const resolved = resolveAssetInvocationDisplay(
          asset,
          invocationStatsBySkillId,
        );

        return (
          <AssetRow
            appShortcuts={appShortcuts}
            asset={asset}
            expanded={expandedIds.has(asset.id)}
            invocationStats={resolved.stats}
            invocationStatsError={invocationStatsError}
            invocationStatsLoading={invocationStatsLoading}
            invocationTargetSkillId={resolved.targetSkillId}
            invocationTracked={resolved.tracked}
            key={asset.id}
            onOpenSkillInvocations={onOpenSkillInvocations}
            onRevealPath={onRevealPath}
            onDelete={() => onDeleteAsset(asset)}
            onEdit={() => onEditAsset(asset)}
            onToggleExpanded={() => onToggleAsset(asset.id)}
            onToggleMount={(profileId) => onToggleMount(asset.id, profileId)}
            profiles={profiles}
            showInvocationMetric={showInvocationMetric}
            source={sourceById.get(asset.source_id)}
            mountStatuses={mountStatuses}
          />
        );
      })}
    </div>
  );
}
