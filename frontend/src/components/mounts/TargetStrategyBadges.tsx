import clsx from "clsx";
import { ArrowRightLeft, RefreshCw } from "lucide-react";
import {
  deploymentStrategyLabel,
  targetScopeLabel,
} from "../../i18n/domain";
import { useI18n } from "../../i18n/I18nProvider";
import type { AssetMountStatus, TargetProfile } from "../../types";
import { abbreviateHomePath } from "../../utils/path";
import { TruncatedText } from "../foundation/TruncatedText";
import { Button } from "../ui/button";

export function needsAntigravityManifestMigration(
  profile: TargetProfile,
  statuses: AssetMountStatus[] = [],
): boolean {
  if (profile.app_kind !== "antigravity") {
    return false;
  }
  if (profile.deployment_strategy !== "manifest_reference") {
    return true;
  }
  return statuses.some(
    (status) =>
      status.profile_id === profile.id &&
      Boolean(status.drift_reason?.toLowerCase().includes("symlink")),
  );
}

export function TargetStrategyBadges({
  compact = false,
  profile,
  showGlobalScope = true,
}: {
  compact?: boolean;
  profile: TargetProfile;
  showGlobalScope?: boolean;
}) {
  const { t } = useI18n();
  const isManifest = profile.deployment_strategy === "manifest_reference";
  const scope = profile.scope ?? "global";
  const pillPadding = compact ? "px-2 py-0.5" : "px-2.5 py-0.5";

  return (
    <span className="inline-flex flex-wrap items-center gap-1.5">
      <span
        className={clsx(
          "rounded-full border text-label-caps uppercase",
          pillPadding,
          isManifest
            ? "border-primary-strong/30 bg-primary/10 text-primary"
            : "border-theme-control-border/70 bg-theme-control text-on-surface-variant",
        )}
      >
        {deploymentStrategyLabel(profile.deployment_strategy, t)}
      </span>
      {(showGlobalScope || scope === "workspace") && (
        <span
          className={clsx(
            "rounded-full border text-label-caps uppercase",
            pillPadding,
            scope === "workspace"
              ? "border-status-update/30 bg-status-update/10 text-status-update"
              : "border-theme-control-border/70 bg-theme-control-hover/65 text-on-surface-variant",
          )}
        >
          {targetScopeLabel(scope, t)}
        </span>
      )}
    </span>
  );
}

export function TargetProjectionPathLine({
  profile,
}: {
  profile: TargetProfile;
}) {
  const { t } = useI18n();
  const projectionPath = profile.projection_path?.trim();
  if (!projectionPath) {
    return null;
  }

  return (
    <p className="mt-1 flex min-w-0 items-center gap-1.5 font-mono text-code-sm text-on-surface-variant/85">
      <span className="shrink-0 text-outline">
        {t("target.projectionPath")}:
      </span>
      <TruncatedText>{abbreviateHomePath(projectionPath)}</TruncatedText>
    </p>
  );
}

export function TargetLifecycleActions({
  busy,
  hasDrift = false,
  onMigrateToManifest,
  onReconcileTarget,
  profile,
  statuses,
}: {
  busy: boolean;
  hasDrift?: boolean;
  onMigrateToManifest?: (profile: TargetProfile) => void;
  onReconcileTarget?: (profile: TargetProfile) => void;
  profile: TargetProfile;
  statuses?: AssetMountStatus[];
}) {
  const { t } = useI18n();
  const showMigrate =
    Boolean(onMigrateToManifest) &&
    needsAntigravityManifestMigration(profile, statuses);
  const showReconcile =
    Boolean(onReconcileTarget) &&
    (profile.deployment_strategy === "manifest_reference" || hasDrift);

  if (!showMigrate && !showReconcile) {
    return null;
  }

  return (
    <div className="flex flex-wrap items-center gap-2">
      {showMigrate && onMigrateToManifest && (
        <Button
          className="h-8 rounded-xl px-3 text-label-sm"
          disabled={busy}
          onClick={() => onMigrateToManifest(profile)}
          size="sm"
          type="button"
          variant="outline"
        >
          <ArrowRightLeft size={14} />
          <span>{t("target.action.migrateManifest")}</span>
        </Button>
      )}
      {showReconcile && onReconcileTarget && (
        <Button
          className="h-8 rounded-xl px-3 text-label-sm"
          disabled={busy}
          onClick={() => onReconcileTarget(profile)}
          size="sm"
          type="button"
          variant="ghost"
        >
          <RefreshCw size={14} />
          <span>{t("target.action.reconcile")}</span>
        </Button>
      )}
    </div>
  );
}
