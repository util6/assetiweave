import { Filter, Sparkles } from "lucide-react";
import type { Translator } from "../../../i18n/I18nProvider";
import type { LastSyncReceipt } from "../../../types/memory";
import { Badge } from "../../foundation/Badge";
import { Panel } from "../../foundation/Panel";
import { Button } from "../../ui/button";
import { formatShortTime } from "./recentModel";

export interface MemoryLastSyncBarProps {
  lastSync: LastSyncReceipt;
  onToggleOnlyLastSync: () => void;
  onlyLastSync: boolean;
  t: Translator;
}

export function MemoryLastSyncBar({
  lastSync,
  onToggleOnlyLastSync,
  onlyLastSync,
  t,
}: MemoryLastSyncBarProps) {
  if (lastSync.nodes.length === 0) {
    return null;
  }

  const syncTimeLabel = formatShortTime(lastSync.syncedAt);

  return (
    <Panel
      className="flex flex-wrap items-center justify-between gap-3 border-primary/25 bg-[linear-gradient(135deg,rgb(var(--theme-card-bg)/0.9),rgb(var(--theme-card-header)/0.75))]"
      data-testid="memory-last-sync-bar"
      padding="sm"
      variant="inset"
    >
      <div className="flex min-w-0 flex-wrap items-center gap-2 text-body-sm">
        <Badge tone="create">
          <Sparkles className="mr-1" size={12} />
          {t("memory.recent.lastSync.badgeCreated")}
        </Badge>
        <span className="font-medium text-on-surface">
          {t("memory.recent.lastSync.summary", {
            count: lastSync.nodes.length,
          })}
        </span>
        {syncTimeLabel && (
          <span className="font-mono text-caption text-outline">
            {syncTimeLabel}
          </span>
        )}
      </div>

      <Button
        aria-pressed={onlyLastSync}
        className="h-8 rounded-full px-3 text-caption"
        onClick={onToggleOnlyLastSync}
        size="sm"
        type="button"
        variant={onlyLastSync ? "default" : "outline"}
      >
        <Filter size={13} />
        <span>
          {onlyLastSync
            ? t("memory.recent.lastSync.showAll")
            : t("memory.recent.lastSync.onlyFilter")}
        </span>
      </Button>
    </Panel>
  );
}
