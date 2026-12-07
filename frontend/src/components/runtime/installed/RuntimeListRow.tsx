import clsx from "clsx";
import { ChevronRight } from "lucide-react";
import { RuntimeBrandIcon, isBrandRuntimeDriver } from "../../common/RuntimeBrandIcon";
import { Badge } from "../../foundation/Badge";
import { TruncatedText } from "../../foundation/TruncatedText";
import { Button } from "../../ui/button";
import type { ProviderRuntimeRow } from "../../../types/agentProviders";
import {
  driverMonogram,
  healthLabel,
  healthTone,
  isFirstPartyDriver,
  resolveUpdateBadge,
  runtimeFormLabel,
  runtimeOriginLabel,
  updateBadgeLabel,
  updateBadgeTone,
} from "../runtimeModel";

/**
 * 左列单条运行时。密度对齐「对话记录」列表：两行式（主标题 + 副信息），
 * 选中态用主题 nav 语义色而非硬编码色值，交互控件走设计系统 `Button`。
 */
export function RuntimeListRow({
  active,
  onSelect,
  row,
}: {
  active: boolean;
  onSelect: () => void;
  row: ProviderRuntimeRow;
}) {
  const update = resolveUpdateBadge(row);
  const originLabel = runtimeOriginLabel(row.source, row.form);
  const formLabel =
    row.form && row.form !== "custom_command"
      ? runtimeFormLabel(row.form)
      : null;

  return (
    <Button
      type="button"
      variant="ghost"
      onClick={onSelect}
      aria-current={active ? "true" : undefined}
      className={clsx(
        "group flex h-auto w-full items-center justify-start gap-3 whitespace-normal rounded-xl border px-3 py-2.5 text-left font-normal transition-all",
        active
          ? "border-theme-nav-active-border bg-theme-nav-active text-theme-nav-active-fg shadow-[inset_0_1px_0_rgb(var(--theme-inset-highlight)/0.18)] hover:bg-theme-nav-active"
          : "border-transparent text-on-surface hover:border-theme-control-border hover:bg-theme-nav-hover",
      )}
    >
      <span
        aria-hidden
        className={clsx(
          "grid size-9 shrink-0 place-items-center rounded-xl border text-label-caps font-semibold",
          isFirstPartyDriver(row.driver)
            ? "border-primary/40 bg-primary/10 text-primary"
            : "border-theme-control-border bg-theme-control text-on-surface-variant",
        )}
      >
        {isBrandRuntimeDriver(row.driver) ? (
          <RuntimeBrandIcon driver={row.driver} size={20} />
        ) : (
          driverMonogram(row.driver)
        )}
      </span>

      <span className="min-w-0 flex-1">
        <span className="flex min-w-0 items-center gap-2">
          <TruncatedText className="text-body-sm font-semibold">
            {row.displayName}
          </TruncatedText>
          {!row.enabled ? <Badge tone="neutral">已停用</Badge> : null}
        </span>
        <span className="mt-0.5 flex min-w-0 flex-wrap items-center gap-1.5 text-label-caps text-on-surface-variant">
          <TruncatedText className="max-w-32">
            {row.version ?? "版本未知"}
          </TruncatedText>
          {originLabel ? <Badge tone="neutral">{originLabel}</Badge> : null}
          {formLabel ? <Badge tone="neutral">{formLabel}</Badge> : null}
          <Badge tone={updateBadgeTone(update)}>
            {updateBadgeLabel(update)}
          </Badge>
        </span>
      </span>

      <span className="flex shrink-0 items-center gap-2">
        <Badge tone={healthTone(row.state)}>{healthLabel(row.state)}</Badge>
        <ChevronRight
          aria-hidden
          className="size-4 text-on-surface-variant/70 transition-transform group-hover:translate-x-0.5"
        />
      </span>
    </Button>
  );
}
