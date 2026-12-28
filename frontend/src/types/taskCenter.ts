import type { AgentSessionRef } from "./agentSession";

export type TaskKind =
  | "conversationsync"
  | "conversationcontentsearch"
  | "conversationdatamaintenance"
  | "searchindexrebuild"
  | "scriptinstall"
  | "extensionlifecycle"
  | "aiexecution"
  | "agentmarketrefresh"
  | "memory"
  | "remoteskillacquire"
  | "scan"
  | "backup"
  | "batchmount"
  | "gitsourcepull"
  | "modelpricingsync"
  | "other"
  | (string & {});

export type TaskState =
  "pending" | "running" | "cancelling" | "succeeded" | "failed" | "canceled";

export type TaskChangeClass = "structural" | "cosmetic";

export type TaskOutcome =
  "success" | "partial_success" | "failure" | "canceled";

export type StageStatus =
  | "pending"
  | "running"
  | "succeeded"
  | "partial_success"
  | "failed"
  | "canceled"
  | "skipped";

export interface TaskProgress {
  current: number;
  total?: number | null;
  note?: string | null;
}

export interface TaskActivityView {
  stageId?: string;
  stage_id?: string;
  workerId?: string;
  worker_id?: string;
  operation: string;
  path?: string | null;
  displayPath?: string | null;
  display_path?: string | null;
  startedAt?: string;
  started_at?: string;
  current?: number | null;
  total?: number | null;
}

export interface TaskMetricView {
  code: string;
  value: number;
}

export interface TaskFailureView {
  code: string;
  message: string;
  stage: string;
  identity?: string | null;
  retryable: boolean;
  path?: string | null;
  timestamp: string;
}

export interface TaskSkippedGroupView {
  reasonCode: string;
  reason_code?: string;
  count: number;
  samples: string[];
}

export type TaskSkippedReasonView = TaskSkippedGroupView;

/** 任务是否仍处于活动态（有待完成的工作）。任务中心内多处判定共用。 */
export function isActiveTaskState(state: TaskState | string): boolean {
  return state === "pending" || state === "running" || state === "cancelling";
}

export interface TaskStageView {
  id: string;
  name: string;
  status: StageStatus;
  startedAt?: string | null;
  started_at?: string | null;
  finishedAt?: string | null;
  finished_at?: string | null;
  durationMs?: number | null;
  duration_ms?: number | null;
  progress?: TaskProgress | null;
  currentActivities?: TaskActivityView[];
  current_activities?: TaskActivityView[];
  metrics: TaskMetricView[];
  failures: TaskFailureView[];
  skipped?: TaskSkippedGroupView[];
  agentSessionRef?: AgentSessionRef | null;
  agent_session_ref?: AgentSessionRef | null;
  steps?: TaskStageStepView[];
  /** 阶段级结构化元数据（如 `waiting_interactive` 的账号、站点与浏览器信息）。 */
  metadata?: Record<string, unknown> | null;
}

export interface TaskStageStepView {
  timestamp: string;
  operation: string;
  detail?: string | null;
  current?: number | null;
  total?: number | null;
}

export interface TaskCapabilitiesView {
  cancellable: boolean;
  retryable: boolean;
  clearable: boolean;
}

export interface TaskListParams {
  kind?: string;
  state?: TaskState;
  limit?: number;
  active_only?: boolean;
}

export interface TaskGetParams {
  task_id: string;
}

export interface TaskCancelParams {
  task_id: string;
}

export interface TaskRetryParams {
  task_id: string;
}

export interface TaskClearParams {
  terminal_only?: boolean;
  task_id?: string;
}

export type TaskResourcePool =
  "sqlite_write" | "disk_io" | "network" | "agent_llm" | "unbounded";

