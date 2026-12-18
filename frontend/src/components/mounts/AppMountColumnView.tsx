import clsx from "clsx";
import { FolderOpen, Pencil, Trash2 } from "lucide-react";
import { useState } from "react";
import {
  isSkillBackupRunning,
  SkillBackupButtonContent,
} from "../backup/SkillBackupProgress";
import { MountStatePill } from "../assets/MountStatePill";
import { QuickMountButtons } from "../assets/QuickMountButtons";
import { SkillBackupBadge } from "../assets/SkillBackupBadge";
import {
  AppShortcutIconForShortcut,
  APP_SHORTCUT_ICON_FRAME_CLASS,
} from "../apps/AppShortcutIcon";
import { RenderSafeScrollSurface } from "../common/rendering/RenderSafeScrollSurface";
import { WorkbenchColumnHeader } from "../common/WorkbenchColumnPrimitives";
import { EmptyState as FoundationEmptyState } from "../foundation/EmptyState";
import { Panel as FoundationPanel } from "../foundation/Panel";
import { TruncatedText } from "../foundation/TruncatedText";
import { ResizableColumns } from "../layout/ResizableColumns";
import { Button } from "../ui/button";
import { assetKindLabel, sourceOriginLabel } from "../../i18n/domain";
import { useI18n } from "../../i18n/I18nProvider";
import type { TranslationKey } from "../../i18n/messages";
import type { SkillBackupTaskSnapshot } from "../../services/catalog";
import { useAppSettings } from "../../store/settings/useAppSettings";
import type {
  AppShortcut,
  Asset,
  AssetMountStatus,
  Source,
  TargetProfile,
} from "../../types";
import { isDefaultAppProfileId } from "../../utils/defaultApps";
import { isDirectMountBlockedSource } from "../../utils/mountPolicy";
import { getAssetMountSummaryState } from "../../utils/mountState";
import { displayAssetPath } from "../../utils/path";
import { defaultAppShortcut, displayProfilePath } from "../../utils/profile";
import { kindBadgeClass } from "../../utils/styles";
import {
  TargetLifecycleActions,
  TargetProjectionPathLine,
  TargetStrategyBadges,
} from "./TargetStrategyBadges";

export type MountScopeKind = "source" | "group";

export interface MountScope {
  assetIds: string[];
  blockedReason?: string;
  description: string;
  id: string;
  kind: MountScopeKind;
  name: string;
}

export function getProfileMountCounts(
  profileId: string,
  skillAssets: Asset[],
  mountStatusesByAssetId: Map<string, AssetMountStatus[]>,
) {
  return skillAssets.reduce(
    (counts, asset) => {
      const status = (mountStatusesByAssetId.get(asset.id) ?? []).find(
        (candidate) => candidate.profile_id === profileId,
      );
      return {
        broken: counts.broken + (status?.state === "broken" ? 1 : 0),
        conflict: counts.conflict + (status?.state === "conflict" ? 1 : 0),
        mounted: counts.mounted + (status?.state === "mounted" ? 1 : 0),
        total: counts.total + 1,
      };
    },
    { broken: 0, conflict: 0, mounted: 0, total: 0 },
  );
}

export function shortcutForProfile(
  profile: TargetProfile,
  shortcuts: AppShortcut[],
) {
  return (
    shortcuts.find((shortcut) => shortcut.profileId === profile.id) ??
    defaultAppShortcut(profile)
  );
}

