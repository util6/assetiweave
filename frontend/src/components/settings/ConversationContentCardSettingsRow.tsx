import { useSortable } from "@dnd-kit/sortable";
import { CSS } from "@dnd-kit/utilities";
import { ArrowDown, ArrowUp, ArrowUpToLine, GripVertical } from "lucide-react";
import type { ReactNode } from "react";
import { Badge } from "@/components/foundation/Badge";
import { TruncatedText } from "@/components/foundation/TruncatedText";
import { Button } from "@/components/ui/button";
import { Switch } from "@/components/ui/switch";
import type { Translator } from "../../i18n/I18nProvider";
import {
  resolveConversationCardDefaultVisibility,
  type ConversationCardDefaultVisibility,
  type ConversationCardOrderGroup,
} from "../../store/settings/contentCardPreferences";
import type { ConversationContentCardColorSettings } from "../../store/settings/settingsSchema";
import {
  resolveConversationCardColor,
  type ConversationCardGroup,
} from "../conversations/ConversationCardKindRegistry";
import { ConversationContentCardColorField } from "./ConversationContentCardColors";

export type ConversationContentCardScope = "answer" | "shared" | "scoped";

export interface ConversationContentCardSettingItem extends ConversationCardOrderGroup {
  /** Scope badge rendered beside the card label. */
  scope: ConversationContentCardScope;
  label: string;
  icon: ReactNode;
  /** Declared registry group, absent for the fixed Answer skeleton. */
  group?: ConversationCardGroup;
}

export function ConversationContentCardSettingsRow({
  colors,
  defaultVisibility,
  index,
  item,
  onColorCommit,
  onDefaultVisibilityChange,
  onMoveDown,
  onMoveTop,
  onMoveUp,
  t,
  total,
}: {
  colors: ConversationContentCardColorSettings;
  defaultVisibility: ConversationCardDefaultVisibility;
  index: number;
  item: ConversationContentCardSettingItem;
  onColorCommit: (
    item: ConversationContentCardSettingItem,
    color: string,
  ) => void;
  onDefaultVisibilityChange: (
    item: ConversationContentCardSettingItem,
    checked: boolean,
  ) => void;
  onMoveDown: () => void;
  onMoveTop: () => void;
  onMoveUp: () => void;
  t: Translator;
  total: number;
}) {
  const {
    attributes,
    isDragging,
    listeners,
    setNodeRef,
    transform,
    transition,
  } = useSortable({ id: item.groupKey });
  const style = {
    transform: CSS.Transform.toString(transform),
    transition,
  };
  const defaultVisible =
    resolveConversationCardDefaultVisibility(
      item.groupKey,
      defaultVisibility,
      item.group,
    ) ?? true;
  const color = resolveConversationCardColor(item.groupKey, colors, item.group);
  const scopeKey =
    item.scope === "answer"
      ? "settings.conversation.contentCardScopeAnswer"
      : item.scope === "shared"
        ? "settings.conversation.contentCardScopeShared"
        : "settings.conversation.contentCardScopeScoped";
  const scopeTone =
    item.scope === "answer"
      ? "primary"
      : item.scope === "shared"
        ? "neutral"
        : "update";

  return (
    <div
      aria-label={item.label}
      className={
        isDragging
          ? "relative z-10 grid grid-cols-[32px_minmax(140px,1fr)_minmax(150px,200px)_auto_auto] items-center gap-3 border-b border-theme-nav-active-border bg-theme-control-hover px-4 py-3 shadow-[0_18px_44px_rgb(var(--theme-panel-shadow)/0.28)] max-[900px]:grid-cols-1"
          : "grid grid-cols-[32px_minmax(140px,1fr)_minmax(150px,200px)_auto_auto] items-center gap-3 border-b border-theme-card-border px-4 py-3 last:border-b-0 max-[900px]:grid-cols-1"
      }
      ref={setNodeRef}
      role="listitem"
      style={style}
    >
      <Button
        aria-label={t("settings.conversation.contentCardDragHandleFor").replace(
          "{{label}}",
          item.label,
        )}
        className="cursor-grab text-outline hover:text-primary active:cursor-grabbing"
        size="icon-sm"
        type="button"
        variant="ghost"
        {...attributes}
        {...listeners}
      >
        <GripVertical size={16} />
      </Button>

      <div className="flex min-w-0 flex-wrap items-center gap-2">
        <span className="grid size-8 shrink-0 place-items-center rounded-xl border border-theme-control-border bg-theme-control text-primary">
          {item.icon}
        </span>
        <TruncatedText className="min-w-0 text-body-md font-semibold text-on-surface">
          {item.label}
        </TruncatedText>
        <Badge tone={scopeTone}>{t(scopeKey)}</Badge>
      </div>

      <ConversationContentCardColorField
        hideLabel
        label={item.label}
        onCommit={(nextColor) => onColorCommit(item, nextColor)}
        value={color}
      />

      <div className="flex items-center justify-end gap-2">
        <span className="text-body-sm text-on-surface-variant">
          {t("settings.conversation.contentCardDefaultShow")}
        </span>
        <Switch
          aria-label={t(
            "settings.conversation.contentCardDefaultShowFor",
          ).replace("{{label}}", item.label)}
          checked={defaultVisible}
          onCheckedChange={(checked) =>
            onDefaultVisibilityChange(item, checked)
          }
        />
      </div>

      <div className="flex items-center justify-end gap-1">
        <Button
          aria-label={t("settings.conversation.contentCardMoveTopFor").replace(
            "{{label}}",
            item.label,
          )}
          disabled={index === 0}
          onClick={onMoveTop}
          size="icon-sm"
          type="button"
          variant="ghost"
        >
          <ArrowUpToLine size={15} />
        </Button>
        <Button
          aria-label={t("settings.conversation.contentCardMoveUpFor").replace(
            "{{label}}",
            item.label,
          )}
          disabled={index === 0}
          onClick={onMoveUp}
          size="icon-sm"
          type="button"
          variant="ghost"
        >
          <ArrowUp size={15} />
        </Button>
        <Button
          aria-label={t("settings.conversation.contentCardMoveDownFor").replace(
            "{{label}}",
            item.label,
          )}
          disabled={index === total - 1}
          onClick={onMoveDown}
          size="icon-sm"
          type="button"
          variant="ghost"
        >
          <ArrowDown size={15} />
        </Button>
      </div>
    </div>
  );
}
