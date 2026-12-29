import { RotateCcw } from "lucide-react";
import type { Translator } from "../../../i18n/I18nProvider";
import { SessionShortIdChip } from "../../conversations/SessionShortIdChip";
import { TruncatedText } from "../../foundation/TruncatedText";
import { Button } from "../../ui/button";
import type { SkippedSessionAuditItem } from "./memoryRunsHelpers";

export interface MemoryRunsSkippedSectionProps {
  onRescue: (item: SkippedSessionAuditItem) => void;
  rescuingSessionId: string | null;
  skippedSessions: SkippedSessionAuditItem[];
  t: Translator;
}

export function MemoryRunsSkippedSection({
  onRescue,
  rescuingSessionId,
  skippedSessions,
  t,
}: MemoryRunsSkippedSectionProps) {
  return (
    <section className="space-y-2">
      <h3 className="text-body-sm font-semibold text-on-surface">
        {t("memory.recent.runs.skippedTitle", {
          count: skippedSessions.length,
        })}
      </h3>
      {skippedSessions.length === 0 ? (
        <p className="text-caption text-on-surface-muted">
          {t("memory.recent.runs.skippedEmpty")}
        </p>
      ) : (
        <ul className="space-y-2">
          {skippedSessions.map((item) => (
            <li
              className="flex flex-wrap items-center justify-between gap-2 rounded-xl border border-theme-card-border/60 bg-theme-card/70 px-3 py-2 text-caption"
              key={item.sessionId}
            >
              <div className="min-w-0 flex-1 space-y-0.5">
                <div className="flex items-center gap-2">
                  <SessionShortIdChip
                    sessionId={item.shortId}
                    size="sm"
                    t={t}
                  />
                  <TruncatedText className="min-w-0 flex-1 font-medium text-on-surface">
                    {item.title}
                  </TruncatedText>
                </div>
                {item.reason && (
                  <p className="text-on-surface-muted">{item.reason}</p>
                )}
              </div>
              <Button
                data-testid="rescue-skipped-session-btn"
                disabled={rescuingSessionId === item.sessionId}
                onClick={() => onRescue(item)}
                size="sm"
                type="button"
                variant="outline"
              >
                <RotateCcw size={12} />
                <span>{t("memory.recent.runs.rescueSession")}</span>
              </Button>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
