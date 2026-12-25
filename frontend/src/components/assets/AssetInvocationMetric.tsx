import clsx from "clsx";
import { useI18n } from "../../i18n/I18nProvider";
import type { SkillInvocationCountEntry } from "../../types/skillInvocations";
import { Button } from "../ui/button";

export function AssetInvocationMetric({
  assetId,
  assetName,
  compact = false,
  onOpenSkillInvocations,
  stats,
}: {
  assetId: string;
  assetName: string;
  compact?: boolean;
  onOpenSkillInvocations?: (skillId: string) => void;
  stats?: SkillInvocationCountEntry;
}) {
  const { t } = useI18n();
  const turnCount = stats?.turn_count ?? 0;
  const ambiguousCount = stats?.ambiguous_turn_count ?? 0;
  const isAmbiguousOnly = turnCount === 0 && ambiguousCount > 0;
  const isUnused = turnCount === 0 && ambiguousCount === 0;
  const displayCount = isAmbiguousOnly ? ambiguousCount : turnCount;

  const ariaLabel = t("asset.invocations.openAria", {
    name: assetName,
    count: displayCount,
  });

  return (
    <Button
      aria-label={ariaLabel}
      className={clsx(
        "h-auto shrink-0 flex-col items-center justify-center rounded-2xl border shadow-none transition-all duration-200 hover:-translate-y-px active:translate-y-0",
        compact ? "min-w-[4.5rem] px-2.5 py-1.5" : "min-w-[5.5rem] px-3.5 py-2",
        isAmbiguousOnly
          ? "border-status-conflict/40 bg-status-conflict/10 text-status-conflict hover:border-status-conflict/65 hover:bg-status-conflict/15 hover:text-status-conflict"
          : isUnused
            ? "border-theme-control-border/60 bg-theme-control/45 text-on-surface-variant/75 hover:border-primary/35 hover:bg-theme-control-hover hover:text-on-surface"
            : "border-primary/35 bg-primary/10 text-primary shadow-[inset_0_1px_0_rgb(var(--theme-inset-highlight)/0.24)] hover:border-primary/60 hover:bg-primary/15 hover:text-primary",
      )}
      data-asset-invocation-count={displayCount}
      data-asset-invocation-metric={assetId}
      data-asset-invocation-state={
        isAmbiguousOnly ? "ambiguous" : isUnused ? "unused" : "invoked"
      }
      onClick={(event) => {
        event.stopPropagation();
        onOpenSkillInvocations?.(assetId);
      }}
      variant="ghost"
    >
      <span
        className={clsx(
          "font-mono font-bold leading-none tabular-nums",
          compact ? "text-[18px]" : "text-[22px]",
        )}
      >
        {displayCount}
      </span>
      <span className="mt-1 whitespace-nowrap text-caption font-medium leading-none">
        {isAmbiguousOnly
          ? t("asset.invocations.ambiguous")
          : isUnused
            ? t("asset.invocations.unused")
            : t("asset.invocations.unit")}
      </span>
      {turnCount > 0 && ambiguousCount > 0 ? (
        <span className="mt-1 whitespace-nowrap font-mono text-caption leading-none text-status-conflict">
          +{ambiguousCount} {t("asset.invocations.ambiguous")}
        </span>
      ) : null}
    </Button>
  );
}
