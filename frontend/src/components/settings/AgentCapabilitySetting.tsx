import { PlugZap } from "lucide-react";
import { resolveAppIdentity } from "../../config/appIdentity";
import { useBrandIconRegistry } from "../../hooks/useBrandIconRegistry";
import { useI18n } from "../../i18n/I18nProvider";
import { AppBrandBadge } from "../apps/AppBrandBadge";
import { TruncatedText } from "../foundation/TruncatedText";
import { Button } from "../ui/button";
import { findAgentPresentation } from "./agentPresentation";

export function AgentCapabilitySetting({
  agentId,
  description,
  model,
  onOpen,
}: {
  agentId: string;
  description: string;
  model?: string;
  onOpen: () => void;
}) {
  const { t } = useI18n();
  const registry = useBrandIconRegistry();
  const selectedAgent = findAgentPresentation(agentId);
  const buttonLabel = `${selectedAgent?.name ?? agentId}${
    model ? ` · ${model}` : ` · ${t("settings.agents.modelDefault")}`
  }`;

  const resolvedBrand = selectedAgent
    ? (registry.resolve(selectedAgent.id) ??
      resolveAppIdentity(selectedAgent.id))
    : null;
  const FallbackIcon = selectedAgent?.icon ?? PlugZap;

  return (
    <div className="flex w-[min(38rem,52vw)] items-center justify-between gap-4">
      <div className="min-w-0">
        <p className="text-body-sm leading-5 text-on-surface-variant">
          {description}
        </p>
      </div>
      <Button
        className="max-w-[18rem] shrink-0"
        onClick={onOpen}
        type="button"
        variant="outline"
      >
        {selectedAgent && resolvedBrand ? (
          <AppBrandBadge
            appKind={selectedAgent.id}
            className="size-[18px] shrink-0 rounded-xl"
            displayName={selectedAgent.name}
            iconClassName="size-3"
          />
        ) : (
          <FallbackIcon aria-hidden="true" size={15} />
        )}
        <TruncatedText inline tooltip={buttonLabel}>
          {buttonLabel}
        </TruncatedText>
      </Button>
    </div>
  );
}
