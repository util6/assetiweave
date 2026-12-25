import { Sparkles } from "lucide-react";

import { ToolbarMultiSelectDropdown } from "../common/DataToolbar";
import type { Translator } from "../../i18n/I18nProvider";
import type { ConversationSkillInvocationSummary } from "../../types/skillInvocations";

export function SkillFilterDropdown({
  onClear,
  onOpenSkillInvocations,
  onToggleSkill,
  selectedSkillIds,
  skills,
  t,
}: {
  onClear: () => void;
  onOpenSkillInvocations?: () => void;
  onToggleSkill: (skillId: string) => void;
  selectedSkillIds: readonly string[];
  skills: readonly ConversationSkillInvocationSummary[];
  t: Translator;
}) {
  return (
    <ToolbarMultiSelectDropdown
      allLabel={t("conversation.toolbar.skillsAll")}
      ariaLabel={t("conversation.toolbar.skills")}
      clearLabel={t("toolbar.filter.clear")}
      emptyLabel={t("conversation.toolbar.skillsEmpty")}
      footerAction={
        onOpenSkillInvocations
          ? {
              label: t("conversation.toolbar.skillsManage"),
              onSelect: onOpenSkillInvocations,
            }
          : undefined
      }
      icon={<Sparkles size={15} />}
      label={t("conversation.toolbar.skills")}
      onClear={onClear}
      onToggleValue={onToggleSkill}
      options={skills.map((skill) => {
        const total = skill.turn_count + skill.ambiguous_turn_count;
        return {
          label: `${skill.skill_name} · ${skill.source_name} (${total})`,
          value: skill.skill_id,
        };
      })}
      selectedValues={[...selectedSkillIds]}
    />
  );
}
