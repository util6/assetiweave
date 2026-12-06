import clsx from "clsx";
import { ChevronRight, Loader2 } from "lucide-react";
import type { AcpMarketEntryView } from "../../../types/agentProviders";
import type { TaskView } from "../../../types/taskCenter";
import { Badge } from "../../foundation/Badge";
import { TruncatedText } from "../../foundation/TruncatedText";
import { Button } from "../../ui/button";
import { driverMonogram } from "../runtimeModel";
import { formatTaskStageSummary } from "../useProviderTaskProgress";
import {
  distributionLabel,
  marketEntryBadge,
  usableDistributions,
} from "./runtimeMarketModel";

/**
 * 「ACP 市场」左列条目卡片。视觉密度对齐「已装运行时」列表。
 */
export function RuntimeMarketRow({
  active,
  activeTask,
  entry,
  onSelect,
}: {
  active: boolean;
  activeTask: TaskView | null;
  entry: AcpMarketEntryView;
  onSelect: () => void;
}) {
  const statusBadge = marketEntryBadge(entry);
  const usable = usableDistributions(entry);

  return (
    <Button
      aria-current={active ? "true" : undefined}
      className={clsx(
        "group flex h-auto w-full items-center justify-start gap-3 whitespace-normal rounded-xl border px-3 py-2.5 text-left font-normal transition-all",
        active
          ? "border-theme-nav-active-border bg-theme-nav-active text-theme-nav-active-fg shadow-[inset_0_1px_0_rgb(var(--theme-inset-highlight)/0.18)] hover:bg-theme-nav-active"
          : "border-transparent text-on-surface hover:border-theme-control-border hover:bg-theme-nav-hover",
      )}
      onClick={onSelect}
      type="button"
      variant="ghost"
    >
      <span
        aria-hidden
        className={clsx(
          "grid size-9 shrink-0 place-items-center rounded-xl border text-label-caps font-semibold",
          entry.installed
            ? "border-primary/40 bg-primary/10 text-primary"
            : "border-theme-control-border bg-theme-control text-on-surface-variant",
        )}
      >
        {driverMonogram(entry.id)}
      </span>

      <span className="min-w-0 flex-1">
        <span className="flex min-w-0 items-center gap-2">
          <TruncatedText className="text-body-sm font-semibold">
            {entry.name}
          </TruncatedText>
          <Badge tone="neutral">v{entry.version}</Badge>
          {entry.installed && !entry.managed ? (
            <Badge tone="neutral">系统环境</Badge>
          ) : null}
        </span>

        <span className="mt-1 flex min-w-0 flex-wrap items-center gap-1.5 text-label-caps text-on-surface-variant">
          <TruncatedText className="min-w-0 max-w-full">
            {entry.description || entry.id}
          </TruncatedText>
        </span>

        <span className="mt-1.5 flex flex-wrap items-center gap-1.5">
          {entry.distributions.map((dist) => (
            <Badge key={dist.kind} tone="neutral">
              {distributionLabel(dist.kind)}
              {dist.kind === "binary_archive" && !dist.platformMatched
                ? " · 不适配当前平台"
                : ""}
            </Badge>
          ))}
          {usable.length === 0 ? (
            <Badge tone="update">无可用分发包</Badge>
          ) : null}
        </span>
      </span>

      <span className="flex shrink-0 flex-col items-end gap-1.5">
        {activeTask ? (
          <Badge tone="primary">
            <Loader2 aria-hidden className="mr-1 size-3 animate-spin" />
            {formatTaskStageSummary(activeTask)}
          </Badge>
        ) : (
          <Badge tone={statusBadge.tone}>{statusBadge.label}</Badge>
        )}
        <ChevronRight
          aria-hidden
          className="size-4 text-on-surface-variant/70 transition-transform group-hover:translate-x-0.5"
        />
      </span>
    </Button>
  );
}
