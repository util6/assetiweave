import { RefreshCw, Wrench } from "lucide-react";
import { useMemo } from "react";
import type { Translator } from "../../../i18n/I18nProvider";
import type { SkillInvocationOverviewFilter } from "../../../types/skillInvocations";
import {
  DataToolbar,
  DebouncedToolbarSearch,
  ToolbarActionButton,
  ToolbarCluster,
} from "../../common/DataToolbar";
import { PillTabs } from "../../common/PillTabs";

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
  const filterItems = useMemo(
    () => [
      { id: "all", label: t("conversation.skillInvocations.filterAll") },
      { id: "invoked", label: t("conversation.skillInvocations.filterInvoked") },
      { id: "unused", label: t("conversation.skillInvocations.filterUnused") },
      {
        id: "needs_remapping",
        label: t("conversation.skillInvocations.filterRemapping"),
      },
    ],
    [t],
  );

  return (
    <DataToolbar
      actions={
        <ToolbarCluster ariaLabel={t("conversation.skillInvocations.sessionsColumnTitle")}>
          <DebouncedToolbarSearch
            className="w-48 min-w-0 sm:w-56"
            commitDelayMs={250}
            onChange={onSessionQueryChange}
            placeholder={t(
              "conversation.skillInvocations.sessionSearchPlaceholder",
            )}
            submitLabel={t("conversation.toolbar.searchSubmit")}
            value={sessionQuery}
          />
          {savedRemappingsCount > 0 ? (
            <ToolbarActionButton
              icon={<Wrench className="size-3.5" />}
              label={t("conversation.skillRemap.manageAction", {
                count: savedRemappingsCount,
              })}
              onClick={onOpenRemappings}
              text={t("conversation.skillRemap.manageAction", {
                count: savedRemappingsCount,
              })}
            />
          ) : null}
          <ToolbarActionButton
            disabled={isBackfillRunning}
            icon={
              <RefreshCw
                className={`size-3.5 ${isBackfillRunning ? "animate-spin" : ""}`}
              />
            }
            label={t("conversation.skillInvocations.backfillAction")}
            onClick={onStartBackfill}
            text={t("conversation.skillInvocations.backfillAction")}
          />
        </ToolbarCluster>
      }
      ariaLabel={t("conversation.skillInvocations.title")}
      leading={
        <ToolbarCluster ariaLabel={t("conversation.skillInvocations.skillsColumnTitle")}>
          <PillTabs
            activeId={filter}
            ariaLabel={t("conversation.skillInvocations.filterAll")}
            items={filterItems}
            onSelect={(nextId) =>
              onFilterChange(nextId as SkillInvocationOverviewFilter)
            }
            size="sm"
          />
          <DebouncedToolbarSearch
            className="w-48 min-w-0 sm:w-56"
            commitDelayMs={250}
            onChange={onQueryChange}
            placeholder={t("conversation.skillInvocations.searchPlaceholder")}
            submitLabel={t("conversation.toolbar.searchSubmit")}
            value={query}
          />
        </ToolbarCluster>
      }
    />
  );
}
