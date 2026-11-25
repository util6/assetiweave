import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  memoryContextResultSchema,
  memoryProjectStateViewSchema,
  memoryProjectViewSchema,
  memoryRecallSearchResultSchema,
  memoryRecallSessionSchema,
  memoryRebuildResultSchema,
  memoryTaskViewSchema,
  memoryTreeNodeSchema,
  recentMemoryStateViewSchema,
} from "../schemas/memory";
import type {
  MemoryContextResult,
  MemoryNodeStatus,
  MemoryProjectStateView,
  MemoryProjectView,
  MemoryRecallSearchResult,
  MemoryRecallSession,
  MemoryRebuildReason,
  MemoryRebuildResult,
  MemoryRebuildTarget,
  MemoryRecentQueryParams,
  MemoryScope,
  MemoryTaskView,
  MemoryTreeNode,
  RecentMemoryStateView,
} from "../types/memory";
import type { Asset } from "../types";

const DESKTOP_REQUIRED =
  "Memory writes are available only in the AssetIWeave desktop application.";

export function subscribeMemoryTasks(listener: () => void) {
  if (!isTauriRuntime()) return Promise.resolve(() => undefined);
  return listen<void>("memory-task-updated", () => listener());
}

export async function getRecentMemorySnapshot(
  params?: MemoryRecentQueryParams,
): Promise<RecentMemoryStateView> {
  if (!isTauriRuntime()) {
    return {
      status: "empty",
      snapshot: null,
      latestAttemptTaskId: null,
      latestAttemptError: null,
    };
  }
  const payload = params
    ? await invoke("get_memory_recent_snapshot", {
        params: {
          window: params.window ?? null,
          since: params.since ?? null,
          until: params.until ?? null,
          all: params.all ?? false,
        },
      })
    : await invoke("get_memory_recent_snapshot");
  return recentMemoryStateViewSchema.parse(payload);
}

export async function refreshMemoryRecentState(
  windowOrParams?: string | MemoryRecentQueryParams | null,
): Promise<RecentMemoryStateView> {
  requireDesktop();
  const params: MemoryRecentQueryParams =
    typeof windowOrParams === "string"
      ? { window: windowOrParams }
      : (windowOrParams ?? {});
  return recentMemoryStateViewSchema.parse(
    await invoke("refresh_memory_recent_state", {
      params: {
        window: params.window ?? null,
        since: params.since ?? null,
        until: params.until ?? null,
        all: params.all ?? false,
      },
    }),
  );
}

export async function updateMemoryNodeStatus(params: {
  nodeId: string;
  status: MemoryNodeStatus;
  projectSlug?: string | null;
  window?: string | null;
}): Promise<MemoryTreeNode> {
  requireDesktop();
  return memoryTreeNodeSchema.parse(
    await invoke("update_memory_node_status", {
      params: {
        node_id: params.nodeId,
        status: params.status,
        project_slug: params.projectSlug ?? null,
        window: params.window ?? null,
      },
    }),
  );
}

export async function getMemoryProjectState(
  projectSlug: string,
): Promise<MemoryProjectStateView | null> {
  if (!isTauriRuntime()) return null;
  const value = await invoke("get_memory_project_state", {
    params: { project_slug: projectSlug },
  });
  return value == null ? null : memoryProjectStateViewSchema.parse(value);
}

export async function resolveMemoryContext(
  params: {
    project_path?: string | null;
    query?: string | null;
    token_budget?: number;
  } = {},
): Promise<MemoryContextResult | null> {
  if (!isTauriRuntime()) return null;
  return memoryContextResultSchema.parse(
    await invoke("resolve_memory_context", {
      params: {
        project_path: params.project_path ?? null,
        query: params.query ?? null,
        token_budget: params.token_budget ?? 2000,
      },
    }),
  );
}

export async function getMemoryProject(
  projectPath: string,
): Promise<MemoryProjectView | null> {
  if (!isTauriRuntime()) return null;
  const value = await invoke("get_memory_project", {
    params: { project_path: projectPath },
  });
  return value == null ? null : memoryProjectViewSchema.parse(value);
}