export function AppMountColumnView({
  appShortcuts,
  backupTask,
  busy,
  mountStatusesByAssetId,
  onBackupSkill,
  onDeleteProfile,
  onEditProfile,
  onMigrateToManifest,
  onReconcileTarget,
  onRevealPath,
  onSelectProfile,
  onSelectScope,
  onSetSkillMountProfiles,
  onToggleMount,
  profiles,
  scopes,
  selectedProfile,
  selectedScope,
  skillAssetById,
  sourceById,
}: {
  appShortcuts: AppShortcut[];
  backupTask: SkillBackupTaskSnapshot | null;
  busy: boolean;
  mountStatusesByAssetId: Map<string, AssetMountStatus[]>;
  onBackupSkill: (asset: Asset) => Promise<void>;
  onDeleteProfile: (profile: TargetProfile) => void;
  onEditProfile: (profile: TargetProfile) => void;
  onMigrateToManifest?: (profile: TargetProfile) => void;
  onReconcileTarget?: (profile: TargetProfile) => void;
  onRevealPath: (path: string) => void;
  onSelectProfile: (profileId: string) => void;
  onSelectScope: (scopeId: string) => void;
  onSetSkillMountProfiles: (
    assetIds: string[],
    profileId: string,
    enabled: boolean,
  ) => Promise<void>;
  onToggleMount: (assetId: string, profileId: string) => void | Promise<void>;
  profiles: TargetProfile[];
  scopes: MountScope[];
  selectedProfile: TargetProfile;
  selectedScope: MountScope;
  skillAssetById: Map<string, Asset>;
  sourceById: Map<string, Source>;
}) {
  const { t } = useI18n();
  const { settings } = useAppSettings();
  const scopeAssets = selectedScope.assetIds.flatMap((assetId) => {
    const asset = skillAssetById.get(assetId);
    return asset ? [asset] : [];
  });
  const shortcut = shortcutForProfile(selectedProfile, appShortcuts);
  const defaultSelectedApp = isDefaultAppProfileId(selectedProfile.id);
  const selectedProfileStatuses = [...mountStatusesByAssetId.values()]
    .flat()
    .filter((status) => status.profile_id === selectedProfile.id);
  const selectedHasDrift = selectedProfileStatuses.some(
    (status) =>
      status.state === "conflict" ||
      status.state === "broken" ||
      Boolean(status.drift_reason),
  );

  return (
    <FoundationPanel
      className="ui-workbench-surface flex h-full min-h-0 flex-1 flex-col overflow-hidden"
      padding="none"
    >
      <ResizableColumns
        ariaLabel={t("layout.resizeColumns")}
        className="ui-workbench-surface h-full min-h-0 flex-1"
        columns={[
          { defaultWeight: 0.7 },
          { defaultWeight: 0.85, minWidthScale: 1.1 },
          { defaultWeight: 1.5, minWidthScale: 1.5 },
        ]}
        handleClassName="max-[1120px]:hidden"
        minimumWidth={settings.columnMinWidth}
        responsiveClassName="max-[1120px]:w-full max-[1120px]:grid-cols-[minmax(240px,0.8fr)_minmax(0,1.2fr)]"
        scrollBarLabel={t("layout.scrollColumns")}
        scrollLeftLabel={t("layout.scrollColumnsLeft")}
        scrollRightLabel={t("layout.scrollColumnsRight")}
        storageKey="assetiweave.mountColumns.v2"
      >
        <section className="ui-workbench-column flex h-full min-h-0 flex-col">
          <WorkbenchColumnHeader
            meta={t("appMount.metric.appsWithCount", {
              count: profiles.length,
            })}
            title={t("appMount.column.apps")}
          />
          <RenderSafeScrollSurface
            aria-label={t("appMount.column.apps")}
            className="min-h-0 flex-1 py-1"
            role="listbox"
            tabIndex={0}
          >
            {profiles.map((profile) => {
              const active = profile.id === selectedProfile.id;
              const profileShortcut = shortcutForProfile(profile, appShortcuts);
              return (
                <button
                  aria-label={t("appMount.column.selectApp", {
                    name: profile.name,
                  })}
                  aria-selected={active}
                  className={clsx(
                    "ui-workbench-item flex min-h-[72px] w-[calc(100%-0.7rem)] items-start gap-3 px-3 py-3 text-left",
                    active ? "text-on-surface" : "text-on-surface-variant",
                  )}
                  data-selected={active}
                  key={profile.id}
                  onClick={() => onSelectProfile(profile.id)}
                  role="option"
                  type="button"
                >
                  <span
                    className={clsx(
                      APP_SHORTCUT_ICON_FRAME_CLASS,
                      "mt-0.5 size-9 shrink-0",
                    )}
                    style={{
                      backgroundColor: `${profileShortcut.accentColor}18`,
                      borderColor: `${profileShortcut.accentColor}66`,
                      color: profileShortcut.accentColor,
                    }}
                  >
                    <AppShortcutIconForShortcut
                      className="size-4"
                      shortcut={profileShortcut}
                    />
                  </span>
                  <span className="min-w-0">
                    <TruncatedText className="font-mono text-code-md font-semibold">
                      {profile.name}
                    </TruncatedText>
                    <TruncatedText className="mt-1 font-mono text-body-sm text-outline">
                      {displayProfilePath(profile)}
                    </TruncatedText>
                    <div className="mt-1.5">
                      <TargetStrategyBadges compact profile={profile} />
                    </div>
                  </span>
                </button>
              );
            })}
          </RenderSafeScrollSurface>
        </section>

        <section className="ui-workbench-column flex h-full min-h-0 flex-col">
          <WorkbenchColumnHeader
            actionIcon={<Pencil size={16} />}
            actionLabel={t("appMount.action.edit")}
            dangerActionDisabled={defaultSelectedApp}
            dangerActionIcon={<Trash2 size={16} />}
            dangerActionLabel={t("appMount.action.delete")}
            meta={displayProfilePath(selectedProfile)}
            onAction={() => onEditProfile(selectedProfile)}
            onDangerAction={() => onDeleteProfile(selectedProfile)}
            title={selectedProfile.name}
          />
          <div className="shrink-0 space-y-2 border-b border-theme-card-border/60 px-3 py-2.5">
            <TargetStrategyBadges compact profile={selectedProfile} />
            <TargetProjectionPathLine profile={selectedProfile} />
            <TargetLifecycleActions
              busy={busy}
              hasDrift={selectedHasDrift}
              onMigrateToManifest={onMigrateToManifest}
              onReconcileTarget={onReconcileTarget}
              profile={selectedProfile}
              statuses={selectedProfileStatuses}
            />
          </div>
          <ScopeList
            mountStatusesByAssetId={mountStatusesByAssetId}
            onSelectScope={onSelectScope}
            profile={selectedProfile}
            scopes={scopes}
            selectedScopeId={selectedScope.id}
            skillAssetById={skillAssetById}
          />
        </section>

        <section className="ui-workbench-column flex h-full min-h-0 flex-col max-[1120px]:col-span-2">
          <WorkbenchColumnHeader
            actionIcon={<FolderOpen size={16} />}
            actionLabel={t("appMount.action.reveal")}
            meta={t("appMount.scope.assetCount", { count: scopeAssets.length })}
            onAction={() => onRevealPath(selectedProfile.target_paths[0] ?? "")}
            title={selectedScope.name}
          />
          <div className="shrink-0 p-3">
            <ScopeBatchActions
              busy={busy}
              mountStatusesByAssetId={mountStatusesByAssetId}
              onSetSkillMountProfiles={onSetSkillMountProfiles}
              profile={selectedProfile}
              scope={selectedScope}
              skillAssetById={skillAssetById}
            />
          </div>
          <SkillScopeAssetList
            backupTask={backupTask}
            busy={busy}
            mountStatusesByAssetId={mountStatusesByAssetId}
            onBackupSkill={onBackupSkill}
            onToggleMount={onToggleMount}
            profile={selectedProfile}
            scrollRole="primary"
            shortcut={shortcut}
            skillAssets={scopeAssets}
            sourceById={sourceById}
          />
        </section>
      </ResizableColumns>
    </FoundationPanel>
  );
}

