import { Bot, Globe2, RotateCcw } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { useI18n } from "../../i18n/I18nProvider";
import type { TranslationKey } from "../../i18n/types";
import { notify } from "../../store/notifications/notificationStore";
import {
  getAcpMarketRegistrySource,
  refreshAcpMarketCatalog,
  resetAcpMarketRegistrySource,
  setAcpMarketRegistrySource,
} from "../../services/agentProviders";
import type {
  AcpRegistrySourceOrigin,
  AcpRegistrySourceView,
} from "../../types/agentProviders";
import type { AiBusinessSlotId } from "../../store/settings/aiBindings";
import { AiBindingsOverviewCard } from "../runtime/bindings/AiBindingsOverviewCard";
import { Badge } from "../foundation/Badge";
import { Panel } from "../foundation/Panel";
import { Button } from "../ui/button";
import { Input } from "../ui/input";

const ORIGIN_LABEL_KEYS: Record<AcpRegistrySourceOrigin, TranslationKey> = {
  default: "settings.agents.registryOrigin.default",
  database: "settings.agents.registryOrigin.database",
  env: "settings.agents.registryOrigin.env",
  explicit: "settings.agents.registryOrigin.explicit",
};

function errorMessage(error: unknown): string {
  if (typeof error === "string") return error;
  if (error instanceof Error) return error.message;
  return String(error);
}

export function RuntimeWorkspaceRedirectPanel({
  onOpenAiProviders,
  onOpenAiBusinessBindings,
}: {
  onOpenAiProviders: (
    tab: "acp" | "api" | "accounts",
    acpFilter?: "installed" | "all" | "custom",
  ) => void;
  onOpenAiBusinessBindings: (slotId: AiBusinessSlotId) => void;
}) {
  const { t } = useI18n();
  const [current, setCurrent] = useState<AcpRegistrySourceView | null>(null);
  const [draft, setDraft] = useState("");
  const [pending, setPending] = useState(false);

  useEffect(() => {
    let active = true;
    void getAcpMarketRegistrySource()
      .then((view) => {
        if (!active) return;
        setCurrent(view);
        setDraft(view.source);
      })
      .catch(() => undefined);
    return () => {
      active = false;
    };
  }, []);

  const apply = useCallback(
    async (next: () => Promise<AcpRegistrySourceView>) => {
      setPending(true);
      try {
        const view = await next();
        setCurrent(view);
        setDraft(view.source);
        notify.success({
          messageKey: "settings.agents.registrySourceSaved",
          dedupeKey: "settings:acp-registry-source",
        });
        // Fetch the new source now instead of waiting for the next passive
        // read; the task center surfaces any failure.
        await refreshAcpMarketCatalog().catch(() => undefined);
      } catch (error) {
        notify.error(errorMessage(error), {
          dedupeKey: "settings:acp-registry-source",
        });
      } finally {
        setPending(false);
      }
    },
    [],
  );

  const effectiveSource = current?.source ?? "";
  const trimmed = draft.trim();
  const dirty = trimmed.length > 0 && trimmed !== effectiveSource;
  const originLabel = t(ORIGIN_LABEL_KEYS[current?.origin ?? "default"]);

  return (
    <div className="flex flex-col gap-4">
      <AiBindingsOverviewCard onOpenBindings={onOpenAiBusinessBindings} />
      <Panel className="overflow-hidden p-0" variant="default">
        <div className="grid grid-cols-[minmax(200px,240px)_1fr] items-start gap-6 border-b border-theme-card-border px-5 py-4 last:border-b-0">
          <div className="flex items-start gap-3">
            <span className="mt-0.5 text-primary-strong">
              <Bot size={18} />
            </span>
            <span className="text-body-md font-semibold text-on-surface">
              {t("settings.agents.runtimeWorkspaceTitle")}
            </span>
          </div>
          <div className="flex w-[min(38rem,52vw)] flex-col gap-3">
            <p className="text-body-sm leading-5 text-on-surface-variant">
              {t("settings.agents.runtimeWorkspaceDescription")}
            </p>
            <div className="flex flex-wrap items-center gap-2">
              <Button
                onClick={() => onOpenAiProviders("acp", "installed")}
                size="sm"
                type="button"
                variant="default"
              >
                {t("settings.agents.openRuntimeWorkspace")}
              </Button>
              <Button
                onClick={() => onOpenAiProviders("acp", "all")}
                size="sm"
                type="button"
                variant="outline"
              >
                {t("settings.agents.openRuntimeMarket")}
              </Button>
            </div>
          </div>
        </div>

        <div className="grid grid-cols-[minmax(200px,240px)_1fr] items-start gap-6 border-b border-theme-card-border px-5 py-4 last:border-b-0">
          <div className="flex items-start gap-3">
            <span className="mt-0.5 text-primary-strong">
              <Globe2 size={18} />
            </span>
            <span className="flex flex-col items-start gap-1.5">
              <span className="text-body-md font-semibold text-on-surface">
                {t("settings.agents.registrySourceTitle")}
              </span>
              <Badge
                tone={current?.origin === "default" ? "neutral" : "primary"}
              >
                {originLabel}
              </Badge>
            </span>
          </div>
          <div className="flex w-[min(38rem,52vw)] flex-col gap-2">
            <p className="text-body-sm leading-5 text-on-surface-variant">
              {t("settings.agents.registrySourceDescription")}
            </p>
            <div className="flex flex-wrap items-center gap-2">
              <Input
                aria-label={t("settings.agents.registrySourceTitle")}
                className="min-w-0 flex-1 font-mono text-code-md"
                disabled={pending}
                onChange={(event) => {
                  setDraft(event.target.value);
                }}
                placeholder={current?.defaultSource ?? ""}
                spellCheck={false}
                value={draft}
              />
              <Button
                disabled={pending || !dirty}
                onClick={() =>
                  void apply(() => setAcpMarketRegistrySource(trimmed))
                }
                size="sm"
                type="button"
                variant="default"
              >
                {t("settings.agents.registrySourceSave")}
              </Button>
              <Button
                disabled={pending || current?.origin === "default"}
                onClick={() => void apply(() => resetAcpMarketRegistrySource())}
                size="sm"
                type="button"
                variant="outline"
              >
                <RotateCcw aria-hidden className="mr-1.5 size-3.5" />
                {t("settings.agents.registrySourceReset")}
              </Button>
            </div>
            <p className="break-all font-mono text-label-caps text-on-surface-variant">
              {t("settings.agents.registrySourceCurrent")} · {effectiveSource}
            </p>
          </div>
        </div>
      </Panel>
    </div>
  );
}
