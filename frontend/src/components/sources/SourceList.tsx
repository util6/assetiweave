import { useMemo } from "react";
import { useSkillsUiStore } from "../../store/ui/skillsUiStore";
import type {
  AppShortcut,
  Asset,
  AssetMountStatus,
  Source,
  TargetProfile,
} from "../../types";
import { groupMountStatusesByAssetId } from "../../utils/mountState";
import { groupSourceDisplayAssets } from "../../utils/sourceAssets";
import { SourceColumnView } from "./SourceColumnView";
import { SourceRow } from "./SourceRow";
import { useI18n } from "../../i18n/I18nProvider";

export function SourceList({
  appShortcuts,
  assetMountStatuses,
  assets,
  busy,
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
  onToggleMount,
  profiles,
  sources,
  viewMode,
}: {
  appShortcuts: AppShortcut[];
  assetMountStatuses: AssetMountStatus[];
  assets: Asset[];
  busy: boolean;
  expandedAssetIds: Set<string>;
  onDelete: (source: Source) => void;
  onDeleteAsset: (asset: Asset) => void;
  onEdit: (source: Source) => void;
  onEditAsset: (asset: Asset) => void;
  onAssetReveal: (path: string) => void;
  onRehydrate?: (source: Source) => void;
  onReveal: (path: string) => void;
  onSetSourceMountProfile: (
    assetIds: string[],
    profileId: string,
    enabled: boolean,
  ) => void;
  onSplit?: (source: Source) => void;
  onToggleAsset: (assetId: string) => void;
  onToggleMount: (assetId: string, profileId: string) => void;
  profiles: TargetProfile[];
  sources: Source[];
  viewMode: "list" | "columns";
}) {
  const { t } = useI18n();
  const expandedSourceIdList = useSkillsUiStore(
    (state) => state.sources.expandedSourceIds,
  );
  const selectedSourceId = useSkillsUiStore(
    (state) => state.sources.selectedSourceId,
  );
  const updateSources = useSkillsUiStore((state) => state.updateSources);
  const expandedSourceIds = useMemo(
    () => new Set(expandedSourceIdList),
    [expandedSourceIdList],
  );
  const setSelectedSourceId = (id: string | null) =>
    updateSources((slice) => ({ ...slice, selectedSourceId: id }));
  const mountStatusesByAssetId =
    groupMountStatusesByAssetId(assetMountStatuses);
  const assetsBySourceId = useMemo(
    () => groupSourceDisplayAssets(assets, sources),
    [assets, sources],
  );

  function toggleSourceExpanded(sourceId: string) {
    updateSources((slice) => ({
      ...slice,
      expandedSourceIds: slice.expandedSourceIds.includes(sourceId)
        ? slice.expandedSourceIds.filter((id) => id !== sourceId)
        : [...slice.expandedSourceIds, sourceId],
    }));
  }

  if (sources.length === 0) {
    return (
      <div className="ui-empty-surface px-4 py-10 text-center text-body-md text-on-surface-variant">
        {t("source.empty")}
      </div>
    );
  }

  if (viewMode === "columns") {
    const selectedSource =
      sources.find((source) => source.id === selectedSourceId) ?? sources[0]!;

    return (
      <SourceColumnView
        appShortcuts={appShortcuts}
        assetsBySourceId={assetsBySourceId}
        busy={busy}
        mountStatusesByAssetId={mountStatusesByAssetId}
        onAssetReveal={onAssetReveal}
        onDelete={onDelete}
        onDeleteAsset={onDeleteAsset}
        onEdit={onEdit}
        onEditAsset={onEditAsset}
        onReveal={onReveal}
        onSelectSource={setSelectedSourceId}
        onSetSourceMountProfile={onSetSourceMountProfile}
        onSplit={onSplit}
        onToggleMount={onToggleMount}
        profiles={profiles}
        selectedSource={selectedSource}
        sources={sources}
      />
    );
  }

  return (
    <div className="ui-list-surface" aria-label={t("source.page.title")}>
      {sources.map((source) => (
        <SourceRow
          appShortcuts={appShortcuts}
          assets={assetsBySourceId.get(source.id) ?? []}
          mountStatusesByAssetId={mountStatusesByAssetId}
          busy={busy}
          expanded={expandedSourceIds.has(source.id)}
          expandedAssetIds={expandedAssetIds}
          key={source.id}
          onDelete={() => onDelete(source)}
          onDeleteAsset={onDeleteAsset}
          onEdit={() => onEdit(source)}
          onEditAsset={onEditAsset}
          onAssetReveal={onAssetReveal}
          onRehydrate={onRehydrate ? () => onRehydrate(source) : undefined}
          onReveal={() => onReveal(source.root_path)}
          onSetSourceMountProfile={onSetSourceMountProfile}
          onSplit={onSplit ? () => onSplit(source) : undefined}
          onToggleAsset={onToggleAsset}
          onToggleExpanded={() => toggleSourceExpanded(source.id)}
          onToggleMount={onToggleMount}
          profiles={profiles}
          source={source}
        />
      ))}
    </div>
  );
}
