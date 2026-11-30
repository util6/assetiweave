import { cn } from "@/lib/utils";
import type { Translator } from "../../i18n/I18nProvider";

export interface SessionTurnTagFilterEntry {
  id: string;
  name: string;
  count: number;
}

const ALL_CAPSULE_ID = "all";

function FilterCapsule({
  active,
  label,
  onSelect,
}: {
  active: boolean;
  label: string;
  onSelect: () => void;
}) {
  return (
    <button
      aria-pressed={active}
      className={cn(
        "inline-flex h-7 shrink-0 items-center rounded-full border px-2.5 text-caption font-medium whitespace-nowrap transition-[background-color,border-color,color,box-shadow] duration-200 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary-strong/55",
        active
          ? "border-primary/35 bg-primary/12 text-primary shadow-[inset_0_1px_0_rgb(var(--theme-inset-highlight)/0.16)]"
          : "border-theme-control-border/70 bg-theme-control/55 text-on-surface-variant hover:bg-theme-control-hover hover:text-on-surface",
      )}
      onClick={onSelect}
      type="button"
    >
      {label}
    </button>
  );
}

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
  return (
    <div
      aria-label={t("conversation.turnSidebar.tagFilterAria")}
      className="flex flex-wrap items-center gap-1 border-b border-theme-card-border/45 px-4 py-2"
      role="group"
    >
      <FilterCapsule
        active={selectedId === ALL_CAPSULE_ID}
        label={t("conversation.turnSidebar.tagFilterAll", { count: totalCount })}
        onSelect={() => onSelect(ALL_CAPSULE_ID)}
      />
      {entries.map((entry) => (
        <FilterCapsule
          active={selectedId === entry.id}
          key={entry.id}
          label={t("conversation.turnSidebar.tagFilterItem", {
            tag: entry.name,
            count: entry.count,
          })}
          onSelect={() => onSelect(entry.id)}
        />
      ))}
    </div>
  );
}