export function AppMountWorkbench({
  appShortcuts,
  backupTask,
  busy,
  mountStatusesByAssetId,
  onBackupSkill,
  onSetSkillMountProfiles,
  onToggleMount,
  profile,
  scopes,
  skillAssetById,
  sourceById,
}: {
  appShortcuts: AppShortcut[];
  backupTask: SkillBackupTaskSnapshot | null;
  busy: boolean;
  mountStatusesByAssetId: Map<string, AssetMountStatus[]>;
  onBackupSkill: (asset: Asset) => Promise<void>;
  onSetSkillMountProfiles: (
    assetIds: string[],
    profileId: string,
    enabled: boolean,
  ) => Promise<void>;
  onToggleMount: (assetId: string, profileId: string) => void | Promise<void>;
  profile: TargetProfile;
  scopes: MountScope[];
  skillAssetById: Map<string, Asset>;
  sourceById: Map<string, Source>;
}) {
  const { t } = useI18n();
  const { settings } = useAppSettings();
  const [selectedScopeId, setSelectedScopeId] = useState<string | null>(null);
  const selectedScope =
    scopes.find((scope) => scope.id === selectedScopeId) ?? scopes[0] ?? null;
  const scopeAssets = selectedScope
    ? selectedScope.assetIds.flatMap((assetId) => {
        const asset = skillAssetById.get(assetId);
        return asset ? [asset] : [];
      })
    : [];

  if (!selectedScope) {
    return (
      <FoundationEmptyState
        className="min-h-0 px-4 py-10 text-body-md"
        title={t("appMount.scope.empty")}
      />
    );
  }

  return (
    <FoundationPanel
      className="ui-workbench-surface flex h-[460px] min-h-0 flex-col overflow-hidden"
      padding="none"
      variant="muted"
    >
      <ResizableColumns
        ariaLabel={t("layout.resizeColumns")}
        className="h-full min-h-0 flex-1"
        columns={[
          { defaultWeight: 0.8, minWidthScale: 1.05 },
          { defaultWeight: 1.45, minWidthScale: 1.55 },
        ]}
        handleClassName="max-[960px]:hidden"
        minimumWidth={settings.columnMinWidth}
        responsiveClassName="max-[960px]:w-full max-[960px]:grid-cols-1"
        scrollBarLabel={t("layout.scrollColumns")}
        scrollLeftLabel={t("layout.scrollColumnsLeft")}
        scrollRightLabel={t("layout.scrollColumnsRight")}
        storageKey="assetiweave.mountWorkbenchColumns.v2"
      >
        <section className="ui-workbench-column flex h-full min-h-0 flex-col">
          <WorkbenchColumnHeader
            meta={t("appMount.scope.count", { count: scopes.length })}
            title={t("appMount.column.scopes")}
          />
          <ScopeList
            mountStatusesByAssetId={mountStatusesByAssetId}
            onSelectScope={setSelectedScopeId}
            profile={profile}
            scopes={scopes}
            selectedScopeId={selectedScope.id}
            skillAssetById={skillAssetById}
          />
        </section>
        <section className="flex h-full min-h-0 flex-col">
          <WorkbenchColumnHeader
            meta={t("appMount.scope.assetCount", { count: scopeAssets.length })}
            title={selectedScope.name}
          />
          <div className="shrink-0 p-3">
            <ScopeBatchActions
              busy={busy}
              mountStatusesByAssetId={mountStatusesByAssetId}
              onSetSkillMountProfiles={onSetSkillMountProfiles}
              profile={profile}
              scope={selectedScope}
              skillAssetById={skillAssetById}
            />
          </div>
          <SkillScopeAssetList
            backupTask={backupTask}
            busy={busy}
            mountStatusesByAssetId={mountStatusesByAssetId}
            onBackupSkill={onBackupSkill}
            onToggleMount={onToggleMount}
            profile={profile}
            shortcut={shortcutForProfile(profile, appShortcuts)}
            skillAssets={scopeAssets}
            sourceById={sourceById}
          />
        </section>
      </ResizableColumns>
    </FoundationPanel>
  );
}

