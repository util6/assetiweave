import { useState } from "react";
import { AlertTriangle, Check, Loader2, Minus, XCircle } from "lucide-react";
import clsx from "clsx";
import { TruncatedText } from "../foundation/TruncatedText";
import { Badge } from "../foundation/Badge";
import { Button } from "../ui/button";
import { useI18n } from "../../i18n/I18nProvider";
import { abbreviateHomePath } from "../../utils/path";
import type { StageStatus } from "../../types/taskCenter";
import type { TopologyLane, TopologyLaneStage } from "./taskTopology";
import { StageStatusBadge } from "./taskPresentation";

export type TaskInspectorTarget =
  | { kind: "lane"; laneKey: string }
  | { kind: "global" }
  | { kind: "compact" }
  | { kind: "failures" };

export interface TaskCenterLanesProps {
  /** 点击分支卡、汇合卡或紧凑行打开检查器。 */
  onInspect: (target: TaskInspectorTarget) => void;
  /** 当前检查器打开的目标；无则 null。 */
  inspectingTarget: TaskInspectorTarget | null;
  topology: {
    layout: "lanes" | "compact";
    lanes: TopologyLane[];
    globalStages: TopologyLaneStage[];
  };
}

const INTERACTIVE_CARD_CLASS =
  "cursor-pointer transition-[transform,border-color,background-color] duration-200 hover:-translate-y-px active:translate-y-0 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary-strong/55";

function StageDot({ status }: { status: StageStatus }) {
  if (status === "running") {
    return <Loader2 className="size-3 animate-spin text-primary" />;
  }
  if (status === "succeeded") {
    return <Check className="size-3 text-status-create" />;
  }
  if (status === "failed") {
    return <XCircle className="size-3 text-status-remove" />;
  }
  if (status === "partial_success") {
    return <AlertTriangle className="size-3 text-status-conflict" />;
  }
  if (status === "skipped") {
    return <Minus className="size-3 text-on-surface-variant" />;
  }
  return <span className="size-2 rounded-full bg-theme-control-border" />;
}

/** 一行实时摘要：优先 note，其次首个 worker 路径 + 「+N 并发」。 */
function laneLiveSummary(stages: TopologyLaneStage[]): {
  text: string;
  concurrent: number;
} {
  for (const entry of stages) {
    const stage = entry.stage;
    if (stage.status !== "running") continue;
    const activities =
      stage.currentActivities ?? stage.current_activities ?? [];
    const note = stage.progress?.note;
    if (note) {
      return { text: note, concurrent: Math.max(0, activities.length - 1) };
    }
    const first = activities[0];
    if (first) {
      const path =
        first.path ?? first.displayPath ?? first.display_path ?? null;
      return {
        text: path ? abbreviateHomePath(path) : first.operation,
        concurrent: Math.max(0, activities.length - 1),
      };
    }
    return { text: stage.name, concurrent: 0 };
  }
  // 无运行阶段时回退到最后一个阶段的名称。
  const last = stages[stages.length - 1];
  return { text: last ? last.stage.name : "", concurrent: 0 };
}

function LaneCard({
  isInspecting,
  lane,
  onInspect,
}: {
  isInspecting: boolean;
  lane: TopologyLane;
  onInspect: (target: TaskInspectorTarget) => void;
}) {
  const { t } = useI18n();
  const summary = laneLiveSummary(lane.stages);

  return (
    <button
      aria-pressed={isInspecting}
      className={clsx(
        "flex min-w-0 flex-col gap-2 rounded-2xl border p-3 text-left",
        INTERACTIVE_CARD_CLASS,
        isInspecting
          ? "border-primary/50 bg-theme-card"
          : "border-theme-control-border bg-theme-card/60 hover:border-primary/30",
        lane.status === "failed" && "border-status-remove/40",
        lane.status === "partial_success" && "border-status-conflict/40",
      )}
      data-lane-key={lane.key}
      data-testid={`task-lane-${lane.key}`}
      onClick={() => onInspect({ kind: "lane", laneKey: lane.key })}
      type="button"
    >
      <div className="flex min-w-0 items-center justify-between gap-2">
        <TruncatedText className="text-body-sm font-semibold text-on-surface">
          {lane.label}
        </TruncatedText>
        <StageStatusBadge status={lane.status} />
      </div>

      {/* 三步链 */}
      <div className="flex items-center gap-1.5">
        {lane.stages.map((entry) => (
          <div
            className="flex min-w-0 flex-1 items-center gap-1 rounded-xl border border-theme-control-border/50 bg-theme-control/20 px-2 py-1"
            key={entry.stage.id}
          >
            <StageDot status={entry.stage.status} />
            <TruncatedText className="text-code-xs text-on-surface-variant">
              {entry.phase ?? entry.stage.name}
            </TruncatedText>
          </div>
        ))}
      </div>

      {/* 一行实时摘要 */}
      <div className="flex min-w-0 items-center gap-2 text-code-xs text-on-surface-variant">
        <TruncatedText className="min-w-0 flex-1 font-mono">
          {summary.text}
        </TruncatedText>
        {summary.concurrent > 0 ? (
          <span className="shrink-0 font-mono tabular-nums text-primary">
            {t("tasks.lanes.concurrent", { count: summary.concurrent })}
          </span>
        ) : null}
      </div>
    </button>
  );
}

