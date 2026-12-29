import type { StageStatus, TaskStageView } from "../../types/taskCenter";

/**
 * 任务拓扑投影：把扁平 stages 还原成「并行分支泳道 + 全局收尾」的拓扑结构。
 *
 * 双通道分组来源（优先级从高到低）：
 * 1. `stage.metadata` 的 `groupKey` / `laneLabel` / `topology`（后端显式声明，优先）；
 * 2. `stage.id` 的 `adapter:<adapterId>:<phase>` 前缀兜底（会话同步现有形态）；
 * 3. 两者都没有 → 归入全局 / 收尾组。
 *
 * 纯函数，无 React 依赖，便于单独测试。
 */

/** 阶段是否为终态（不再变化）。 */
export function isTerminalStageStatus(status: StageStatus | string): boolean {
  return (
    status === "succeeded" ||
    status === "partial_success" ||
    status === "failed" ||
    status === "canceled" ||
    status === "skipped"
  );
}

/** 泳道分组来源，用于 UI 标注与排查。 */
export type TopologyLaneSource = "metadata" | "stageId" | "global";

export interface TopologyLaneStage {
  stage: TaskStageView;
  /** 阶段在泳道内的语义相位（如 `scan` / `sync` / `persist`），无则为空。 */
  phase: string | null;
}

export interface TopologyLane {
  /** 分组键：`adapter:<id>` 或 metadata.groupKey。 */
  key: string;
  /** 展示名：metadata.laneLabel 优先，否则退回 adapterId。 */
  label: string;
  /** 该泳道内的阶段，保持后端声明顺序。 */
  stages: TopologyLaneStage[];
  source: TopologyLaneSource;
  /** 所有阶段均已终态。 */
  completed: boolean;
  /** 泳道整体状态（用于卡片状态徽章）。 */
  status: StageStatus;
}

export interface TaskTopology {
  /**
   * `lanes` = 存在并行分支，渲染泳道板；
   * `compact` = 无并行可表达，退化为紧凑行（不占用泳道卡空间）。
   */
  layout: "lanes" | "compact";
  /** 并行分支泳道，按首次出现顺序。 */
  lanes: TopologyLane[];
  /** 全局 / 收尾阶段（无分支归属），保持声明顺序。 */
  globalStages: TopologyLaneStage[];
  /** 并行分支总数。 */
  branchCount: number;
  /** 已完成（全部阶段终态）的分支数。 */
  completedBranchCount: number;
}

const ADAPTER_STAGE_PREFIX = "adapter:";
/** metadata.topology 显式声明为全局 / 收尾时，即使有 groupKey 也归入全局组。 */
const GLOBAL_TOPOLOGY_HINTS = new Set(["global", "finalize", "sequential"]);

function readMetadataString(
  metadata: Record<string, unknown> | null | undefined,
  camel: string,
  snake: string,
): string | null {
  if (!metadata || typeof metadata !== "object") return null;
  const raw = metadata[camel] ?? metadata[snake];
  if (typeof raw !== "string") return null;
  const trimmed = raw.trim();
  return trimmed.length > 0 ? trimmed : null;
}

/** 解析 `adapter:<adapterId>:<phase>`；不匹配返回 null。 */
export function parseAdapterStageId(
  stageId: string | null | undefined,
): { adapterId: string; phase: string | null } | null {
  if (!stageId || !stageId.startsWith(ADAPTER_STAGE_PREFIX)) return null;
  const rest = stageId.slice(ADAPTER_STAGE_PREFIX.length);
  if (rest.length === 0) return null;
  const separator = rest.indexOf(":");
  if (separator < 0) {
    return { adapterId: rest, phase: null };
  }
  const adapterId = rest.slice(0, separator);
  if (adapterId.length === 0) return null;
  const phase = rest.slice(separator + 1);
  return { adapterId, phase: phase.length > 0 ? phase : null };
}

