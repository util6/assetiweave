import { Filter, RefreshCw, Wrench } from "lucide-react";
import { useMemo } from "react";
import type { Translator } from "../../../i18n/I18nProvider";
import type { SkillInvocationOverviewFilter } from "../../../types/skillInvocations";
import {
  DebouncedToolbarSearch,
  ResponsiveDataToolbar,
  ToolbarSingleSelectDropdown,
  useToolbarLayout,
  type ResponsiveToolbarActionItem,
  type ResponsiveToolbarControlItem,
  type ToolbarSelectOption,
} from "../../common/DataToolbar";

export interface SkillInvocationsToolbarProps {
  filter: SkillInvocationOverviewFilter;
  isBackfillRunning: boolean;
  onFilterChange: (next: SkillInvocationOverviewFilter) => void;
  onOpenRemappings: () => void;
  onQueryChange: (next: string) => void;
  onSessionQueryChange: (next: string) => void;
  onStartBackfill: () => void;
  query: string;
  savedRemappingsCount: number;
  sessionQuery: string;
  t: Translator;
}

function SessionSearchControl({
  onChange,
  t,
  value,
}: {
  onChange: (next: string) => void;
  t: Translator;
  value: string;
}) {
  const { containerWidth } = useToolbarLayout();
  const mode =
    containerWidth !== null && containerWidth < 960 ? "button" : "compact";
  return (
    <DebouncedToolbarSearch
      ariaLabel={t("conversation.skillInvocations.sessionSearchPlaceholder")}
      commitDelayMs={250}
      labels={{
        activeTooltip: (label, activeQuery) =>
          t("toolbar.search.activeTooltip", { label, query: activeQuery }),
        clear: t("toolbar.search.clear"),
        popoverHint: t("toolbar.search.popoverHint"),
      }}
      mode={mode}
      onChange={onChange}
      placeholder={t("conversation.skillInvocations.sessionSearchPlaceholder")}
      submitLabel={t("conversation.toolbar.searchSubmit")}
      value={value}
    />
  );
}

export function SkillInvocationsToolbar({
  filter,
  isBackfillRunning,
  onFilterChange,
  onOpenRemappings,
  onQueryChange,
  onSessionQueryChange,
  onStartBackfill,
  query,
  savedRemappingsCount,
  sessionQuery,
  t,
}: SkillInvocationsToolbarProps) {
  const filterOptions = useMemo<
    ToolbarSelectOption<SkillInvocationOverviewFilter>[]
  >(
    () => [
      { value: "all", label: t("conversation.skillInvocations.filterAll") },
      {
        value: "invoked",
        label: t("conversation.skillInvocations.filterInvoked"),
      },
      {
        value: "unused",
        label: t("conversation.skillInvocations.filterUnused"),
      },
      {
        value: "needs_remapping",
        label: t("conversation.skillInvocations.filterRemapping"),
      },
    ],
    [t],
  );

  const controls = useMemo<ResponsiveToolbarControlItem[]>(
    () => [
      {
        id: "filter",
        activeCount: filter !== "all" ? 1 : 0,
        overflowPriority: 10,
        render: () => (
          <ToolbarSingleSelectDropdown<SkillInvocationOverviewFilter>
            active={filter !== "all"}
            ariaLabel={t("conversation.skillInvocations.filterAll")}
            icon={<Filter aria-hidden className="size-3.5" />}
            onChange={onFilterChange}
            options={filterOptions}
            value={filter}
          />
        ),
      },
      {
        id: "session-search",
        estimatedWidth: 168,
        overflowPriority: 25,
        render: () => (
          <SessionSearchControl
            onChange={onSessionQueryChange}
            t={t}
            value={sessionQuery}
          />
        ),
      },
    ],
    [
      filter,
      filterOptions,
      onFilterChange,
      onSessionQueryChange,
      sessionQuery,
      t,
    ],
  );

  const actions = useMemo<ResponsiveToolbarActionItem[]>(() => {
    const items: ResponsiveToolbarActionItem[] = [
      {
        id: "backfill",
        disabled: isBackfillRunning,
        icon: (
          <RefreshCw
            className={`size-3.5 ${isBackfillRunning ? "animate-spin" : ""}`}
          />
        ),
        label: t("conversation.skillInvocations.backfillAction"),
        onClick: onStartBackfill,
        role: "direct",
        text: t("conversation.skillInvocations.backfillAction"),
      },
    ];
    if (savedRemappingsCount > 0) {
      items.push({
        id: "manage-remappings",
        icon: <Wrench className="size-3.5" />,
        label: t("conversation.skillRemap.manageAction", {
          count: savedRemappingsCount,
        }),
        onClick: onOpenRemappings,
        role: "dialog",
        text: t("conversation.skillRemap.manageAction", {
          count: savedRemappingsCount,
        }),
      });
    }
    return items;
  }, [
    isBackfillRunning,
    onOpenRemappings,
    onStartBackfill,
    savedRemappingsCount,
    t,
  ]);

  return (
    <ResponsiveDataToolbar
      actions={actions}
      ariaLabel={t("conversation.skillInvocations.title")}
      controls={controls}
      overflowLabels={{
        actionsSection: t("toolbar.overflow.actionsSection"),
        controlsSection: t("toolbar.overflow.controlsSection"),
        more: t("toolbar.overflow.more"),
        moreWithActiveFilters: (count) =>
          t("toolbar.overflow.moreWithActiveFilters", { count }),
      }}
      search={{
        commitDelayMs: 250,
        labels: {
          activeTooltip: (label, activeQuery) =>
            t("toolbar.search.activeTooltip", { label, query: activeQuery }),
          clear: t("toolbar.search.clear"),
          popoverHint: t("toolbar.search.popoverHint"),
        },
        onChange: onQueryChange,
        placeholder: t("conversation.skillInvocations.searchPlaceholder"),
        submitLabel: t("conversation.toolbar.searchSubmit"),
        value: query,
      }}
    />
  );
}
