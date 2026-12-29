import { useMemo, useState } from "react";
import { ChevronDown, ChevronRight, ListTodo, Trash2 } from "lucide-react";
import clsx from "clsx";
import { ToolbarSearch } from "../common/DataToolbar";
import { TruncatedText } from "../foundation/TruncatedText";
import { Button } from "../ui/button";
import { useI18n } from "../../i18n/I18nProvider";
import { isActiveTaskState, type TaskView } from "../../types/taskCenter";
import {
  ProgressFill,
  TaskKindIcon,
  TaskStateBadge,
  calculateProgressPercent,
  formatTaskCategoryLabel,
  formatTimeShort,
  type TaskLabelTranslator,
} from "./taskPresentation";
import { parseAdapterStageId } from "./taskTopology";

export type TaskQueueGroupId = "running" | "queued" | "finished";

export interface TaskCenterQueueProps {
  actionBusy: boolean;
  onClearTerminal: () => void;
  onSelect: (taskId: string) => void;
  selectedTaskId: string | null;
  tasks: TaskView[];
}

interface TaskQueueGroup {
  id: TaskQueueGroupId;
  tasks: TaskView[];
}

function toTimestamp(value?: string | null): number {
  if (!value) return Number.NaN;
  const ms = new Date(value).getTime();
  return Number.isFinite(ms) ? ms : Number.NaN;
}

/** 异常任务：失败、部分成功或带失败记录。 */
export function isAttentionTask(task: TaskView): boolean {
  if (task.state === "failed" || task.outcome === "failure") return true;
  if (task.outcome === "partial_success") return true;
  return (task.failures?.length ?? 0) > 0;
}

function isRunningTask(task: TaskView): boolean {
  return task.state === "running" || task.state === "cancelling";
}

function isQueuedTask(task: TaskView): boolean {
  return task.state === "pending";
}

function isFinishedTask(task: TaskView): boolean {
  return !isActiveTaskState(task.state);
}

function compareByStartedAtAsc(a: TaskView, b: TaskView): number {
  const aMs = toTimestamp(a.startedAt ?? a.started_at);
  const bMs = toTimestamp(b.startedAt ?? b.started_at);
  if (Number.isFinite(aMs) && Number.isFinite(bMs) && aMs !== bMs) {
    return aMs - bMs;
  }
  if (Number.isFinite(aMs) !== Number.isFinite(bMs)) {
    return Number.isFinite(aMs) ? -1 : 1;
  }
  return a.id.localeCompare(b.id);
}

function readStageLabelHints(metadata?: Record<string, unknown> | null) {
  if (!metadata || typeof metadata !== "object") return [];
  const hints: string[] = [];
  for (const key of ["laneLabel", "lane_label", "groupKey", "group_key"]) {
    const val = metadata[key];
    if (typeof val === "string" && val.trim().length > 0) {
      hints.push(val);
    }
  }
  return hints;
}

/** 搜索匹配：标题 / ID / 分类 / kind / 友好分类名 / 适配器分支名 / metadata 分支标签。 */
export function matchesTaskQuery(
  task: TaskView,
  rawQuery: string,
  translate?: TaskLabelTranslator,
): boolean {
  const query = rawQuery.trim().toLowerCase();
  if (!query) return true;

  const haystacks: string[] = [
    task.title ?? "",
    task.id ?? "",
    task.category ?? "",
    task.kind ?? "",
    formatTaskCategoryLabel(task.category, task.kind, translate),
  ];
  for (const stage of task.stages ?? []) {
    const adapter = parseAdapterStageId(stage.id);
    if (adapter) haystacks.push(adapter.adapterId);
    if (stage.name) haystacks.push(stage.name);
    haystacks.push(...readStageLabelHints(stage.metadata));
  }
  return haystacks.some((value) => value.toLowerCase().includes(query));
}

/**
 * 三组「排列即分类」分组与排序：
 * - 正在运行：按开始时间升序（先看到跑得最久的）；
 * - 资源域排队：按提交顺序（startedAt 升序，缺失时按 ID 稳定兜底）；
 * - 刚刚结束：异常置顶，其余按完成时间倒序。
 */
