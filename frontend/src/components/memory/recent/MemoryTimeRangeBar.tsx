import { useMemo } from "react";
import type { Translator } from "../../../i18n/I18nProvider";
import { PillTabs, type PillTabItem } from "../../common/PillTabs";
import { DateRangePicker } from "../../conversations/usage/DateRangePicker";
import type {
  MemoryTimeRangeSelection,
  TimeRangePreset,
} from "./recentModel";

export interface MemoryTimeRangeBarProps {
  onChange: (next: MemoryTimeRangeSelection) => void;
  t: Translator;
  value: MemoryTimeRangeSelection;
}

type PresetTabId = Exclude<TimeRangePreset, "custom">;

export function MemoryTimeRangeBar({
  onChange,
  t,
  value,
}: MemoryTimeRangeBarProps) {
  const presetItems = useMemo<PillTabItem<PresetTabId>[]>(
    () => [
      { id: "24h", label: "24h" },
      { id: "48h", label: "48h" },
      { id: "7d", label: "7d" },
      { id: "30d", label: "30d" },
      { id: "all", label: t("memory.recent.timeRangeAll") },
    ],
    [t],
  );

  return (
    <div
      aria-label={t("memory.recent.windowAria")}
      className="flex flex-wrap items-center gap-2"
      data-testid="memory-time-range-bar"
    >
      <PillTabs
        activeId={value.preset}
        ariaLabel={t("memory.recent.windowAria")}
        items={presetItems}
        onSelect={(preset) =>
          onChange({
            preset,
            startDate: null,
            endDate: null,
          })
        }
        size="sm"
      />
      <DateRangePicker
        endDate={value.endDate}
        onChange={(startDate, endDate) => {
          if (startDate && endDate) {
            onChange({
              preset: "custom",
              startDate,
              endDate,
            });
          } else {
            onChange({
              preset: "48h",
              startDate: null,
              endDate: null,
            });
          }
        }}
        placeholder={t("memory.recent.dateRangePlaceholder")}
        startDate={value.startDate}
      />
    </div>
  );
}
