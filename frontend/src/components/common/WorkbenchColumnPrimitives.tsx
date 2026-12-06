import clsx from "clsx";
import { FolderOpen, Trash2 } from "lucide-react";
import type { ReactNode } from "react";
import { TruncatedText } from "../foundation/TruncatedText";
import { Button } from "../ui/button";
import { LazyTooltip } from "../ui/tooltip";

export function WorkbenchColumnHeader({
  actionIcon,
  actionLabel,
  dangerActionDisabled = false,
  dangerActionIcon,
  dangerActionLabel,
  meta,
  onAction,
  onDangerAction,
  title,
}: {
  actionIcon?: ReactNode;
  actionLabel?: string;
  dangerActionDisabled?: boolean;
  dangerActionIcon?: ReactNode;
  dangerActionLabel?: string;
  meta: string;
  onAction?: () => void;
  onDangerAction?: () => void;
  title: string;
}) {
  return (
    <header className="ui-workbench-header flex min-h-14 shrink-0 items-center justify-between gap-3 px-4 py-3">
      <div className="min-w-0">
        <TruncatedText
          as="h3"
          className="text-body-md font-semibold text-on-surface"
        >
          {title}
        </TruncatedText>
        <TruncatedText as="p" className="mt-0.5 text-body-sm text-outline">
          {meta}
        </TruncatedText>
      </div>
      {onAction && actionLabel && (
        <div className="flex shrink-0 items-center gap-1.5">
          <LazyTooltip content={actionLabel}>
            <Button
              aria-label={actionLabel}
              className="size-8 rounded-xl text-on-surface-variant hover:bg-theme-control-hover hover:text-primary"
              onClick={onAction}
              size="icon-sm"
              type="button"
              variant="ghost"
            >
              {actionIcon ?? <FolderOpen size={16} />}
            </Button>
          </LazyTooltip>
          {onDangerAction && dangerActionLabel && (
            <LazyTooltip content={dangerActionLabel}>
              <Button
                aria-label={dangerActionLabel}
                className="size-8 rounded-xl text-on-surface-variant hover:bg-theme-control-hover hover:text-status-remove"
                disabled={dangerActionDisabled}
                onClick={onDangerAction}
                size="icon-sm"
                type="button"
                variant="ghost"
              >
                {dangerActionIcon ?? <Trash2 size={16} />}
              </Button>
            </LazyTooltip>
          )}
        </div>
      )}
    </header>
  );
}

export function WorkbenchDetailRow({
  label,
  mono = false,
  value,
}: {
  label: string;
  mono?: boolean;
  value: string;
}) {
  return (
    <div className="min-w-0">
      <div className="text-label-caps uppercase text-outline">{label}</div>
      <TruncatedText
        as="div"
        className={clsx(
          "mt-1 text-body-sm text-on-surface",
          mono && "font-mono",
        )}
      >
        {value}
      </TruncatedText>
    </div>
  );
}

export function WorkbenchRuleList({
  emptyLabel,
  label,
  rules,
}: {
  emptyLabel: string;
  label: string;
  rules: string[];
}) {
  return (
    <div className="min-w-0">
      <div className="text-label-caps uppercase text-outline">{label}</div>
      {rules.length === 0 ? (
        <div className="mt-1 text-body-sm text-on-surface-variant">
          {emptyLabel}
        </div>
      ) : (
        <div className="mt-1 flex flex-wrap gap-1.5">
          {rules.map((rule) => (
            <TruncatedText
              className="max-w-full rounded-full border border-theme-control-border bg-theme-control px-2.5 py-0.5 font-mono text-body-sm text-on-surface-variant"
              key={rule}
            >
              {rule}
            </TruncatedText>
          ))}
        </div>
      )}
    </div>
  );
}
