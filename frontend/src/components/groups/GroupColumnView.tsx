import clsx from "clsx";
import { Layers3, Pencil, Trash2 } from "lucide-react";
import { assetKindLabel } from "../../i18n/domain";
import { useI18n, type Translator } from "../../i18n/I18nProvider";
import { useAppSettings } from "../../store/settings/useAppSettings";
import type {
  AppShortcut,
  Asset,
  AssetGroupDetail,
  AssetMountStatus,
  Source,
  TargetProfile,
} from "../../types";
import { isDirectMountBlockedSource } from "../../utils/mountPolicy";
import { getAssetMountSummaryState } from "../../utils/mountState";
import { displayAssetPath } from "../../utils/path";
import { groupMemberAssetIds } from "../../utils/skillGroups";
import { kindBadgeClass } from "../../utils/styles";
import { MountStatePill } from "../assets/MountStatePill";
import { QuickMountButtons } from "../assets/QuickMountButtons";
import { RenderSafeScrollSurface } from "../common/rendering/RenderSafeScrollSurface";
import {
  WorkbenchColumnHeader,
  WorkbenchDetailRow,
  WorkbenchRuleList,
} from "../common/WorkbenchColumnPrimitives";
import { TruncatedText } from "../foundation/TruncatedText";
import { ResizableColumns } from "../layout/ResizableColumns";
import { Button } from "../ui/button";
import { GroupBulkMountControls } from "./GroupBulkMountControls";

