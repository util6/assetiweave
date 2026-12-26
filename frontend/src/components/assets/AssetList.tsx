import type { RefObject } from "react";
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
import {
  RenderActivityProvider,
  VirtualizedCollection,
  VIRTUALIZATION_MIN_ITEMS,
  renderingFlags,
  type VirtualizedCollectionHandle,
} from "../common/rendering";
import { Skeleton, SkeletonSurface } from "../foundation/skeleton";
import type { AssetViewMode } from "./AssetToolbar";
import { AssetGridView } from "./AssetGridView";
import { AssetRow } from "./AssetRow";

function AssetRowSkeleton() {
  return (
    <SkeletonSurface className="grid min-h-[116px] grid-cols-[minmax(0,1fr)_auto] items-center gap-4 px-5 py-4">
      <div className="grid gap-2">
        <Skeleton className="h-4 w-48 rounded-full" />
        <Skeleton className="h-3 w-3/4 rounded-full" />
        <Skeleton className="h-3 w-1/2 rounded-full" />
      </div>
      <div className="flex gap-1.5">
        <Skeleton className="size-8 rounded-xl" />
        <Skeleton className="size-8 rounded-xl" />
      </div>
    </SkeletonSurface>
  );
}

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
  scrollElementRef,
  showInvocationMetric = false,
  viewMode,
  virtualListRef,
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
  scrollElementRef?: RefObject<HTMLElement | null>;
  showInvocationMetric?: boolean;
  viewMode: AssetViewMode;
  virtualListRef?: RefObject<VirtualizedCollectionHandle | null>;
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
    const gridNode = (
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
    if (!scrollElementRef) {
      return gridNode;
    }
    return (
      <RenderActivityProvider scrollElementRef={scrollElementRef}>
        <div className="render-safe-scroll-content">{gridNode}</div>
      </RenderActivityProvider>
    );
  }

  const renderAssetRow = (asset: Asset) => {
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
  };

  if (scrollElementRef) {
    const virtualized =
      renderingFlags.conversationListVirtualization &&
      assets.length >= VIRTUALIZATION_MIN_ITEMS;
    return (
      <div
        aria-label={t("asset.list.aria")}
        className="asset-list-surface ui-list-surface"
      >
        <RenderActivityProvider scrollElementRef={scrollElementRef}>
          <div className="render-safe-scroll-content">
            <VirtualizedCollection
              className={virtualized ? undefined : "flex flex-col gap-2.5"}
              deferredRenderingEnabled={
                renderingFlags.deferredSkeletonRendering && virtualized
              }
              enabled={renderingFlags.conversationListVirtualization}
              estimateSize={124}
              fallback={() => <AssetRowSkeleton />}
              gap={10}
              getItemKey={(asset) => asset.id}
              items={assets}
              minItems={VIRTUALIZATION_MIN_ITEMS}
              ref={virtualListRef}
              renderItem={renderAssetRow}
              scrollElementRef={scrollElementRef}
              size="regular"
            />
          </div>
        </RenderActivityProvider>
      </div>
    );
  }

  return (
    <div
      className="asset-list-surface ui-list-surface"
      aria-label={t("asset.list.aria")}
    >
      {assets.map(renderAssetRow)}
    </div>
  );
}