function ScopeList({
  mountStatusesByAssetId,
  onSelectScope,
  profile,
  scopes,
  selectedScopeId,
  skillAssetById,
}: {
  mountStatusesByAssetId: Map<string, AssetMountStatus[]>;
  onSelectScope: (scopeId: string) => void;
  profile: TargetProfile;
  scopes: MountScope[];
  selectedScopeId: string;
  skillAssetById: Map<string, Asset>;
}) {
  const { t } = useI18n();

  return (
    <RenderSafeScrollSurface
      aria-label={t("appMount.column.scopes")}
      className="min-h-0 flex-1 py-1"
      role="listbox"
      tabIndex={0}
    >
      {scopes.map((scope) => {
        const active = scope.id === selectedScopeId;
        const skillAssets = scope.assetIds.flatMap((assetId) => {
          const asset = skillAssetById.get(assetId);
          return asset ? [asset] : [];
        });
        const counts = getProfileMountCounts(
          profile.id,
          skillAssets,
          mountStatusesByAssetId,
        );
        return (
          <button
            aria-label={t("appMount.column.selectScope", { name: scope.name })}
            aria-selected={active}
            className={clsx(
              "flex min-h-[76px] w-full items-start justify-between gap-3 border-l-2 px-3 py-3 text-left transition-colors",
              active
                ? "border-primary bg-primary/10 text-on-surface"
                : "border-transparent text-on-surface-variant hover:bg-theme-control-hover hover:text-on-surface",
            )}
            key={scope.id}
            onClick={() => onSelectScope(scope.id)}
            role="option"
            type="button"
          >
            <span className="min-w-0">
              <TruncatedText className="font-mono text-code-md font-semibold">
                {scope.name}
              </TruncatedText>
              <TruncatedText className="mt-1 text-body-sm text-outline">
                {scope.description}
              </TruncatedText>
              <span className="mt-1 text-body-sm text-on-surface-variant">
                {t("appMount.scope.mountProgress", {
                  selected: counts.mounted,
                  total: counts.total,
                })}
              </span>
            </span>
            <span className="mt-1 shrink-0 rounded-full border border-theme-control-border bg-theme-control px-2.5 py-0.5 text-label-caps uppercase text-on-surface-variant">
              {t(`appMount.scope.${scope.kind}` as TranslationKey)}
            </span>
          </button>
        );
      })}
    </RenderSafeScrollSurface>
  );
}