export function groupAndSortTasks(tasks: TaskView[]): TaskQueueGroup[] {
  const running = tasks.filter(isRunningTask).sort(compareByStartedAtAsc);
  const queued = tasks.filter(isQueuedTask).sort(compareByStartedAtAsc);

  const finished = tasks.filter(isFinishedTask).sort((a, b) => {
    const aAttention = isAttentionTask(a);
    const bAttention = isAttentionTask(b);
    if (aAttention !== bAttention) return aAttention ? -1 : 1;
    const aMs = toTimestamp(a.finishedAt ?? a.finished_at);
    const bMs = toTimestamp(b.finishedAt ?? b.finished_at);
    if (Number.isFinite(aMs) && Number.isFinite(bMs) && aMs !== bMs) {
      return bMs - aMs;
    }
    if (Number.isFinite(aMs) !== Number.isFinite(bMs)) {
      return Number.isFinite(aMs) ? -1 : 1;
    }
    return a.id.localeCompare(b.id);
  });

  return [
    { id: "running", tasks: running },
    { id: "queued", tasks: queued },
    { id: "finished", tasks: finished },
  ];
}

function TaskQueueRow({
  isSelected,
  onSelect,
  task,
}: {
  isSelected: boolean;
  onSelect: (taskId: string) => void;
  task: TaskView;
}) {
  const { t } = useI18n();
  const percent = calculateProgressPercent(task.progress);
  const startedAt = task.startedAt ?? task.started_at;
  const isActive = isRunningTask(task);

  return (
    <button
      aria-label={
        task.progress?.note
          ? `${task.title} · ${task.progress.note}`
          : undefined
      }
      aria-pressed={isSelected}
      className={clsx(
        "conversation-row group relative grid min-h-[56px] w-full grid-cols-[auto_minmax(0,1fr)_auto] items-center gap-2.5 overflow-hidden px-3 py-2 text-left transition-all cursor-pointer",
        isSelected ? "text-on-surface" : "",
      )}
      data-selected={isSelected}
      data-testid={`task-row-${task.id}`}
      onClick={() => onSelect(task.id)}
      type="button"
    >
      <span
        className={clsx(
          "grid size-8 shrink-0 place-items-center rounded-xl border transition-colors",
          isSelected
            ? "border-primary/50 bg-primary/20 text-primary shadow-sm"
            : "border-theme-control-border bg-theme-control text-primary/80 group-hover:border-primary/30 group-hover:text-primary",
        )}
      >
        <TaskKindIcon className="size-4" kind={task.kind} />
      </span>

      <div className="min-w-0 flex-1">
        <div className="flex h-5 items-center gap-2">
          <TruncatedText className="text-body-sm font-semibold text-on-surface">
            {task.title}
          </TruncatedText>
        </div>
        <div className="mt-0.5 flex h-4 min-w-0 items-center gap-1.5 whitespace-nowrap text-code-sm text-on-surface-variant">
          <TruncatedText className="capitalize">
            {formatTaskCategoryLabel(task.category, task.kind, (key) => t(key))}
          </TruncatedText>
          <span aria-hidden="true" className="shrink-0">
            •
          </span>
          <span className="shrink-0 font-mono tabular-nums">
            {formatTimeShort(startedAt)}
          </span>
          {isActive && percent !== null ? (
            <>
              <span aria-hidden="true" className="shrink-0">
                ·
              </span>
              <span className="shrink-0 font-mono tabular-nums text-primary">
                {percent}%
              </span>
            </>
          ) : null}
        </div>
      </div>

      <div className="flex shrink-0 items-center gap-1.5">
        <TaskStateBadge outcome={task.outcome} state={task.state} />
        <ChevronRight
          className={clsx(
            "size-4 transition-transform duration-200 group-hover:translate-x-0.5",
            isSelected
              ? "text-primary"
              : "text-on-surface-variant group-hover:text-on-surface",
          )}
        />
      </div>

      {isActive ? (
        <div
          aria-hidden="true"
          className="pointer-events-none absolute inset-x-3 bottom-0 h-[2.5px] overflow-hidden rounded-full bg-theme-control/50"
          data-testid={`task-row-progress-rail-${task.id}`}
        >
          <ProgressFill percent={percent} />
        </div>
      ) : null}
    </button>
  );
}

/**
 * 左栏任务队列：排列即分类（三组可折叠），无筛选 Tab。
 * 「清空已结束」位于「刚刚结束」组头；全部任务仍活跃时禁用。
 */
