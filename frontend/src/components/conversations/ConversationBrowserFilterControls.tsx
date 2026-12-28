import { useEffect, useMemo } from "react";
import { useQuery } from "@tanstack/react-query";
import { ArrowDownWideNarrow } from "lucide-react";

import {
  conversationSkillInvocationOverviewQueryOptions,
  modelTagsQueryOptions,
} from "../../app/query/conversationQueries";
import {
  ToolbarSingleSelectDropdown,
  ToolbarSortDirectionButton,
  type ResponsiveToolbarControlItem,
} from "../common/DataToolbar";
import type { Translator } from "../../i18n/I18nProvider";
import type { ConversationSessionSortBy } from "../../store/ui/conversationUiStore";
import { ModelTagFilterDropdown } from "./ModelTagFilterDropdown";
import { SkillFilterDropdown } from "./SkillFilterDropdown";

export interface ConversationBrowserFilterControlsProps {
  clearModelTagFilters: () => void;
  clearSkillFilters: () => void;
  onManageModelTags: () => void;
  onOpenSkillInvocations?: () => void;
  pruneModelTagFilters: (validIds: readonly string[]) => void;
  pruneSkillFilters: (validIds: readonly string[]) => void;
  selectedModelTagIds: readonly string[];
  selectedSkillIds: readonly string[];
  sessionSortBy: ConversationSessionSortBy;
  sessionSortDirection: "asc" | "desc";
  setSessionSortBy: (value: ConversationSessionSortBy) => void;
  setSessionSortDirection: (value: "asc" | "desc") => void;
  showSkillFilter: boolean;
  t: Translator;
  toggleModelTagFilter: (tagId: string) => void;
  toggleSkillFilter: (skillId: string) => void;
}

export function useConversationBrowserFilterItems({
  clearModelTagFilters,
  clearSkillFilters,
  onManageModelTags,
  onOpenSkillInvocations,
  pruneModelTagFilters,
  pruneSkillFilters,
  selectedModelTagIds,
  selectedSkillIds,
  sessionSortBy,
  sessionSortDirection,
  setSessionSortBy,
  setSessionSortDirection,
  showSkillFilter,
  t,
  toggleModelTagFilter,
  toggleSkillFilter,
}: ConversationBrowserFilterControlsProps): ResponsiveToolbarControlItem[] {
  const modelTagsQuery = useQuery(modelTagsQueryOptions());
  const availableModelTags = useMemo(
    () => modelTagsQuery.data ?? [],
    [modelTagsQuery.data],
  );
  useEffect(() => {
    if (!modelTagsQuery.data) return;
    pruneModelTagFilters(modelTagsQuery.data.map((tag) => tag.id));
  }, [modelTagsQuery.data, pruneModelTagFilters]);

  const skillOverviewQuery = useQuery({
    ...conversationSkillInvocationOverviewQueryOptions("", "all"),
    enabled: showSkillFilter,
  });
  const availableSkills = useMemo(
    () => skillOverviewQuery.data?.skills ?? [],
    [skillOverviewQuery.data?.skills],
  );
  useEffect(() => {
    if (!skillOverviewQuery.data) return;
    pruneSkillFilters(skillOverviewQuery.data.skills.map((s) => s.skill_id));
  }, [skillOverviewQuery.data, pruneSkillFilters]);

  return useMemo<ResponsiveToolbarControlItem[]>(() => {
    const items: ResponsiveToolbarControlItem[] = [
      {
        id: "sort",
        overflowGroup: "sort",
        overflowPriority: 30,
        render: () => (
          <ToolbarSingleSelectDropdown
            ariaLabel={t("conversation.toolbar.sessionSort")}
            icon={<ArrowDownWideNarrow size={15} />}
            onChange={setSessionSortBy}
            options={[
              {
                label: t("conversation.toolbar.sort.updated"),
                value: "updated",
              },
              {
                label: t("conversation.toolbar.sort.started"),
                value: "started",
              },
              { label: t("toolbar.sort.name"), value: "title" },
              {
                label: t("conversation.toolbar.sort.turnCount"),
                value: "turn-count",
              },
            ]}
            value={sessionSortBy}
          />
        ),
      },
      {
        id: "sort-direction",
        overflowGroup: "sort",
        overflowPriority: 30,
        render: () => (
          <ToolbarSortDirectionButton
            direction={sessionSortDirection}
            label={t("toolbar.sort.direction.label")}
            onClick={() =>
              setSessionSortDirection(
                sessionSortDirection === "desc" ? "asc" : "desc",
              )
            }
            title={t(
              sessionSortDirection === "desc"
                ? "toolbar.sort.direction.descTitle"
                : "toolbar.sort.direction.ascTitle",
            )}
          />
        ),
      },
    ];

    if (showSkillFilter && availableSkills.length > 0) {
      items.push({
        id: "skill-filter",
        activeCount: selectedSkillIds.length,
        overflowPriority: 20,
        render: () => (
          <SkillFilterDropdown
            onClear={clearSkillFilters}
            onOpenSkillInvocations={onOpenSkillInvocations}
            onToggleSkill={toggleSkillFilter}
            selectedSkillIds={selectedSkillIds}
            skills={availableSkills}
            t={t}
          />
        ),
      });
    }

    if (availableModelTags.length > 0) {
      items.push({
        id: "model-tag-filter",
        activeCount: selectedModelTagIds.length,
        overflowPriority: 25,
        render: () => (
          <ModelTagFilterDropdown
            onClear={clearModelTagFilters}
            onManageModelTags={onManageModelTags}
            onToggleTag={toggleModelTagFilter}
            selectedTagIds={selectedModelTagIds}
            t={t}
            tags={availableModelTags}
          />
        ),
      });
    }

    return items;
  }, [
    availableModelTags,
    availableSkills,
    clearModelTagFilters,
    clearSkillFilters,
    onManageModelTags,
    onOpenSkillInvocations,
    selectedModelTagIds,
    selectedSkillIds,
    sessionSortBy,
    sessionSortDirection,
    setSessionSortBy,
    setSessionSortDirection,
    showSkillFilter,
    t,
    toggleModelTagFilter,
    toggleSkillFilter,
  ]);
}