function ScopeBatchActions({
  busy,
  mountStatusesByAssetId,
  onSetSkillMountProfiles,
  profile,
  scope,
  skillAssetById,
}: {
  busy: boolean;
  mountStatusesByAssetId: Map<string, AssetMountStatus[]>;
  onSetSkillMountProfiles: (
    assetIds: string[],
    profileId: string,
    enabled: boolean,
  ) => Promise<void>;
  profile: TargetProfile;
  scope: MountScope;
  skillAssetById: Map<string, Asset>;
}) {
  const { t } = useI18n();
  const skillAssets = scope.assetIds.flatMap((assetId) => {
    const asset = skillAssetById.get(assetId);
    return asset ? [asset] : [];
  });
  const counts = getProfileMountCounts(
    profile.id,
    skillAssets,
    mountStatusesByAssetId,
  );
  const allMounted = counts.total > 0 && counts.mounted === counts.total;
  const disabled = busy || counts.total === 0 || Boolean(scope.blockedReason);
  const label =
    scope.blockedReason ??
    t(
      allMounted
        ? "appMount.action.unmountScope"
        : "appMount.action.mountScope",
      { profile: profile.name },
    );

  return (
    <div className="flex flex-wrap items-center justify-between gap-3">
      <div className="min-w-0">
        <div className="text-label-caps uppercase text-outline">
          {t("appMount.scope.batch")}
        </div>
        <div className="mt-1 text-body-sm text-on-surface-variant">
          {scope.blockedReason ??
            t("appMount.scope.mountProgress", {
              selected: counts.mounted,
              total: counts.total,
            })}
        </div>
      </div>
      <Button
        disabled={disabled}
        onClick={() =>
          void onSetSkillMountProfiles(scope.assetIds, profile.id, !allMounted)
        }
        type="button"
        variant={allMounted ? "outline" : "default"}
      >
        {label}
      </Button>
    </div>
  );
}

