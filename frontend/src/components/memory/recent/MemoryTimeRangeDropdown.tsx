import clsx from "clsx";
import { Calendar, ChevronDown, ChevronLeft, ChevronRight } from "lucide-react";
import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { createPortal } from "react-dom";
import type { Translator } from "../../../i18n/I18nProvider";
import { toolbarSurfaceRecipe } from "../../../theme/recipes";
import { PillTabs, type PillTabItem } from "../../common/PillTabs";
import { TruncatedText } from "../../foundation/TruncatedText";
import { Button } from "../../ui/button";
import type { MemoryTimeRangeSelection, TimeRangePreset } from "./recentModel";

export interface MemoryTimeRangeDropdownProps {
  onChange: (next: MemoryTimeRangeSelection) => void;
  t: Translator;
  value: MemoryTimeRangeSelection;
}

type PresetTabId = Exclude<TimeRangePreset, "custom">;

interface CalendarDay {
  date: Date;
  dateStr: string;
  isCurrentMonth: boolean;
  isToday: boolean;
}

const POPOVER_WIDTH = 320;
const VIEWPORT_PADDING = 12;
const SIDE_OFFSET = 8;

function toDateString(d: Date): string {
  const year = d.getFullYear();
  const month = String(d.getMonth() + 1).padStart(2, "0");
  const day = String(d.getDate()).padStart(2, "0");
  return `${year}-${month}-${day}`;
}

function parseDateString(str?: string | null): Date | null {
  if (!str) return null;
  const parts = str.split("-").map(Number);
  if (
    parts.length !== 3 ||
    Number.isNaN(parts[0]) ||
    Number.isNaN(parts[1]) ||
    Number.isNaN(parts[2])
  ) {
    return null;
  }
  return new Date(parts[0], parts[1] - 1, parts[2]);
}

function computePopoverPosition(
  rect: DOMRect,
  viewportWidth: number,
  viewportHeight: number,
  popoverHeight: number,
): { left: number; top: number } {
  const maxLeft = Math.max(
    VIEWPORT_PADDING,
    viewportWidth - POPOVER_WIDTH - VIEWPORT_PADDING,
  );
  const left = Math.min(Math.max(VIEWPORT_PADDING, rect.left), maxLeft);

  let top = Math.max(VIEWPORT_PADDING, rect.bottom + SIDE_OFFSET);
  if (
    popoverHeight > 0 &&
    top + popoverHeight > viewportHeight - VIEWPORT_PADDING &&
    rect.top - SIDE_OFFSET - popoverHeight >= VIEWPORT_PADDING
  ) {
    top = rect.top - SIDE_OFFSET - popoverHeight;
  }

  return { left, top };
}