function resolveLaneStatus(stages: TopologyLaneStage[]): StageStatus {
  const statuses = stages.map((entry) => entry.stage.status);
  if (statuses.some((status) => status === "failed")) return "failed";
  if (statuses.some((status) => status === "running")) return "running";
  if (statuses.some((status) => status === "partial_success")) {
    return "partial_success";
  }
  if (statuses.some((status) => status === "canceled")) return "canceled";
  if (statuses.some((status) => status === "pending")) return "pending";
  if (statuses.every((status) => status === "skipped")) return "skipped";
  return "succeeded";
}

function buildLane(
  key: string,
  label: string,
  source: TopologyLaneSource,
  stages: TopologyLaneStage[],
): TopologyLane {
  return {
    key,
    label,
    stages,
    source,
    completed: stages.every((entry) =>
      isTerminalStageStatus(entry.stage.status),
    ),
    status: resolveLaneStatus(stages),
  };
}

/**
 * 把扁平阶段列表投影为拓扑结构。
 *
 * @param stages 任务阶段（允许 null / undefined，等价于空数组）
 */
export function projectTaskTopology(
  stages: TaskStageView[] | null | undefined,
): TaskTopology {
  const safeStages = Array.isArray(stages) ? stages : [];

  const laneOrder: string[] = [];
  const laneStages = new Map<string, TopologyLaneStage[]>();
  const laneMeta = new Map<
    string,
    {
      label: string | null;
      labelSource: "metadata" | "stageId" | null;
      source: TopologyLaneSource;
    }
  >();
  const globalStages: TopologyLaneStage[] = [];

  for (const stage of safeStages) {
    if (!stage) continue;
    const metadata = stage.metadata ?? null;
    const topologyHint = readMetadataString(metadata, "topology", "topology");
    const groupKey = readMetadataString(metadata, "groupKey", "group_key");
    const laneLabel = readMetadataString(metadata, "laneLabel", "lane_label");
    const adapter = parseAdapterStageId(stage.id);

    const forceGlobal =
      topologyHint !== null && GLOBAL_TOPOLOGY_HINTS.has(topologyHint);

    let key: string | null = null;
    let phase: string | null = null;
    let source: TopologyLaneSource = "global";

    if (!forceGlobal && groupKey) {
      key = groupKey;
      source = "metadata";
      phase = adapter?.phase ?? null;
    } else if (!forceGlobal && adapter) {
      key = `${ADAPTER_STAGE_PREFIX}${adapter.adapterId}`;
      phase = adapter.phase;
      source = "stageId";
    }

    if (key === null) {
      globalStages.push({ stage, phase: null });
      continue;
    }

    if (!laneStages.has(key)) {
      laneOrder.push(key);
      laneStages.set(key, []);
      laneMeta.set(key, { label: null, labelSource: null, source });
    }
    laneStages.get(key)!.push({ stage, phase });
    // metadata 通道的 label 优先；同一泳道内首个非空 metadata label 生效。
    const meta = laneMeta.get(key)!;
    if (laneLabel) {
      if (
        meta.label === null ||
        (source === "metadata" && meta.labelSource !== "metadata")
      ) {
        meta.label = laneLabel;
        meta.labelSource = source === "metadata" ? "metadata" : "stageId";
      }
    }
    if (source === "metadata") {
      meta.source = "metadata";
    }
  }

  const lanes = laneOrder.map((key) => {
    const meta = laneMeta.get(key)!;
    const fallbackLabel = key.startsWith(ADAPTER_STAGE_PREFIX)
      ? key.slice(ADAPTER_STAGE_PREFIX.length)
      : key;
    return buildLane(
      key,
      meta.label ?? fallbackLabel,
      meta.source,
      laneStages.get(key)!,
    );
  });

  const branchCount = lanes.length;
  const completedBranchCount = lanes.filter((lane) => lane.completed).length;
  // 只有存在 ≥2 条并行分支时才值得画泳道；单分支或纯顺序任务退化为紧凑行。
  const layout = branchCount >= 2 ? "lanes" : "compact";

  return {
    layout,
    lanes,
    globalStages,
    branchCount,
    completedBranchCount,
  };
}
