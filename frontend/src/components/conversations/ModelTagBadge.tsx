import type { ReactNode } from "react";

import { cn } from "@/lib/utils";
import { Badge } from "../foundation/Badge";
import { Tooltip, TooltipContent, TooltipTrigger } from "../ui/tooltip";
import type { Translator } from "../../i18n/I18nProvider";
import type { ModelTagTone } from "../../types";

export type ModelTagBadgeSize = "xs" | "sm";

/** 列表卡片与左栏标签胶囊共同的最小展示契约。 */
export interface ModelTagBadgeItem {
  id: string;
  name: string;
  colorTone: ModelTagTone;
  turnCount?: number;
  matchedModels?: readonly string[];
}

const SIZE_CLASS: Record<ModelTagBadgeSize, string> = {
  xs: "rounded-full px-2 py-0.5 text-[11px] font-medium normal-case tracking-normal",
  sm: "rounded-full px-2.5 py-0.5 text-xs font-medium normal-case tracking-normal",
};

function tooltipText(tag: ModelTagBadgeItem, t: Translator) {
  return t("conversation.session.modelTagTooltip", {
    tag: tag.name,
    count: tag.turnCount ?? 0,
    models: (tag.matchedModels ?? []).join(", "),
  });
}

export function ModelTagBadge({
  className,
  size = "xs",
  t,
  tag,
}: {
  className?: string;
  size?: ModelTagBadgeSize;
  t?: Translator;
  tag: ModelTagBadgeItem;
}) {
  // Tooltip 的 asChild 会把事件处理器合并到直接子元素上，因此这里必须直接渲染
  // 支持 ref 透传的 Badge，不能再包一层自定义函数组件。
  const badge = (
    <Badge
      className={cn(SIZE_CLASS[size], className)}
      data-model-tag-badge={tag.id}
      tone={tag.colorTone}
    >
      {tag.name}
    </Badge>
  );
  if (tag.turnCount == null || !t) {
    return badge;
  }
  return (
    <Tooltip>
      <TooltipTrigger asChild>{badge}</TooltipTrigger>
      <TooltipContent>{tooltipText(tag, t)}</TooltipContent>
    </Tooltip>
  );
}

export function ModelTagBadgeGroup({
  className,
  maxVisible = 3,
  size = "xs",
  t,
  tags,
}: {
  className?: string;
  maxVisible?: number;
  size?: ModelTagBadgeSize;
  t?: Translator;
  tags: readonly ModelTagBadgeItem[];
}) {
  if (tags.length === 0) return null;
  const visible = tags.slice(0, Math.max(0, maxVisible));
  const hidden = tags.slice(visible.length);

  let overflow: ReactNode = null;
  if (hidden.length > 0) {
    const count = hidden.length;
    const overflowBadge = (
      <Badge
        className={cn(SIZE_CLASS[size], "text-on-surface-variant")}
        data-model-tag-overflow={count}
        tone="neutral"
      >
        {t ? t("conversation.session.moreModelTags", { count }) : `+${count}`}
      </Badge>
    );
    overflow = t ? (
      <Tooltip>
        <TooltipTrigger asChild>{overflowBadge}</TooltipTrigger>
        <TooltipContent>
          <span className="flex flex-col gap-1">
            {hidden.map((tag) => (
              <span key={tag.id} data-model-tag-overflow-item={tag.id}>
                {tag.turnCount != null ? tooltipText(tag, t) : tag.name}
              </span>
            ))}
          </span>
        </TooltipContent>
      </Tooltip>
    ) : (
      overflowBadge
    );
  }

  return (
    <span
      className={cn(
        "inline-flex min-w-0 flex-wrap items-center gap-1",
        className,
      )}
      data-model-tag-group=""
    >
      {visible.map((tag) => (
        <ModelTagBadge key={tag.id} size={size} t={t} tag={tag} />
      ))}
      {overflow}
    </span>
  );
}
