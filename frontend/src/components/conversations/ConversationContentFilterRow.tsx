import clsx from "clsx";
import { Check } from "lucide-react";
import type { Translator } from "../../i18n/I18nProvider";
import type { ConversationContentCardColorSettings } from "../../store/settings/settingsSchema";
import { Badge } from "../foundation/Badge";
import { TruncatedText } from "../foundation/TruncatedText";
import { Button } from "../ui/button";
import {
  ANSWER_CONVERSATION_CARD,
  ConversationCardGroupIcon,
  ConversationCardKindIcon,
  resolveConversationCardColor,
} from "./ConversationCardKindRegistry";
import {
  conversationContentOptionScope,
  isConversationContentOptionDefaultHidden,
  type ConversationContentFilterOption,
} from "./conversationContentFilterModel";
import type { ConversationCardDefaultVisibility } from "../../store/settings/contentCardPreferences";

function optionIcon(option: ConversationContentFilterOption) {
  if (option.group) {
    return <ConversationCardGroupIcon group={option.group} size={15} />;
  }
  if (option.key === ANSWER_CONVERSATION_CARD.groupKey) {
    return (
      <ConversationCardKindIcon
        iconHint={ANSWER_CONVERSATION_CARD.iconHint}
        kind={ANSWER_CONVERSATION_CARD.groupKey}
        renderer={ANSWER_CONVERSATION_CARD.renderer}
        size={15}
      />
    );
  }
  return null;
}

/**
 * One reusable filter row for the anchored popover and the flat export panel:
 * check toggle, color dot, registry icon, label, host-scoped/default-hidden
 * badges, card count and a hover/focus-revealed isolate action.
 */
export function ConversationContentFilterRow({
  checked,
  colors,
  defaultVisibility,
  onIsolate,
  onToggle,
  option,
  t,
}: {
  checked: boolean;
  colors: ConversationContentCardColorSettings;
  defaultVisibility?: Readonly<ConversationCardDefaultVisibility> | null;
  onIsolate: (key: string) => void;
  onToggle: (key: string, checked: boolean) => void;
  option: ConversationContentFilterOption;
  t: Translator;
}) {
  const accentColor = resolveConversationCardColor(
    option.key,
    colors,
    option.group,
  );
  const scope = conversationContentOptionScope(option);
  const defaultHidden = isConversationContentOptionDefaultHidden(
    option,
    defaultVisibility,
  );
  const icon = optionIcon(option);

  return (
    <div
      aria-label={option.label}
      className="group flex min-w-0 items-center gap-1 rounded-xl border border-transparent px-1 py-0.5 transition-[background-color,border-color] duration-200 hover:border-theme-control-border/55 hover:bg-theme-control-hover/55 focus-within:border-theme-control-border/55 focus-within:bg-theme-control-hover/55"
      data-content-filter-key={option.key}
      role="listitem"
    >
      <Button
        aria-checked={checked}
        aria-label={t("conversation.content.filterRowToggleAria", {
          count: option.count,
          type: option.label,
        })}
        className={clsx(
          "h-9 min-w-0 flex-1 justify-start gap-2 rounded-xl px-2 text-left font-medium transition-[transform,background-color,color] duration-200 hover:-translate-y-px active:translate-y-0",
          checked ? "text-on-surface" : "text-on-surface-variant opacity-80",
        )}
        onClick={() => onToggle(option.key, !checked)}
        role="checkbox"
        size="sm"
        type="button"
        variant="ghost"
      >
        <span
          aria-hidden="true"
          className={clsx(
            "grid size-4 shrink-0 place-items-center rounded-full border transition-[background-color,border-color,color,box-shadow] duration-200",
            checked
              ? "border-primary-strong/70 bg-primary text-theme-button-primary-fg shadow-[0_0_10px_rgb(var(--theme-glow)/0.22)]"
              : "border-theme-control-border bg-theme-control/60 text-transparent",
          )}
        >
          <Check size={11} strokeWidth={3} />
        </span>
        <span
          aria-hidden="true"
          className={clsx(
            "size-2.5 shrink-0 rounded-full",
            checked ? "" : "opacity-55",
          )}
          style={{ backgroundColor: accentColor }}
        />
        {icon ? (
          <span
            aria-hidden="true"
            className="grid size-6 shrink-0 place-items-center rounded-xl border border-theme-control-border/70 bg-theme-control/60 text-primary"
          >
            {icon}
          </span>
        ) : null}
        <TruncatedText
          className="min-w-0 text-body-sm font-medium"
          lines={1}
          tooltip={t("conversation.content.chipTooltip", {
            count: option.count,
            type: option.label,
          })}
        >
          {option.label}
        </TruncatedText>
        {scope === "scoped" ? (
          <Badge tone="update">
            {t("settings.conversation.contentCardScopeScoped")}
          </Badge>
        ) : null}
        {defaultHidden ? (
          <Badge tone="neutral">
            {t("conversation.content.filterRowDefaultHiddenBadge")}
          </Badge>
        ) : null}
        <span
          className={clsx(
            "ml-auto inline-flex min-w-5 shrink-0 items-center justify-center rounded-full px-1.5 font-mono text-[10px] leading-none tabular-nums",
            checked
              ? "bg-theme-control/75 text-on-surface"
              : "bg-theme-control/45 text-on-surface-variant",
          )}
        >
          {option.count}
        </span>
      </Button>
      <Button
        aria-label={t("conversation.content.filterRowIsolateAria", {
          type: option.label,
        })}
        className="h-8 shrink-0 rounded-full px-2.5 text-caption text-on-surface-variant opacity-0 transition-[transform,opacity,background-color,color] duration-200 hover:-translate-y-px hover:bg-theme-control-hover hover:text-on-surface active:translate-y-0 focus-visible:opacity-100 group-focus-within:opacity-100 group-hover:opacity-100"
        onClick={() => onIsolate(option.key)}
        size="sm"
        type="button"
        variant="ghost"
      >
        {t("conversation.content.filterRowIsolate")}
      </Button>
    </div>
  );
}