/** 全局收尾汇合卡：标出落库后的异步延续，支持点击打开检查器。 */
function MergeCard({
  isInspecting,
  onInspect,
  stages,
}: {
  isInspecting: boolean;
  onInspect: (target: TaskInspectorTarget) => void;
  stages: TopologyLaneStage[];
}) {
  const { t } = useI18n();
  if (stages.length === 0) return null;

  return (
    <button
      aria-pressed={isInspecting}
      className={clsx(
        "flex w-full flex-col gap-2 rounded-2xl border border-dashed p-3 text-left",
        INTERACTIVE_CARD_CLASS,
        isInspecting
          ? "border-primary/50 bg-theme-card"
          : "border-theme-control-border bg-theme-card/40 hover:border-primary/30",
      )}
      data-testid="task-lane-merge"
      onClick={() => onInspect({ kind: "global" })}
      type="button"
    >
      <div className="flex w-full items-center justify-between gap-2">
        <span className="text-body-sm font-semibold text-on-surface">
          {t("tasks.lanes.merge")}
        </span>
        <Badge tone="neutral">{t("tasks.lanes.mergeAsync")}</Badge>
      </div>
      <div className="flex w-full flex-col gap-1">
        {stages.map((entry) => (
          <div
            className="flex min-w-0 items-center gap-2 text-code-xs text-on-surface-variant"
            key={entry.stage.id}
          >
            <StageDot status={entry.stage.status} />
            <TruncatedText className="min-w-0 flex-1">
              {entry.stage.name}
            </TruncatedText>
          </div>
        ))}
      </div>
    </button>
  );
}

/** 单分支 / 纯顺序任务的紧凑行：不占用泳道卡空间。 */
function CompactRow({
  isInspecting,
  onInspect,
  stages,
}: {
  isInspecting: boolean;
  onInspect: (target: TaskInspectorTarget) => void;
  stages: TopologyLaneStage[];
}) {
  const { t } = useI18n();

  return (
    <button
      aria-pressed={isInspecting}
      className={clsx(
        "flex min-w-0 items-center gap-2 rounded-xl border px-3 py-2 text-left",
        INTERACTIVE_CARD_CLASS,
        isInspecting
          ? "border-primary/50 bg-theme-card"
          : "border-theme-control-border bg-theme-card/60 hover:border-primary/30",
      )}
      data-testid="task-lane-compact"
      onClick={() => onInspect({ kind: "compact" })}
      type="button"
    >
      <span className="shrink-0 text-caption font-medium text-on-surface-variant">
        {t("tasks.lanes.compactRow")}
      </span>
      <div className="flex min-w-0 flex-1 items-center gap-1.5">
        {stages.map((entry) => (
          <div className="flex min-w-0 items-center gap-1" key={entry.stage.id}>
            <StageDot status={entry.stage.status} />
            <TruncatedText className="text-code-xs text-on-surface-variant">
              {entry.stage.name}
            </TruncatedText>
          </div>
        ))}
      </div>
    </button>
  );
}

/**
 * 泳道板：并行分支用泳道卡，全局收尾用汇合卡，单分支退化为紧凑行。
 * 「收起已完成」默认关闭，且仅收起 succeeded/skipped 分支（保留失败与部分成功可见）。
 */
export function TaskCenterLanes({
  inspectingTarget,
  onInspect,
  topology,
}: TaskCenterLanesProps) {
  const { t } = useI18n();
  const [collapseDone, setCollapseDone] = useState(false);

  const totalStages =
    topology.lanes.reduce((sum, lane) => sum + lane.stages.length, 0) +
    topology.globalStages.length;

  if (totalStages === 0) {
    return (
      <div
        className="rounded-2xl border border-dashed border-theme-control-border p-6 text-center text-caption text-on-surface-variant"
        data-testid="task-lanes-empty"
      >
        {t("tasks.lanes.empty")}
      </div>
    );
  }

  if (topology.layout === "compact") {
    const allStages = [
      ...topology.lanes.flatMap((lane) => lane.stages),
      ...topology.globalStages,
    ];
    return (
      <div className="flex flex-col gap-2" data-testid="task-lanes">
        <CompactRow
          isInspecting={inspectingTarget?.kind === "compact"}
          onInspect={onInspect}
          stages={allStages}
        />
      </div>
    );
  }

  const visibleLanes = collapseDone
    ? topology.lanes.filter(
        (lane) => lane.status !== "succeeded" && lane.status !== "skipped",
      )
    : topology.lanes;

  return (
    <div className="flex flex-col gap-3" data-testid="task-lanes">
      <div className="flex items-center justify-between gap-2">
        <span className="text-body-sm font-semibold text-on-surface">
          {t("tasks.lanes.title")}
        </span>
        <Button
          aria-pressed={collapseDone}
          className="h-6 px-2 text-caption"
          onClick={() => setCollapseDone((prev) => !prev)}
          size="sm"
          type="button"
          variant="ghost"
        >
          {t("tasks.lanes.collapseDone")}
        </Button>
      </div>

      <div className="grid grid-cols-1 gap-2 lg:grid-cols-2">
        {visibleLanes.map((lane) => (
          <LaneCard
            isInspecting={
              inspectingTarget?.kind === "lane" &&
              inspectingTarget.laneKey === lane.key
            }
            key={lane.key}
            lane={lane}
            onInspect={onInspect}
          />
        ))}
      </div>

      <MergeCard
        isInspecting={inspectingTarget?.kind === "global"}
        onInspect={onInspect}
        stages={topology.globalStages}
      />
    </div>
  );
}
