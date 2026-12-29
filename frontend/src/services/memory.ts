import { invoke } from "@tauri-apps/api/core";
import { isTauriRuntime } from "./runtime";
import { listen } from "@tauri-apps/api/event";
import type {
  MemoryCognitionBacklogView,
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
  return params
    ? await invoke<RecentMemoryStateView>("get_memory_recent_snapshot", {
        params: {
          window: params.window ?? null,
          since: params.since ?? null,
          until: params.until ?? null,
          all: params.all ?? false,
        },
      })
    : await invoke<RecentMemoryStateView>("get_memory_recent_snapshot");
}

export async function refreshMemoryRecentState(
  windowOrParams?: string | MemoryRecentQueryParams | null,
): Promise<RecentMemoryStateView> {
  requireDesktop();
  const params: MemoryRecentQueryParams =
    typeof windowOrParams === "string"
      ? { window: windowOrParams }
      : (windowOrParams ?? {});
  return await invoke<RecentMemoryStateView>("refresh_memory_recent_state", {
    params: {
      window: params.window ?? null,
      since: params.since ?? null,
      until: params.until ?? null,
      all: params.all ?? false,
    },
  });
}

export async function updateMemoryNodeStatus(params: {
  nodeId: string;
  status: MemoryNodeStatus;
  projectSlug?: string | null;
  window?: string | null;
}): Promise<MemoryTreeNode> {
  requireDesktop();
  return await invoke<MemoryTreeNode>("update_memory_node_status", {
    params: {
      node_id: params.nodeId,
      status: params.status,
      project_slug: params.projectSlug ?? null,
      window: params.window ?? null,
    },
  });
}

export async function getMemoryProjectState(
  projectSlug: string,
): Promise<MemoryProjectStateView | null> {
  if (!isTauriRuntime()) return null;
  const value = await invoke<MemoryProjectStateView | null>(
    "get_memory_project_state",
    {
      params: { project_slug: projectSlug },
    },
  );
  return value ?? null;
}

export async function resolveMemoryContext(
  params: {
    project_path?: string | null;
    query?: string | null;
    token_budget?: number;
  } = {},
): Promise<MemoryContextResult | null> {
  if (!isTauriRuntime()) return null;
  return await invoke<MemoryContextResult | null>("resolve_memory_context", {
    params: {
      project_path: params.project_path ?? null,
      query: params.query ?? null,
      token_budget: params.token_budget ?? 2000,
    },
  });
}

export async function getMemoryProject(
  projectPath: string,
): Promise<MemoryProjectView | null> {
  if (!isTauriRuntime()) return null;
  const value = await invoke<MemoryProjectView | null>("get_memory_project", {
    params: { project_path: projectPath },
  });
  return value ?? null;
}

export async function rebuildMemoryScope(
  scope: MemoryScope = emptyMemoryScope(),
  options: {
    target?: MemoryRebuildTarget;
    projectPath?: string | null;
    projectSlug?: string | null;
    reason?: MemoryRebuildReason;
    noSync?: boolean;
  } = {},
): Promise<MemoryRebuildResult> {
  requireDesktop();
  return await invoke<MemoryRebuildResult>("rebuild_memory_scope", {
    params: {
      scope,
      target: options.target,
      project_path: options.projectPath ?? null,
      project_slug: options.projectSlug ?? null,
      reason: options.reason,
      no_sync: options.noSync ?? null,
    },
  });
}

export async function getMemoryCognitionBacklog(
  projectSlug?: string | null,
): Promise<MemoryCognitionBacklogView> {
  if (!isTauriRuntime()) {
    return {
      totalPendingSessions: 0,
      totalPendingProjects: 0,
      projects: [],
    };
  }
  return await invoke<MemoryCognitionBacklogView>(
    "get_memory_cognition_backlog",
    projectSlug ? { params: { project_slug: projectSlug } } : {},
  );
}

export async function retryMemoryCognitionSession(
  sessionId: string,
  options: { noSync?: boolean } = {},
): Promise<MemoryRebuildResult> {
  requireDesktop();
  return await invoke<MemoryRebuildResult>("retry_memory_cognition_session", {
    params: {
      session_id: sessionId,
      no_sync: options.noSync ?? null,
    },
  });
}

export async function retryFailedMemoryCognitionRun(
  runId: string,
): Promise<MemoryRebuildResult> {
  requireDesktop();
  return await invoke<MemoryRebuildResult>(
    "retry_failed_memory_cognition_run",
    {
      params: {
        run_id: runId,
      },
    },
  );
}

export async function listMemoryPublicTasks(
  activeOnly = false,
): Promise<MemoryTaskView[]> {
  if (!isTauriRuntime()) return [];
  return await invoke<MemoryTaskView[]>("list_memory_public_tasks", {
    params: { active_only: activeOnly },
  });
}

export async function getMemoryPublicTask(
  taskId: string,
): Promise<MemoryTaskView | null> {
  if (!isTauriRuntime()) return null;
  const value = await invoke<MemoryTaskView | null>("get_memory_public_task", {
    params: { task_id: taskId },
  });
  return value ?? null;
}

export async function cancelMemoryPublicTask(
  taskId: string,
): Promise<MemoryTaskView> {
  requireDesktop();
  return await invoke<MemoryTaskView>("cancel_memory_public_task", {
    params: { task_id: taskId },
  });
}

export async function retryMemoryPublicTask(
  taskId: string,
): Promise<MemoryTaskView> {
  requireDesktop();
  return await invoke<MemoryTaskView>("retry_memory_public_task", {
    params: { task_id: taskId },
  });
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
  return await invoke<MemoryRecallSearchResult | null>("search_memory_recall", {
    params: { ...params, scope: params.scope ?? emptyMemoryScope() },
  });
}

export async function createMemoryRecallSession(
  scope: MemoryScope = emptyMemoryScope(),
): Promise<MemoryRecallSession> {
  requireDesktop();
  return await invoke<MemoryRecallSession>("create_memory_recall_session", {
    params: { scope },
  });
}

export async function getMemoryRecallSession(
  sessionId: string,
): Promise<MemoryRecallSession> {
  requireDesktop();
  return await invoke<MemoryRecallSession>("get_memory_recall_session", {
    params: { session_id: sessionId },
  });
}

export async function sendMemoryRecallTurn(
  sessionId: string,
  query: string,
): Promise<MemoryRecallSession> {
  requireDesktop();
  return await invoke<MemoryRecallSession>("send_memory_recall_turn", {
    params: { session_id: sessionId, query },
  });
}

export async function cancelMemoryRecallTurn(
  turnId: string,
): Promise<MemoryRecallSession> {
  requireDesktop();
  return await invoke<MemoryRecallSession>("cancel_memory_recall_turn", {
    params: { turn_id: turnId },
  });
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