export function TaskCenterQueue({
  actionBusy,
  onClearTerminal,
  onSelect,
  selectedTaskId,
  tasks,
}: TaskCenterQueueProps) {
  const { t } = useI18n();
  const [searchQuery, setSearchQuery] = useState("");
  const [collapsed, setCollapsed] = useState<Record<TaskQueueGroupId, boolean>>(
    {
      running: false,
      queued: false,
      finished: false,
    },
  );

  const filteredTasks = useMemo(
    () =>
      tasks.filter((task) =>
        matchesTaskQuery(task, searchQuery, (key) => t(key)),
      ),
    [tasks, searchQuery, t],
  );

  const groups = useMemo(
    () => groupAndSortTasks(filteredTasks),
    [filteredTasks],
  );

  const hasFinishedTasks = tasks.some(isFinishedTask);
  const clearDisabled = actionBusy || !hasFinishedTasks;

  const groupLabel: Record<TaskQueueGroupId, string> = {
    running: t("tasks.group.running"),
    queued: t("tasks.group.queued"),
    finished: t("tasks.group.finished"),
  };

  return (
    <aside className="flex h-full w-full flex-col bg-theme-card-header/40">
      <div className="flex flex-col gap-2 border-b border-theme-control-border p-3">
        <ToolbarSearch
          ariaLabel={t("tasks.search.placeholder")}
          className="w-full !min-w-0"
          onChange={(val) => setSearchQuery(val)}
          placeholder={t("tasks.search.placeholder")}
          value={searchQuery}
        />
      </div>

      <div
        className="flex min-h-0 flex-1 flex-col gap-2 overflow-y-auto p-2"
        data-testid="task-list"
      >
        {filteredTasks.length === 0 ? (
          <div className="flex flex-1 flex-col items-center justify-center p-6 text-center text-on-surface-variant">
            <ListTodo className="mb-2 size-8 stroke-1 text-outline" />
            <p className="text-body-sm font-medium">{t("tasks.empty.title")}</p>
            <p className="mt-1 text-caption text-outline">
              {searchQuery
                ? t("tasks.empty.noMatch")
                : t("tasks.empty.description")}
            </p>
          </div>
        ) : (
          groups.map((group) => {
            const isCollapsed = collapsed[group.id];
            return (
              <section
                className="flex flex-col gap-1"
                data-testid={`task-group-${group.id}`}
                key={group.id}
              >
                <div className="flex items-center justify-between gap-2 px-1">
                  <Button
                    aria-expanded={!isCollapsed}
                    aria-label={t("tasks.group.toggle", {
                      group: groupLabel[group.id],
                    })}
                    className="h-7 min-w-0 justify-start gap-1.5 px-1.5 text-caption font-semibold text-on-surface-variant hover:text-on-surface"
                    data-testid={`task-group-toggle-${group.id}`}
                    onClick={() =>
                      setCollapsed((prev) => ({
                        ...prev,
                        [group.id]: !prev[group.id],
                      }))
                    }
                    size="sm"
                    type="button"
                    variant="ghost"
                  >
                    <ChevronDown
                      className={clsx(
                        "size-3.5 shrink-0 transition-transform duration-200",
                        isCollapsed && "-rotate-90",
                      )}
                    />
                    <TruncatedText className="font-semibold">
                      {groupLabel[group.id]}
                    </TruncatedText>
                    <span className="shrink-0 font-mono tabular-nums text-on-surface-variant">
                      ({group.tasks.length})
                    </span>
                  </Button>

                  {group.id === "finished" ? (
                    <Button
                      className="h-6 shrink-0 gap-1 px-2 text-caption"
                      data-testid="task-clear-terminal"
                      disabled={clearDisabled}
                      onClick={onClearTerminal}
                      size="sm"
                      type="button"
                      variant="ghost"
                    >
                      <Trash2 className="size-3" />
                      {t("tasks.group.clearFinished")}
                    </Button>
                  ) : null}
                </div>

                {isCollapsed ? null : group.tasks.length === 0 ? (
                  <p className="px-3 py-2 text-caption text-on-surface-variant">
                    {t("tasks.group.empty")}
                  </p>
                ) : (
                  <div className="flex flex-col gap-1">
                    {group.tasks.map((task) => (
                      <TaskQueueRow
                        isSelected={selectedTaskId === task.id}
                        key={task.id}
                        onSelect={onSelect}
                        task={task}
                      />
                    ))}
                  </div>
                )}
              </section>
            );
          })
        )}
      </div>
    </aside>
  );
}