export interface TaskView {
  id: string;
  kind: TaskKind;
  category?: string | null;
  resourcePool?: TaskResourcePool | string | null;
  resource_pool?: TaskResourcePool | string | null;
  title: string;
  state: TaskState;
  outcome?: TaskOutcome | null;
  startedAt?: string | null;
  started_at?: string | null;
  updatedAt?: string | null;
  updated_at?: string | null;
  finishedAt?: string | null;
  finished_at?: string | null;
  progress?: TaskProgress | null;
  stages: TaskStageView[];
  metrics: TaskMetricView[];
  failures: TaskFailureView[];
  errorSummary?: string | null;
  error_summary?: string | null;
  resultSummary?: string | null;
  result_summary?: string | null;
  /** 终态结果投影（任务成功结束后由 TaskRuntime 统一回写）。 */
  result?: unknown;
  capabilities: TaskCapabilitiesView;
  revision: number;
  changeClass?: TaskChangeClass;
  change_class?: TaskChangeClass;
  agentSessionRef?: AgentSessionRef | null;
  agent_session_ref?: AgentSessionRef | null;
  metadata?: Record<string, unknown> | null;
  userVisible?: boolean;
  user_visible?: boolean;
}

/**
 * 规范化 TaskView，双向对齐 camelCase 与 snake_case，并确保数组不为 null/undefined
 */
