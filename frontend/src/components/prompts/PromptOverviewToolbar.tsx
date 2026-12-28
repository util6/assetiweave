import { ArrowDownWideNarrow, Plus, Tag } from "lucide-react";
import { useMemo } from "react";
import { useI18n } from "../../i18n/I18nProvider";
import type { PromptSortMode } from "../../store/ui/promptsUiStore";
import {
  ResponsiveDataToolbar,
  ToolbarMultiSelectDropdown,
  ToolbarSingleSelectDropdown,
  ToolbarSortDirectionButton,
  type ResponsiveToolbarActionItem,
  type ResponsiveToolbarControlItem,
  type ToolbarSelectOption,
} from "../common/DataToolbar";

export const PROMPT_SEARCH_COMMIT_DELAY_MS = 700;

type PromptTagGroupId = string;

export interface PromptOverviewToolbarProps {
  onCreateNew: () => void;
  onQueryChange: (value: string) => void;
  onSortDirectionChange: (direction: "asc" | "desc") => void;
  onSortModeChange: (mode: PromptSortMode) => void;
  onTagGroupClear: () => void;
  onTagGroupToggle: (groupId: PromptTagGroupId) => void;
  query: string;
  selectedTagGroups: PromptTagGroupId[];
  sortDirection: "asc" | "desc";
  sortMode: PromptSortMode;
  tagGroupOptions: ToolbarSelectOption<PromptTagGroupId>[];
}

export function PromptOverviewToolbar({
  onCreateNew,
  onQueryChange,
  onSortDirectionChange,
  onSortModeChange,
  onTagGroupClear,
  onTagGroupToggle,
  query,
  selectedTagGroups,
  sortDirection,
  sortMode,
  tagGroupOptions,
}: PromptOverviewToolbarProps) {
  const { t } = useI18n();

  const controls = useMemo<ResponsiveToolbarControlItem[]>(
    () => [
      {
        id: "tag-filter",
        activeCount: selectedTagGroups.length,
        overflowPriority: 10,
        render: () => (
          <ToolbarMultiSelectDropdown
            allLabel={t("prompt.tags.all")}
            ariaLabel={t("toolbar.filter.tag")}
            clearLabel={t("toolbar.filter.clear")}
            emptyLabel={t("toolbar.filter.empty")}
            icon={<Tag size={15} />}
            label={t("toolbar.filter.tag")}
            onClear={onTagGroupClear}
            onToggleValue={onTagGroupToggle}
            options={tagGroupOptions}
            selectedValues={selectedTagGroups}
          />
        ),
      },
      {
        id: "sort",
        overflowGroup: "sort",
        overflowPriority: 30,
        render: () => (
          <ToolbarSingleSelectDropdown
            ariaLabel={t("toolbar.sort.label")}
            icon={<ArrowDownWideNarrow size={15} />}
            onChange={onSortModeChange}
            options={[
              { label: t("toolbar.sort.updatedAt"), value: "updated" },
              { label: t("toolbar.sort.createdAt"), value: "created" },
              { label: t("toolbar.sort.name"), value: "title" },
              {
                label: t("prompt.toolbar.sort.copyCount"),
                value: "copy-count",
              },
            ]}
            value={sortMode}
          />
        ),
      },
      {
        id: "sort-direction",
        overflowGroup: "sort",
        overflowPriority: 30,
        render: () => (
          <ToolbarSortDirectionButton
            direction={sortDirection}
            label={t("toolbar.sort.direction.label")}
            onClick={() =>
              onSortDirectionChange(sortDirection === "desc" ? "asc" : "desc")
            }
            title={t(
              sortDirection === "desc"
                ? "toolbar.sort.direction.descTitle"
                : "toolbar.sort.direction.ascTitle",
            )}
          />
        ),
      },
    ],
    [
      onSortDirectionChange,
      onSortModeChange,
      onTagGroupClear,
      onTagGroupToggle,
      selectedTagGroups,
      sortDirection,
      sortMode,
      t,
      tagGroupOptions,
    ],
  );

  const actions = useMemo<ResponsiveToolbarActionItem[]>(
    () => [
      {
        id: "create-new",
        icon: <Plus size={17} />,
        label: t("prompt.action.new"),
        onClick: onCreateNew,
        primary: true,
        role: "primary",
        text: t("prompt.action.new"),
      },
    ],
    [onCreateNew, t],
  );

  return (
    <ResponsiveDataToolbar
      actions={actions}
      ariaLabel={t("prompt.page.title")}
      compact
      controls={controls}
      overflowLabels={{
        actionsSection: t("toolbar.overflow.actionsSection"),
        controlsSection: t("toolbar.overflow.controlsSection"),
        more: t("toolbar.overflow.more"),
        moreWithActiveFilters: (count) =>
          t("toolbar.overflow.moreWithActiveFilters", { count }),
      }}
      search={{
        ariaLabel: t("prompt.search.label"),
        commitDelayMs: PROMPT_SEARCH_COMMIT_DELAY_MS,
        labels: {
          activeTooltip: (label, activeQuery) =>
            t("toolbar.search.activeTooltip", { label, query: activeQuery }),
          clear: t("toolbar.search.clear"),
          popoverHint: t("toolbar.search.popoverHint"),
        },
        onChange: onQueryChange,
        placeholder: t("prompt.search.placeholder"),
        submitLabel: t("prompt.search.submit"),
        value: query,
      }}
      sticky
      stickyBleed
    />
  );
}
