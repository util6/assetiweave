import clsx from "clsx";
import { useI18n } from "../../i18n/I18nProvider";
import type { SkillInvocationCountEntry } from "../../types/skillInvocations";
import { Button } from "../ui/button";

type MetricVisualState =
  | "loading"
  | "error"
  | "untracked"
  | "ambiguous"
  | "unused"
  | "invoked";

const METRIC_STATE_CLASSES: Record<MetricVisualState, string> = {
  invoked:
    "border-primary/35 bg-primary/10 text-primary shadow-[inset_0_1px_0_rgb(var(--theme-inset-highlight)/0.24)] hover:border-primary/60 hover:bg-primary/15 hover:text-primary",
  ambiguous:
    "border-status-conflict/40 bg-status-conflict/10 text-status-conflict hover:border-status-conflict/65 hover:bg-status-conflict/15 hover:text-status-conflict",
  unused:
    "border-theme-control-border/60 bg-theme-control/45 text-on-surface-variant/75 hover:border-primary/35 hover:bg-theme-control-hover hover:text-on-surface",
  untracked:
    "border-theme-control-border/45 bg-theme-control/30 text-on-surface-variant/60",
  loading:
    "border-theme-control-border/45 bg-theme-control/30 text-on-surface-variant/65",
  error:
    "border-status-conflict/30 bg-status-conflict/5 text-status-conflict/85",
};

export function AssetInvocationMetric({
  assetId,
  assetName,
  compact = false,
  error = false,
  loading = false,
  onOpenSkillInvocations,
  stats,
  tracked = true,
}: {
  assetId: string;
  assetName: string;
  compact?: boolean;
  error?: boolean;
  loading?: boolean;
  onOpenSkillInvocations?: (skillId: string) => void;
  stats?: SkillInvocationCountEntry;
  tracked?: boolean;
}) {
  const { t } = useI18n();
  const turnCount = stats?.turn_count ?? 0;
  const ambiguousCount = stats?.ambiguous_turn_count ?? 0;

  let state: MetricVisualState;
  if (loading) {
    state = "loading";
  } else if (error) {
    state = "error";
  } else if (!tracked) {
    state = "untracked";
  } else if (turnCount > 0) {
    state = "invoked";
  } else if (ambiguousCount > 0) {
    state = "ambiguous";
  } else {
    state = "unused";
  }

  const displayCount = state === "ambiguous" ? ambiguousCount : turnCount;
  const isPlaceholder =
    state === "loading" || state === "error" || state === "untracked";
  const clickable = Boolean(onOpenSkillInvocations) && !isPlaceholder;

  let label: string;
  let ariaLabel: string;
  switch (state) {
    case "loading":
      label = t("asset.invocations.loading");
      ariaLabel = t("asset.invocations.ariaLoading", { name: assetName });
      break;
    case "error":
      label = t("asset.invocations.error");
      ariaLabel = t("asset.invocations.ariaError", { name: assetName });
      break;
    case "untracked":
      label = t("asset.invocations.untracked");
      ariaLabel = t("asset.invocations.ariaUntracked", { name: assetName });
      break;
    case "ambiguous":
      label = t("asset.invocations.ambiguous");
      ariaLabel = t("asset.invocations.openAriaAmbiguous", {
        name: assetName,
        count: ambiguousCount,
      });
      break;
    case "unused":
      label = t("asset.invocations.unused");
      ariaLabel = t("asset.invocations.openAriaUnused", { name: assetName });
      break;
    case "invoked":
      label = t(
        turnCount === 1
          ? "asset.invocations.unitSingular"
          : "asset.invocations.unit",
      );
      ariaLabel =
        ambiguousCount > 0
          ? t("asset.invocations.openAriaInvokedWithAmbiguous", {
              name: assetName,
              count: turnCount,
              ambiguous: ambiguousCount,
            })
          : t("asset.invocations.openAriaInvoked", {
              name: assetName,
              count: turnCount,
            });
      break;
  }

  return (
    <Button
      aria-label={ariaLabel}
      className={clsx(
        "h-auto shrink-0 flex-col items-center justify-center rounded-2xl border shadow-none transition-all duration-200 disabled:pointer-events-none disabled:opacity-100",
        clickable && "hover:-translate-y-px active:translate-y-0",
        compact ? "min-w-[4.5rem] px-2.5 py-1.5" : "min-w-[5.5rem] px-3.5 py-2",
        METRIC_STATE_CLASSES[state],
      )}
      data-asset-invocation-count={isPlaceholder ? undefined : displayCount}
      data-asset-invocation-metric={assetId}
      data-asset-invocation-state={state}
      disabled={!clickable}
      onClick={(event) => {
        event.stopPropagation();
        if (!clickable) return;
        onOpenSkillInvocations?.(assetId);
      }}
      type="button"
      variant="ghost"
    >
      <span
        className={clsx(
          "font-mono font-bold leading-none tabular-nums",
          compact ? "text-h2" : "text-xl",
        )}
      >
        {isPlaceholder ? "—" : displayCount}
      </span>
      <span className="mt-1 whitespace-nowrap text-caption font-medium leading-none">
        {label}
      </span>
      {state === "invoked" && ambiguousCount > 0 ? (
        <span className="mt-1 whitespace-nowrap font-mono text-caption leading-none text-status-conflict">
          +{ambiguousCount} {t("asset.invocations.ambiguous")}
        </span>
      ) : null}
    </Button>
  );
}
