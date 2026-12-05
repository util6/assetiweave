import type { Translator } from "../../i18n/I18nProvider";
import { Button } from "../ui/button";
import { TruncatedText } from "../foundation/TruncatedText";
import type { SubagentDispatchPortal } from "./conversationSubagents";

/** 子代理芯片列表：直接挂在左栏 Turn 卡片展开区域内。 */
export function SubagentChipList({
  className = "mt-0.5 pl-6",
  onOpen,
  portals,
  t,
}: {
  className?: string;
  onOpen: (portal: SubagentDispatchPortal) => void;
  portals: readonly SubagentDispatchPortal[];
  t: Translator;
}) {
  return (
    <ul className={`flex flex-wrap gap-1.5 ${className}`}>
      {portals.map((portal) => (
        <li key={portal.partId}>
          <SubagentChip onOpen={() => onOpen(portal)} portal={portal} t={t} />
        </li>
      ))}
    </ul>
  );
}

function SubagentChip({
  onOpen,
  portal,
  t,
}: {
  onOpen: () => void;
  portal: SubagentDispatchPortal;
  t: Translator;
}) {
  const role =
    portal.agentRole?.trim() || t("conversation.subagent.roleFallback");
  const title = portal.title.trim() || t("conversation.subagent.untitled");
  const unresolved = portal.unresolved === true;
  return (
    <Button
      aria-label={
        unresolved
          ? `${role} · ${title} · ${t("conversation.subagent.unresolved")} · ${t("conversation.subagent.unresolvedHint")}`
          : t("conversation.subagent.openChildSession", {
              title: `${role} ${title}`,
            })
      }
      className="h-7 max-w-[16rem] gap-1.5 rounded-full border border-primary/25 bg-theme-control/70 px-2.5 text-code-sm text-on-surface-variant hover:bg-primary/10 hover:text-on-surface"
      data-subagent-chip={portal.partId}
      data-subagent-unresolved={unresolved ? "true" : undefined}
      disabled={unresolved}
      onClick={unresolved ? undefined : onOpen}
      size="sm"
      type="button"
      variant="outline"
    >
      <span
        className={`size-1.5 shrink-0 rounded-full ${
          portal.status === "running"
            ? "bg-status-update"
            : portal.status === "failed"
              ? "bg-status-remove"
              : "bg-status-create"
        }`}
      />
      <span className="shrink-0 font-medium text-primary">{role}</span>
      <TruncatedText
        tooltip={
          unresolved
            ? `${role} · ${title} · ${t("conversation.subagent.unresolved")}`
            : `${role} · ${title}`
        }
      >
        {title}
      </TruncatedText>
    </Button>
  );
}