export function normalizeTaskView(raw: unknown): TaskView {
  if (!raw || typeof raw !== "object") {
    return raw as TaskView;
  }

  const data = raw as Record<string, unknown>;

  const rawStages = (data.stages as unknown[]) ?? [];
  const normalizedStages: TaskStageView[] = rawStages.map((stRaw) => {
    const st = (stRaw && typeof stRaw === "object" ? stRaw : {}) as Record<
      string,
      unknown
    >;
    const rawActivities = (st.currentActivities ??
      st.current_activities ??
      []) as unknown[];
    const normalizedActivities: TaskActivityView[] = rawActivities.map(
      (actRaw) => {
        const act = (
          actRaw && typeof actRaw === "object" ? actRaw : {}
        ) as Record<string, unknown>;
        const workerId = (act.workerId ?? act.worker_id ?? "") as string;
        const stageId = (act.stageId ?? act.stage_id ?? "") as string;
        const startedAt = (act.startedAt ?? act.started_at ?? "") as string;
        const displayPath = (act.displayPath ?? act.display_path ?? null) as
          string | null;

        return {
          stageId,
          stage_id: stageId,
          workerId,
          worker_id: workerId,
          operation: (act.operation ?? "") as string,
          path: (act.path ?? null) as string | null,
          displayPath,
          display_path: displayPath,
          startedAt,
          started_at: startedAt,
          current: typeof act.current === "number" ? act.current : null,
          total: typeof act.total === "number" ? act.total : null,
        };
      },
    );

    const durationMs =
      typeof st.durationMs === "number"
        ? st.durationMs
        : typeof st.duration_ms === "number"
          ? st.duration_ms
          : null;
    const startedAt = (st.startedAt ?? st.started_at ?? null) as string | null;
    const finishedAt = (st.finishedAt ?? st.finished_at ?? null) as
      string | null;

    return {
      id: (st.id ?? "") as string,
      name: (st.name ?? "") as string,
      status: (st.status ?? "pending") as StageStatus,
      startedAt,
      started_at: startedAt,
      finishedAt,
      finished_at: finishedAt,
      durationMs,
      duration_ms: durationMs,
      progress: (st.progress ?? null) as TaskProgress | null,
      currentActivities: normalizedActivities,
      current_activities: normalizedActivities,
      metrics: (st.metrics as TaskMetricView[]) ?? [],
      failures: (st.failures as TaskFailureView[]) ?? [],
      skipped: ((st.skipped as unknown[]) ?? []).map((skipRaw) => {
        const skip = (
          skipRaw && typeof skipRaw === "object" ? skipRaw : {}
        ) as Record<string, unknown>;
        const reasonCode = (skip.reasonCode ??
          skip.reason_code ??
          skip.id ??
          "") as string;
        const rawSamples = Array.isArray(skip.samples) ? skip.samples : [];
        return {
          reasonCode,
          reason_code: reasonCode,
          count: typeof skip.count === "number" ? skip.count : 0,
          samples: rawSamples.map((s) => String(s)),
        };
      }),
      agentSessionRef: (st.agentSessionRef ??
        st.agent_session_ref ??
        null) as AgentSessionRef | null,
      agent_session_ref: (st.agentSessionRef ??
        st.agent_session_ref ??
        null) as AgentSessionRef | null,
      steps: ((st.steps as unknown[]) ?? []).map((stepRaw) => {
        const step = (
          stepRaw && typeof stepRaw === "object" ? stepRaw : {}
        ) as Record<string, unknown>;
        return {
          timestamp: (step.timestamp ?? "") as string,
          operation: (step.operation ?? "") as string,
          detail: (step.detail ?? null) as string | null,
          current: typeof step.current === "number" ? step.current : null,
          total: typeof step.total === "number" ? step.total : null,
        };
      }),
      metadata:
        st.metadata && typeof st.metadata === "object"
          ? (st.metadata as Record<string, unknown>)
          : null,
    };
  });

  const category = (data.category ?? null) as string | null;
  const resourcePool = (data.resourcePool ?? data.resource_pool ?? null) as
    string | null;
  const startedAt = (data.startedAt ?? data.started_at ?? null) as
    string | null;
  const updatedAt = (data.updatedAt ?? data.updated_at ?? null) as
    string | null;
  const finishedAt = (data.finishedAt ?? data.finished_at ?? null) as
    string | null;
  const rawError = data.error as { message?: string } | undefined;
  const errorSummary = (data.errorSummary ??
    data.error_summary ??
    rawError?.message ??
    null) as string | null;
  const resultSummary = (data.resultSummary ?? data.result_summary ?? null) as
    string | null;
  const taskSessionRef =
    ((data.agentSessionRef ??
      data.agent_session_ref ??
      null) as AgentSessionRef | null) ||
    normalizedStages.find((s) => Boolean(s.agentSessionRef))?.agentSessionRef ||
    null;

  return {
    id: (data.id ?? "") as string,
    kind: (data.kind ?? "") as string,
    category,
    resourcePool,
    resource_pool: resourcePool,
    title: (data.title ?? "") as string,
    state: (data.state ?? "pending") as TaskState,
    outcome: (data.outcome ?? null) as TaskOutcome | null,
    startedAt,
    started_at: startedAt,
    updatedAt,
    updated_at: updatedAt,
    finishedAt,
    finished_at: finishedAt,
    progress: (data.progress ?? null) as TaskProgress | null,
    stages: normalizedStages,
    metrics: (data.metrics as TaskMetricView[]) ?? [],
    failures: (data.failures as TaskFailureView[]) ?? [],
    errorSummary,
    error_summary: errorSummary,
    resultSummary,
    result_summary: resultSummary,
    result: data.result ?? null,
    capabilities: (data.capabilities ?? {
      cancellable: false,
      retryable: false,
      clearable: false,
    }) as TaskCapabilitiesView,
    revision: typeof data.revision === "number" ? data.revision : 0,
    changeClass: (data.changeClass ??
      data.change_class ??
      "structural") as TaskChangeClass,
    change_class: (data.changeClass ??
      data.change_class ??
      "structural") as TaskChangeClass,
    agentSessionRef: taskSessionRef,
    agent_session_ref: taskSessionRef,
    metadata:
      data.metadata && typeof data.metadata === "object"
        ? (data.metadata as Record<string, unknown>)
        : null,
    userVisible:
      typeof data.userVisible === "boolean"
        ? data.userVisible
        : typeof data.user_visible === "boolean"
          ? data.user_visible
          : true,
    user_visible:
      typeof data.userVisible === "boolean"
        ? data.userVisible
        : typeof data.user_visible === "boolean"
          ? data.user_visible
          : true,
  };
}
