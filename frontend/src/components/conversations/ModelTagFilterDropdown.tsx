import { Tags } from "lucide-react";

import { ToolbarMultiSelectDropdown } from "../common/DataToolbar";
import type { Translator } from "../../i18n/I18nProvider";
import type { ModelTagDefinition, ModelTagTone } from "../../types";

const TONE_SWATCH_CLASS: Record<ModelTagTone, string> = {
  primary: "border-primary/45 bg-primary/70",
  update: "border-status-update/40 bg-status-update/70",
  create: "border-status-create/40 bg-status-create/70",
  remove: "border-status-remove/45 bg-status-remove/70",
  conflict: "border-status-conflict/40 bg-status-conflict/70",
  neutral: "border-theme-control-border bg-on-surface-variant/60",
};

/** 标签语义色只经由主题 token 派生，避免任何硬编码颜色值。 */
export function modelTagSwatchClassName(tone: ModelTagTone): string {
  return TONE_SWATCH_CLASS[tone];
}

export function ModelTagFilterDropdown({
  onClear,
  onManageModelTags,
  onToggleTag,
  selectedTagIds,
  t,
  tags,
}: {
  onClear: () => void;
  onManageModelTags: () => void;
  onToggleTag: (tagId: string) => void;
  selectedTagIds: readonly string[];
  t: Translator;
  tags: readonly ModelTagDefinition[];
}) {
  return (
    <ToolbarMultiSelectDropdown
      allLabel={t("conversation.toolbar.modelTagsAll")}
      ariaLabel={t("conversation.toolbar.modelTags")}
      clearLabel={t("toolbar.filter.clear")}
      emptyLabel={t("conversation.toolbar.modelTagsEmpty")}
      footerAction={{
        label: t("conversation.toolbar.modelTagsManage"),
        onSelect: onManageModelTags,
      }}
      icon={<Tags size={15} />}
      label={t("conversation.toolbar.modelTags")}
      onClear={onClear}
      onToggleValue={onToggleTag}
      options={tags.map((tag) => ({
        label: tag.name,
        swatchClassName: modelTagSwatchClassName(tag.colorTone),
        value: tag.id,
      }))}
      selectedValues={[...selectedTagIds]}
    />
  );
}