export function GroupColumnView({
  appShortcuts,
  busy,
  groups,
  mountStatusesByAssetId,
  onAssetReveal,
  onDelete,
  onEdit,
  onSelectGroup,
  onSetGroupMountProfile,
  onToggleGroupSelected,
  onToggleMount,
  profiles,
  selectedGroup,
  selectedGroupAssets,
  selectedGroupIds,
  sourceById,
}: {
  appShortcuts: AppShortcut[];
  busy: boolean;
  groups: AssetGroupDetail[];
  mountStatusesByAssetId: Map<string, AssetMountStatus[]>;
  onAssetReveal: (path: string) => void;
  onDelete: (detail: AssetGroupDetail) => void;
  onEdit: (detail: AssetGroupDetail) => void;
  onSelectGroup: (groupId: string) => void;
  onSetGroupMountProfile: (
    detail: AssetGroupDetail,
    groupAssets: Asset[],
    profileId: string,
    enabled: boolean,
  ) => void;
  onToggleGroupSelected: (detail: AssetGroupDetail) => void;
  onToggleMount: (assetId: string, profileId: string) => void;
  profiles: TargetProfile[];
  selectedGroup: AssetGroupDetail;
  selectedGroupAssets: Asset[];
  selectedGroupIds: Set<string>;
  sourceById: Map<string, Source>;
}) {
  const { t } = useI18n();
  const { settings } = useAppSettings();
  const selectedMemberIds = groupMemberAssetIds(selectedGroup);
  const manualMemberCount = selectedGroup.manual_asset_ids.length;
  const ruleMemberCount = selectedGroup.members.filter(
    (member) => member.origin === "rule" || member.origin === "manual_and_rule",
  ).length;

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
      storageKey="assetiweave.groupColumns.v2"
    >
      <section className="ui-workbench-column flex h-full min-h-0 flex-col">
        <WorkbenchColumnHeader
          title={t("group.column.groups")}
          meta={t("group.metric.groupsWithCount", { count: groups.length })}
        />
        <RenderSafeScrollSurface
          className="min-h-0 flex-1 py-1"
          role="listbox"
          aria-label={t("group.column.groups")}
          tabIndex={0}
        >
          {groups.map((detail) => {
            const memberCount = groupMemberAssetIds(detail).length;
            const active = detail.group.id === selectedGroup.group.id;
            const selected = selectedGroupIds.has(detail.group.id);
            return (
              <div
                aria-selected={active}
                className={clsx(
                  "ui-workbench-item grid min-h-[72px] w-[calc(100%-0.7rem)] grid-cols-[auto_minmax(0,1fr)] items-start gap-3 px-3 py-3 text-left",
                  active ? "text-on-surface" : "text-on-surface-variant",
                )}
                data-selected={active}
                key={detail.group.id}
                role="option"
              >
                <input
                  aria-label={t("group.exclusive.selectGroup", {
                    name: detail.group.name,
                  })}
                  checked={selected}
                  className="mt-1.5 size-4 rounded border-theme-control-border accent-primary disabled:cursor-not-allowed disabled:opacity-40"
                  disabled={!detail.group.enabled}
                  onChange={() => onToggleGroupSelected(detail)}
                  type="checkbox"
                />
                <button
                  aria-label={detail.group.name}
                  className="flex min-w-0 items-start gap-3 text-left"
                  onClick={() => onSelectGroup(detail.group.id)}
                  type="button"
                >
                  <GroupAvatar
                    color={detail.group.color}
                    displayIcon={detail.group.display_icon}
                    enabled={detail.group.enabled}
                    iconSvg={detail.group.icon_svg}
                    compact
                  />
                  <span className="min-w-0 flex-1">
                    <TruncatedText className="font-mono text-code-md font-semibold">
                      {detail.group.name}
                    </TruncatedText>
                    <TruncatedText
                      className="mt-1 text-body-sm text-on-surface-variant"
                      lines={1}
                    >
                      {detail.group.description ||
                        summarizeRules(detail, sourceById, t)}
                    </TruncatedText>
                    <span className="mt-1 text-body-sm text-outline">
                      {t("group.memberCount", { count: memberCount })}
                    </span>
                  </span>
                </button>
              </div>
            );
          })}
        </RenderSafeScrollSurface>
      </section>

      <section className="ui-workbench-column flex h-full min-h-0 flex-col">
        <WorkbenchColumnHeader
          title={selectedGroup.group.name}
          meta={t("group.memberCount", { count: selectedGroupAssets.length })}
        />
        <RenderSafeScrollSurface
          aria-label={selectedGroup.group.name}
          className="min-h-0 flex-1"
          scrollRole="primary"
          tabIndex={0}
        >
          {selectedGroupAssets.length === 0 ? (
            <div className="px-4 py-5 text-body-sm text-on-surface-variant">
              {t("group.emptyMembers")}
            </div>
          ) : (
            selectedGroupAssets.map((asset) => {
              const source = sourceById.get(asset.source_id);
              const mountStatuses = mountStatusesByAssetId.get(asset.id) ?? [];
              const mountBlockedReason = isDirectMountBlockedSource(source)
                ? t("mount.blocked")
                : undefined;
              return (
                <article
                  className="ui-workbench-item grid min-h-[88px] grid-cols-[minmax(0,1fr)_auto] items-center gap-3 px-4 py-3 max-[760px]:grid-cols-1"
                  key={asset.id}
                >
                  <div className="min-w-0">
                    <div className="flex min-w-0 items-center gap-2">
                      <TruncatedText className="font-mono text-code-md font-semibold text-on-surface">
                        {asset.name}
                      </TruncatedText>
                      <span className={kindBadgeClass(asset.kind)}>
                        {assetKindLabel(asset.kind, t)}
                      </span>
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
                  <QuickMountButtons
                    asset={asset}
                    mountBlockedReason={mountBlockedReason}
                    mountStatuses={mountStatuses}
                    profiles={profiles}
                    shortcuts={appShortcuts}
                    onToggle={(profileId) => onToggleMount(asset.id, profileId)}
                  />
                </article>
              );
            })
          )}
        </RenderSafeScrollSurface>
      </section>

      <section className="ui-workbench-column flex h-full min-h-0 flex-col max-[1120px]:col-span-2">
        <WorkbenchColumnHeader
          title={t("group.column.details")}
          meta={
            selectedGroup.group.enabled
              ? t("group.status.enabled")
              : t("group.status.disabled")
          }
        />
        <RenderSafeScrollSurface
          aria-label={t("group.column.details")}
          className="min-h-0 flex-1 p-4"
          tabIndex={0}
        >
          <div className="flex flex-wrap items-center gap-2">
            <Button
              className="gap-2"
              onClick={() => onEdit(selectedGroup)}
              size="sm"
              type="button"
              variant="outline"
            >
              <Pencil size={15} />
              {t("group.action.edit")}
            </Button>
            <Button
              className="gap-2 border-status-remove/45 bg-status-remove/10 text-status-remove hover:bg-status-remove/15"
              onClick={() => onDelete(selectedGroup)}
              size="sm"
              type="button"
              variant="outline"
            >
              <Trash2 size={15} />
              {t("group.action.delete")}
            </Button>
          </div>

          <div className="mt-4">
            <GroupBulkMountControls
              appShortcuts={appShortcuts}
              assets={selectedGroupAssets}
              busy={busy}
              detail={selectedGroup}
              mountStatusesByAssetId={mountStatusesByAssetId}
              onSetGroupMountProfile={(profileId, enabled) =>
                onSetGroupMountProfile(
                  selectedGroup,
                  selectedGroupAssets,
                  profileId,
                  enabled,
                )
              }
              profiles={profiles}
              variant="panel"
            />
          </div>

          <div className="ui-detail-surface mt-4 space-y-3 p-3">
            <WorkbenchDetailRow
              label={t("group.field.description")}
              value={
                selectedGroup.group.description ?? t("group.noDescription")
              }
            />
            <WorkbenchDetailRow
              label={t("group.metric.members")}
              value={String(selectedMemberIds.length)}
              mono
            />
            <WorkbenchDetailRow
              label={t("group.detail.manualMembers")}
              value={String(manualMemberCount)}
              mono
            />
            <WorkbenchDetailRow
              label={t("group.detail.ruleMembers")}
              value={String(ruleMemberCount)}
              mono
            />
            <WorkbenchDetailRow
              label={t("group.rules.nameContains")}
              value={
                selectedGroup.group.rules.name_contains ||
                t("group.rules.empty")
              }
              mono={Boolean(selectedGroup.group.rules.name_contains)}
            />
            <WorkbenchRuleList
              emptyLabel={t("group.rules.empty")}
              label={t("group.rules.sources")}
              rules={selectedGroup.group.rules.source_ids.map(
                (sourceId) => sourceById.get(sourceId)?.name ?? sourceId,
              )}
            />
            <WorkbenchRuleList
              emptyLabel={t("group.rules.empty")}
              label={t("group.rules.pathGlobs")}
              rules={selectedGroup.group.rules.relative_path_globs}
            />
          </div>
        </RenderSafeScrollSurface>
      </section>
    </ResizableColumns>
  );
}

