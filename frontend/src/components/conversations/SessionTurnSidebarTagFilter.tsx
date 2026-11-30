import { PillTabs, type PillTabItem } from "../common/PillTabs";
import type { Translator } from "../../i18n/I18nProvider";

export interface SessionTurnTagFilterEntry {
  id: string;
  name: string;
  count: number;
}

const ALL_CAPSULE_ID = "all";

export function SessionTurnSidebarTagFilter({
  entries,
  onSelect,
  selectedId,
  t,
  totalCount,
}: {
  entries: readonly SessionTurnTagFilterEntry[];
  onSelect: (id: string) => void;
  selectedId: string;
  t: Translator;
  totalCount: number;
}) {
  const items: PillTabItem[] = [
    {
      id: ALL_CAPSULE_ID,
      label: t("conversation.turnSidebar.tagFilterAll", { count: totalCount }),
    },
    ...entries.map((entry) => ({
      id: entry.id,
      label: t("conversation.turnSidebar.tagFilterItem", {
        tag: entry.name,
        count: entry.count,
      }),
    })),
  ];

  return (
    <div
      aria-label={t("conversation.turnSidebar.tagFilterAria")}
      className="border-b border-theme-card-border/45 px-4 py-2"
      role="group"
    >
      <PillTabs
        activeId={selectedId}
        items={items}
        onSelect={(id) => onSelect(id)}
        size="sm"
      />
    </div>
  );
}
