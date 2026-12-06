import { Bot } from "lucide-react";
import { useI18n } from "../../i18n/I18nProvider";
import { Panel } from "../foundation/Panel";
import { Button } from "../ui/button";

export function RuntimeWorkspaceRedirectPanel({
  onOpenRuntimeWorkspace,
}: {
  onOpenRuntimeWorkspace: (tab: "installed" | "market") => void;
}) {
  const { t } = useI18n();

  return (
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
              onClick={() => onOpenRuntimeWorkspace("installed")}
              size="sm"
              type="button"
              variant="default"
            >
              {t("settings.agents.openRuntimeWorkspace")}
            </Button>
            <Button
              onClick={() => onOpenRuntimeWorkspace("market")}
              size="sm"
              type="button"
              variant="outline"
            >
              {t("settings.agents.openRuntimeMarket")}
            </Button>
          </div>
        </div>
      </div>
    </Panel>
  );
}
