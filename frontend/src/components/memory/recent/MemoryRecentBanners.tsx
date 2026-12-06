import { AlertCircle, RotateCcw, X } from "lucide-react";
import type { Translator } from "../../../i18n/I18nProvider";
import type { LastSyncReceipt } from "../../../types/memory";
import { Panel } from "../../foundation/Panel";
import { TruncatedText } from "../../foundation/TruncatedText";
import { Button } from "../../ui/button";
import { MemoryLastSyncBar } from "./MemoryLastSyncBar";

export interface MemoryRecentBannersProps {
  actionError: string | null;
  dismissedSummary: string | null;
  effectiveOnlyLastSync: boolean;
  lastSync?: LastSyncReceipt | null;
  onClearActionError: () => void;
  onClearDismissed: () => void;
  onToggleOnlyLastSync: () => void;
  onUndoDismiss: () => void;
  t: Translator;
}

export function MemoryRecentBanners({
  actionError,
  dismissedSummary,
  effectiveOnlyLastSync,
  lastSync,
  onClearActionError,
  onClearDismissed,
  onToggleOnlyLastSync,
  onUndoDismiss,
  t,
}: MemoryRecentBannersProps) {
  return (
    <>
      {lastSync && lastSync.nodes.length > 0 && (
        <MemoryLastSyncBar
          lastSync={lastSync}
          onToggleOnlyLastSync={onToggleOnlyLastSync}
          onlyLastSync={effectiveOnlyLastSync}
          t={t}
        />
      )}

      {actionError && (
        <Panel
          className="flex items-center justify-between gap-3 border-status-remove/40"
          padding="sm"
          variant="inset"
        >
          <div className="flex items-center gap-2 text-body-sm text-status-remove">
            <AlertCircle className="shrink-0" size={16} />
            <span>{actionError}</span>
          </div>
          <Button
            aria-label={t("memory.recent.searchClear")}
            onClick={onClearActionError}
            size="icon-sm"
            type="button"
            variant="ghost"
          >
            <X size={14} />
          </Button>
        </Panel>
      )}

      {dismissedSummary && (
        <Panel
          className="flex flex-wrap items-center justify-between gap-3"
          padding="sm"
          variant="inset"
        >
          <TruncatedText className="min-w-0 flex-1 text-body-sm text-on-surface-variant">
            {t("memory.recent.dismissedNotice", {
              summary: dismissedSummary,
            })}
          </TruncatedText>
          <div className="flex items-center gap-2">
            <Button
              onClick={onUndoDismiss}
              size="sm"
              type="button"
              variant="secondary"
            >
              <RotateCcw size={13} />
              <span>{t("memory.recent.action.restore")}</span>
            </Button>
            <Button
              aria-label={t("common.close")}
              onClick={onClearDismissed}
              size="icon-sm"
              type="button"
              variant="ghost"
            >
              <X size={14} />
            </Button>
          </div>
        </Panel>
      )}
    </>
  );
}