export function MemoryTimeRangeDropdown({
  onChange,
  t,
  value,
}: MemoryTimeRangeDropdownProps) {
  const [open, setOpen] = useState(false);
  const triggerRef = useRef<HTMLButtonElement | null>(null);
  const popoverRef = useRef<HTMLDivElement | null>(null);
  const [position, setPosition] = useState({
    left: VIEWPORT_PADDING,
    top: VIEWPORT_PADDING,
  });

  const initialDate =
    parseDateString(value.endDate) ??
    parseDateString(value.startDate) ??
    new Date();
  const [viewYear, setViewYear] = useState<number>(initialDate.getFullYear());
  const [viewMonth, setViewMonth] = useState<number>(initialDate.getMonth());
  const [pendingStart, setPendingStart] = useState<string | null>(null);
  const [hoverDate, setHoverDate] = useState<string | null>(null);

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

  const weekHeaders = useMemo(
    () => t("memory.recent.dateRangeWeekdays").split(","),
    [t],
  );

  const updatePosition = useCallback(() => {
    if (!triggerRef.current || typeof window === "undefined") {
      return;
    }
    const rect = triggerRef.current.getBoundingClientRect();
    const popoverHeight =
      popoverRef.current?.getBoundingClientRect().height ?? 0;
    setPosition(
      computePopoverPosition(
        rect,
        window.innerWidth,
        window.innerHeight,
        popoverHeight,
      ),
    );
  }, []);

  useEffect(() => {
    if (!open) return;
    const active =
      parseDateString(value.startDate) ??
      parseDateString(value.endDate) ??
      new Date();
    setViewYear(active.getFullYear());
    setViewMonth(active.getMonth());
    setPendingStart(null);
    setHoverDate(null);
  }, [open, value.endDate, value.startDate]);

  useLayoutEffect(() => {
    if (!open) return;
    updatePosition();
  }, [open, updatePosition, viewMonth, viewYear]);

  useEffect(() => {
    if (!open) return;

    const handleMouseDown = (event: MouseEvent) => {
      const target = event.target as Node | null;
      if (
        (triggerRef.current && triggerRef.current.contains(target)) ||
        (popoverRef.current && popoverRef.current.contains(target))
      ) {
        return;
      }
      setOpen(false);
    };

    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        setOpen(false);
        triggerRef.current?.focus();
      }
    };

    const handleViewportChange = (event: Event) => {
      if (
        event.type === "scroll" &&
        popoverRef.current &&
        event.target instanceof Node &&
        popoverRef.current.contains(event.target)
      ) {
        return;
      }
      updatePosition();
    };

    document.addEventListener("mousedown", handleMouseDown);
    document.addEventListener("keydown", handleKeyDown);
    window.addEventListener("resize", handleViewportChange);
    window.addEventListener("scroll", handleViewportChange, true);

    return () => {
      document.removeEventListener("mousedown", handleMouseDown);
      document.removeEventListener("keydown", handleKeyDown);
      window.removeEventListener("resize", handleViewportChange);
      window.removeEventListener("scroll", handleViewportChange, true);
    };
  }, [open, updatePosition]);

  const days: CalendarDay[] = useMemo(() => {
    const result: CalendarDay[] = [];
    const firstDayOfMonth = new Date(viewYear, viewMonth, 1);
    const lastDayOfMonth = new Date(viewYear, viewMonth + 1, 0);
    const todayStr = toDateString(new Date());

    let startDayOfWeek = firstDayOfMonth.getDay() - 1;
    if (startDayOfWeek === -1) startDayOfWeek = 6;

    for (let i = startDayOfWeek - 1; i >= 0; i--) {
      const d = new Date(viewYear, viewMonth, -i);
      const dateStr = toDateString(d);
      result.push({
        date: d,
        dateStr,
        isCurrentMonth: false,
        isToday: dateStr === todayStr,
      });
    }

    for (let i = 1; i <= lastDayOfMonth.getDate(); i++) {
      const d = new Date(viewYear, viewMonth, i);
      const dateStr = toDateString(d);
      result.push({
        date: d,
        dateStr,
        isCurrentMonth: true,
        isToday: dateStr === todayStr,
      });
    }

    const remaining = 42 - result.length;
    for (let i = 1; i <= remaining; i++) {
      const d = new Date(viewYear, viewMonth + 1, i);
      const dateStr = toDateString(d);
      result.push({
        date: d,
        dateStr,
        isCurrentMonth: false,
        isToday: dateStr === todayStr,
      });
    }

    return result;
  }, [viewMonth, viewYear]);

  const handlePrevMonth = () => {
    if (viewMonth === 0) {
      setViewYear((y) => y - 1);
      setViewMonth(11);
    } else {
      setViewMonth((m) => m - 1);
    }
  };

  const handleNextMonth = () => {
    if (viewMonth === 11) {
      setViewYear((y) => y + 1);
      setViewMonth(0);
    } else {
      setViewMonth((m) => m + 1);
    }
  };

  const handleDayClick = (dayStr: string) => {
    if (!pendingStart) {
      setPendingStart(dayStr);
      return;
    }
    let start = pendingStart;
    let end = dayStr;
    if (start > end) {
      [start, end] = [end, start];
    }
    onChange({
      preset: "custom",
      startDate: start,
      endDate: end,
    });
    setPendingStart(null);
    setOpen(false);
  };

  const handleApplyPreset = (daysAgo: number) => {
    const today = new Date();
    const end = toDateString(today);
    const start = new Date(today);
    start.setDate(today.getDate() - (daysAgo - 1));
    onChange({
      preset: "custom",
      startDate: toDateString(start),
      endDate: end,
    });
    setOpen(false);
  };

  const handleApplyThisMonth = () => {
    const today = new Date();
    const start = new Date(today.getFullYear(), today.getMonth(), 1);
    onChange({
      preset: "custom",
      startDate: toDateString(start),
      endDate: toDateString(today),
    });
    setOpen(false);
  };

  const handleClearCustom = () => {
    onChange({
      preset: "48h",
      startDate: null,
      endDate: null,
    });
    setPendingStart(null);
    setOpen(false);
  };

  const effectiveStart = pendingStart || value.startDate;
  const effectiveEnd = pendingStart ? hoverDate || pendingStart : value.endDate;

  const normalizedRange = useMemo(() => {
    if (!effectiveStart || !effectiveEnd) return null;
    return effectiveStart <= effectiveEnd
      ? { start: effectiveStart, end: effectiveEnd }
      : { start: effectiveEnd, end: effectiveStart };
  }, [effectiveEnd, effectiveStart]);

  const isCustomActive =
    value.preset === "custom" && Boolean(value.startDate || value.endDate);

  const triggerLabel = useMemo(() => {
    if (value.preset === "custom") {
      if (value.startDate && value.endDate) {
        return `${value.startDate} ~ ${value.endDate}`;
      }
      if (value.startDate) {
        return t("memory.recent.dateRangeFrom", { date: value.startDate });
      }
      if (value.endDate) {
        return value.endDate;
      }
    }
    if (value.preset === "all") {
      return t("memory.recent.timeRangeAll");
    }
    return value.preset;
  }, [t, value.endDate, value.preset, value.startDate]);

  const popoverNode = open ? (
    <div
      aria-label={t("memory.recent.windowAria")}
      className="ui-menu fixed z-[100] w-[320px] rounded-2xl border border-theme-card-border/80 bg-theme-card/95 p-3.5 text-theme-control-fg shadow-[var(--theme-shadow-modal),inset_0_1px_0_rgb(var(--theme-inset-highlight)/0.18)] backdrop-blur-xl"
      data-testid="memory-time-range-popover"
      ref={popoverRef}
      role="dialog"
      style={{ left: position.left, top: position.top }}
    >
      <div className="mb-2 text-caption font-medium text-on-surface-variant">
        {t("memory.recent.windowLabel")}
      </div>
      <PillTabs<TimeRangePreset>
        activeId={value.preset}
        ariaLabel={t("memory.recent.windowAria")}
        fullWidth
        items={presetItems}
        onSelect={(preset) => {
          if (preset === "custom") return;
          onChange({
            preset,
            startDate: null,
            endDate: null,
          });
          setOpen(false);
        }}
        size="sm"
      />

      <div className="my-3 h-px bg-theme-control-border/60" />

      <div className="mb-2.5 flex items-center justify-between gap-2">
        <span className="text-caption font-medium text-on-surface-variant">
          {t("memory.recent.dateRangePlaceholder")}
        </span>
        {isCustomActive && (
          <Button
            className="h-7 rounded-full px-2.5 text-caption"
            onClick={handleClearCustom}
            size="sm"
            type="button"
            variant="ghost"
          >
            {t("memory.recent.dateRangeClear")}
          </Button>
        )}
      </div>

      <div className="mb-2.5 flex items-center justify-between">
        <Button
          aria-label={t("memory.recent.dateRangePrevMonth")}
          className="size-7 rounded-xl"
          onClick={handlePrevMonth}
          size="icon-sm"
          type="button"
          variant="outline"
        >
          <ChevronLeft className="size-4" />
        </Button>
        <span className="text-body-sm font-semibold text-on-surface">
          {t("memory.recent.dateRangeMonthTitle", {
            year: viewYear,
            month: viewMonth + 1,
          })}
        </span>
        <Button
          aria-label={t("memory.recent.dateRangeNextMonth")}
          className="size-7 rounded-xl"
          onClick={handleNextMonth}
          size="icon-sm"
          type="button"
          variant="outline"
        >
          <ChevronRight className="size-4" />
        </Button>
      </div>

      <div className="mb-1 grid grid-cols-7 text-center">
        {weekHeaders.map((weekday) => (
          <div
            className="py-1 text-caption font-medium text-on-surface-variant/70"
            key={weekday}
          >
            {weekday}
          </div>
        ))}
      </div>

      <div className="grid grid-cols-7 gap-y-1">
        {days.map((day) => {
          const isStart = normalizedRange?.start === day.dateStr;
          const isEnd = normalizedRange?.end === day.dateStr;
          const isInside =
            normalizedRange &&
            day.dateStr > normalizedRange.start &&
            day.dateStr < normalizedRange.end;
          const isSelectedEdge = isStart || isEnd;

          return (
            <div
              className={clsx(
                "relative flex h-8 items-center justify-center",
                isInside && "bg-primary/10",
                isStart &&
                  normalizedRange?.start !== normalizedRange?.end &&
                  "rounded-l-xl bg-primary/10",
                isEnd &&
                  normalizedRange?.start !== normalizedRange?.end &&
                  "rounded-r-xl bg-primary/10",
              )}
              key={day.dateStr}
            >
              <Button
                className={clsx(
                  "h-7 w-7 rounded-xl p-0 text-body-sm font-normal",
                  !isSelectedEdge &&
                    (day.isCurrentMonth
                      ? "text-on-surface"
                      : "text-on-surface-variant/40"),
                  day.isToday &&
                    !isSelectedEdge &&
                    "border border-primary/40 font-semibold",
                  isSelectedEdge && "font-semibold",
                )}
                onClick={() => handleDayClick(day.dateStr)}
                onMouseEnter={() => {
                  if (pendingStart) {
                    setHoverDate(day.dateStr);
                  }
                }}
                size="icon-sm"
                type="button"
                variant={isSelectedEdge ? "default" : "ghost"}
              >
                {day.date.getDate()}
              </Button>
            </div>
          );
        })}
      </div>

      <div className="mt-3 flex flex-wrap items-center gap-1.5 border-t border-theme-card-border/60 pt-3">
        <Button
          className="h-7 rounded-full px-2.5 text-caption"
          onClick={() => handleApplyPreset(1)}
          size="sm"
          type="button"
          variant="outline"
        >
          {t("memory.recent.dateRangePresetToday")}
        </Button>
        <Button
          className="h-7 rounded-full px-2.5 text-caption"
          onClick={() => handleApplyPreset(7)}
          size="sm"
          type="button"
          variant="outline"
        >
          {t("memory.recent.dateRangePreset7d")}
        </Button>
        <Button
          className="h-7 rounded-full px-2.5 text-caption"
          onClick={() => handleApplyPreset(30)}
          size="sm"
          type="button"
          variant="outline"
        >
          {t("memory.recent.dateRangePreset30d")}
        </Button>
        <Button
          className="h-7 rounded-full px-2.5 text-caption"
          onClick={handleApplyThisMonth}
          size="sm"
          type="button"
          variant="outline"
        >
          {t("memory.recent.dateRangePresetThisMonth")}
        </Button>
      </div>
    </div>
  ) : null;

  return (
    <>
      <Button
        aria-expanded={open}
        aria-haspopup="dialog"
        aria-label={t("memory.recent.windowAria")}
        className={toolbarSurfaceRecipe({
          tone: open || isCustomActive ? "active" : "neutral",
          className: "h-10 max-w-[14rem] gap-1.5 px-2.5",
        })}
        data-testid="memory-time-range-trigger"
        data-toolbar-control="dropdown"
        onClick={() => setOpen((prev) => !prev)}
        ref={triggerRef}
        type="button"
        variant="ghost"
      >
        <Calendar className="shrink-0" size={14} />
        <TruncatedText>{triggerLabel}</TruncatedText>
        <ChevronDown
          className={clsx(
            "shrink-0 transition-transform",
            open && "rotate-180",
          )}
          size={15}
        />
      </Button>
      {popoverNode && typeof document !== "undefined"
        ? createPortal(popoverNode, document.body)
        : popoverNode}
    </>
  );
}
