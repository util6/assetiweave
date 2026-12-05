import clsx from "clsx";
import { TruncatedText } from "../foundation/TruncatedText";

export interface PageMetric {
  active?: boolean;
  ariaLabel?: string;
  label: string;
  onClick?: () => void;
  tone?: "default" | "conflict";
  value: number | string;
}

export function PageMetrics({
  className,
  metrics,
}: {
  className?: string;
  metrics: PageMetric[];
}) {
  if (metrics.length === 0) {
    return null;
  }

  return (
    <div
      className={clsx(
        "ml-auto flex max-w-full flex-nowrap justify-end gap-2 overflow-hidden",
        className,
      )}
    >
      {metrics.map((metric) => {
        const isConflict = metric.tone === "conflict";
        const baseClasses = clsx(
          "ui-metric inline-flex h-10 min-w-[5.75rem] max-w-[10rem] shrink items-center justify-between gap-2 whitespace-nowrap rounded-2xl border px-3 text-body-sm shadow-[var(--theme-shadow-card),inset_0_1px_0_rgb(var(--theme-inset-highlight)/0.18)] backdrop-blur-md transition-[transform,border-color,background-color,box-shadow] duration-200",
          isConflict
            ? metric.active
              ? "border-status-conflict/80 bg-status-conflict/18 shadow-[0_8px_22px_rgb(var(--color-status-conflict)/0.2)]"
              : "border-status-conflict/40 bg-status-conflict/8"
            : metric.active
              ? "border-primary-strong/65 bg-theme-control-hover/80"
              : "border-theme-control-border/70 bg-theme-control/65",
          metric.onClick &&
            "cursor-pointer hover:-translate-y-px hover:border-primary-strong/55 hover:bg-theme-control/90 active:translate-y-0 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary-strong/55",
        );

        const content = (
          <>
            <TruncatedText className="whitespace-nowrap text-on-surface-variant">
              {metric.label}
            </TruncatedText>
            <strong
              className={clsx(
                "shrink-0 font-mono text-code-md",
                isConflict ? "text-status-conflict" : "text-primary",
              )}
            >
              {metric.value}
            </strong>
          </>
        );

        if (metric.onClick) {
          return (
            <button
              aria-label={metric.ariaLabel ?? metric.label}
              aria-pressed={metric.active ?? false}
              className={baseClasses}
              data-page-metric=""
              key={metric.label}
              onClick={metric.onClick}
              type="button"
            >
              {content}
            </button>
          );
        }

        return (
          <div className={baseClasses} data-page-metric="" key={metric.label}>
            {content}
          </div>
        );
      })}
    </div>
  );
}