function SkillScopeAssetList({
  backupTask,
  busy,
  mountStatusesByAssetId,
  onBackupSkill,
  onToggleMount,
  profile,
  scrollRole = "local",
  shortcut,
  skillAssets,
  sourceById,
}: {
  backupTask: SkillBackupTaskSnapshot | null;
  busy: boolean;
  mountStatusesByAssetId: Map<string, AssetMountStatus[]>;
  onBackupSkill: (asset: Asset) => Promise<void>;
  onToggleMount: (assetId: string, profileId: string) => void | Promise<void>;
  profile: TargetProfile;
  scrollRole?: "primary" | "local";
  shortcut: AppShortcut;
  skillAssets: Asset[];
  sourceById: Map<string, Source>;
}) {
  const { t } = useI18n();

  if (skillAssets.length === 0) {
    return (
      <RenderSafeScrollSurface
        className="min-h-0 flex-1 px-4 py-5 text-body-sm text-on-surface-variant"
        scrollRole={scrollRole}
        tabIndex={0}
      >
        {t("appMount.scope.noSkills")}
      </RenderSafeScrollSurface>
    );
  }

  return (
    <RenderSafeScrollSurface
      className="ui-list-surface min-h-0 flex-1 !gap-2 !p-2"
      scrollRole={scrollRole}
      tabIndex={0}
    >
      {skillAssets.map((asset) => {
        const source = sourceById.get(asset.source_id);
        const mountStatuses = mountStatusesByAssetId.get(asset.id) ?? [];
        const profileMountStatuses = mountStatuses.filter(
          (status) => status.profile_id === profile.id,
        );
        const mountBlocked = isDirectMountBlockedSource(source);
        const mountBlockedReason = mountBlocked
          ? t("mount.blocked")
          : undefined;
        return (
          <article
            className="ui-workbench-item m-0 grid min-h-[88px] grid-cols-[minmax(0,1fr)_auto] items-center gap-3 px-4 py-3 max-[760px]:grid-cols-1"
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
                <SkillBackupBadge asset={asset} />
                <MountStatePill
                  compact
                  state={getAssetMountSummaryState(profileMountStatuses)}
                />
              </div>
              <div className="mt-1 flex min-w-0 items-center gap-2">
                <TruncatedText className="font-mono text-body-sm text-on-surface-variant">
                  {displayAssetPath(asset)}
                </TruncatedText>
                {source && (
                  <span className="shrink-0 rounded-full border border-theme-control-border bg-theme-control px-2.5 py-0.5 text-label-caps uppercase text-on-surface-variant">
                    {sourceOriginLabel(source.source_origin, t)}
                  </span>
                )}
              </div>
            </div>
            <div className="flex items-center justify-end gap-2 max-[760px]:justify-start">
              <QuickMountButtons
                asset={asset}
                mountBlockedReason={mountBlockedReason}
                mountStatuses={profileMountStatuses}
                onToggle={() => void onToggleMount(asset.id, profile.id)}
                profiles={[profile]}
                shortcuts={[{ ...shortcut, enabled: true }]}
              />
              {mountBlocked && (
                <Button
                  disabled={busy || isSkillBackupRunning(backupTask)}
                  onClick={() => void onBackupSkill(asset)}
                  type="button"
                  variant="outline"
                >
                  <SkillBackupButtonContent
                    assetIds={[asset.id]}
                    defaultLabel={t("backup.action.backup")}
                    task={backupTask}
                    t={t}
                  />
                </Button>
              )}
            </div>
          </article>
        );
      })}
    </RenderSafeScrollSurface>
  );
}