export async function rebuildMemoryScope(
  scope: MemoryScope = emptyMemoryScope(),
  options: {
    target?: MemoryRebuildTarget;
    projectPath?: string | null;
    reason?: MemoryRebuildReason;
  } = {},
): Promise<MemoryRebuildResult> {
  requireDesktop();
  return memoryRebuildResultSchema.parse(
    await invoke("rebuild_memory_scope", {
      params: {
        scope,
        target: options.target,
        project_path: options.projectPath ?? null,
        reason: options.reason,
      },
    }),
  );
}

export async function duplicateMemoryGenerationSkill(): Promise<Asset> {
  requireDesktop();
  return await invoke<Asset>("duplicate_memory_generation_skill");
}

export async function resetMemoryGenerationSkillToDefault(): Promise<void> {
  requireDesktop();
  await invoke<void>("reset_memory_generation_skill_to_default");
}

export async function listMemoryPublicTasks(
  activeOnly = false,
): Promise<MemoryTaskView[]> {
  if (!isTauriRuntime()) return [];
  return memoryTaskViewSchema.array().parse(
    await invoke("list_memory_public_tasks", {
      params: { active_only: activeOnly },
    }),
  );
}

export async function getMemoryPublicTask(
  taskId: string,
): Promise<MemoryTaskView | null> {
  if (!isTauriRuntime()) return null;
  const value = await invoke("get_memory_public_task", {
    params: { task_id: taskId },
  });
  return value == null ? null : memoryTaskViewSchema.parse(value);
}

export async function cancelMemoryPublicTask(
  taskId: string,
): Promise<MemoryTaskView> {
  requireDesktop();
  return memoryTaskViewSchema.parse(
    await invoke("cancel_memory_public_task", {
      params: { task_id: taskId },
    }),
  );
}

export async function retryMemoryPublicTask(
  taskId: string,
): Promise<MemoryTaskView> {
  requireDesktop();
  return memoryTaskViewSchema.parse(
    await invoke("retry_memory_public_task", {
      params: { task_id: taskId },
    }),
  );
}

export async function searchMemoryRecall(params: {
  query: string;
  scope?: MemoryScope;
  since?: string | null;
  until?: string | null;
  file?: string | null;
  command?: string | null;
  error?: string | null;
  limit?: number;
  offset?: number;
}): Promise<MemoryRecallSearchResult | null> {
  if (!isTauriRuntime()) return null;
  return memoryRecallSearchResultSchema.parse(
    await invoke("search_memory_recall", {
      params: { ...params, scope: params.scope ?? emptyMemoryScope() },
    }),
  );
}

export async function createMemoryRecallSession(
  scope: MemoryScope = emptyMemoryScope(),
): Promise<MemoryRecallSession> {
  requireDesktop();
  return memoryRecallSessionSchema.parse(
    await invoke("create_memory_recall_session", { params: { scope } }),
  );
}

export async function getMemoryRecallSession(
  sessionId: string,
): Promise<MemoryRecallSession> {
  requireDesktop();
  return memoryRecallSessionSchema.parse(
    await invoke("get_memory_recall_session", {
      params: { session_id: sessionId },
    }),
  );
}

export async function sendMemoryRecallTurn(
  sessionId: string,
  query: string,
): Promise<MemoryRecallSession> {
  requireDesktop();
  return memoryRecallSessionSchema.parse(
    await invoke("send_memory_recall_turn", {
      params: { session_id: sessionId, query },
    }),
  );
}

export async function cancelMemoryRecallTurn(
  turnId: string,
): Promise<MemoryRecallSession> {
  requireDesktop();
  return memoryRecallSessionSchema.parse(
    await invoke("cancel_memory_recall_turn", {
      params: { turn_id: turnId },
    }),
  );
}

export function emptyMemoryScope(): MemoryScope {
  return {
    app_id: null,
    source_id: null,
    project_path: null,
    session_id: null,
  };
}

function requireDesktop(): void {
  if (!isTauriRuntime()) {
    throw new Error(DESKTOP_REQUIRED);
  }
}

function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}