export function GroupAvatar({
  color,
  compact = false,
  displayIcon,
  enabled,
  iconSvg,
}: {
  color: string;
  compact?: boolean;
  displayIcon?: string | null;
  enabled: boolean;
  iconSvg?: {
    paths: Array<{
      d: string;
      clip_rule?: "evenodd" | "nonzero";
      fill_rule?: "evenodd" | "nonzero";
    }>;
    view_box?: string;
  } | null;
}) {
  const hasCustomIcon = iconSvg && iconSvg.paths.length > 0;

  return (
    <span
      className={clsx(
        "relative grid shrink-0 place-items-center rounded-xl border shadow-[inset_0_1px_0_rgb(var(--theme-inset-highlight)/0.28)]",
        compact ? "mt-0.5 size-8" : "size-10",
        !enabled && "grayscale",
      )}
      style={{
        backgroundColor: `${color}18`,
        borderColor: `${color}66`,
        color,
      }}
      aria-hidden="true"
    >
      {hasCustomIcon ? (
        <svg
          aria-hidden="true"
          className={compact ? "size-4" : "size-[18px]"}
          fill="currentColor"
          viewBox={iconSvg.view_box ?? "0 0 24 24"}
        >
          {iconSvg.paths.map((path, index) => (
            <path
              clipRule={path.clip_rule}
              d={path.d}
              fillRule={path.fill_rule}
              key={`${path.d}-${index}`}
            />
          ))}
        </svg>
      ) : displayIcon ? (
        <span
          className={clsx(
            "font-mono font-bold",
            compact ? "text-[11px]" : "text-[13px]",
          )}
        >
          {displayIcon.slice(0, 4)}
        </span>
      ) : (
        <Layers3 size={compact ? 16 : 18} />
      )}
      <span
        className={clsx(
          "absolute rounded-full border border-surface-card",
          compact
            ? "-right-0.5 -top-0.5 size-2.5"
            : "-right-0.5 -top-0.5 size-3",
          enabled ? "bg-status-create" : "bg-outline",
        )}
      />
    </span>
  );
}

export function summarizeRules(
  detail: AssetGroupDetail,
  sourceById: Map<string, Source>,
  t: Translator,
) {
  const sourceNames = detail.group.rules.source_ids
    .map((sourceId) => sourceById.get(sourceId)?.name ?? sourceId)
    .slice(0, 2);
  const rules = [
    ...sourceNames,
    ...detail.group.rules.relative_path_globs.slice(0, 2),
    detail.group.rules.name_contains
      ? `${t("group.rules.nameContains")}: ${detail.group.rules.name_contains}`
      : null,
  ].filter(Boolean);

  return rules.length > 0 ? rules.join(" · ") : t("group.emptyMembers");
}
