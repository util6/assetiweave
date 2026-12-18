import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { fallbackAssets, fallbackSources } from "../../mock/catalog";
import type {
  Asset,
  AssetKind,
  GitSourcePullItemResult,
  GitSourcePullTaskSnapshot,
  RehydrateParams,
  RehydrateResult,
  Source,
  SourceInput,
  SourceProbeResult,
} from "../../types";
import type { TaskView } from "../../types/taskCenter";
import { isTauriRuntime } from "../runtime";

export type { GitSourcePullItemResult, GitSourcePullTaskSnapshot };

export async function listSources(): Promise<Source[]> {
  try {
    return await invoke<Source[]>("list_sources");
  } catch (error) {
    if (isTauriRuntime()) {
      throw error;
    }
    return fallbackSources;
  }
}

export async function listSkillSources(): Promise<Source[]> {
  try {
    return await invoke<Source[]>("list_skill_sources");
  } catch (error) {
    if (isTauriRuntime()) {
      throw error;
    }
    return fallbackSources.filter((source) => source.scanner_kind === "skill");
  }
}

export async function createSource(source: SourceInput): Promise<Source> {
  const trimmedName = source.name.trim();
  const trimmedRootPath = source.root_path.trim();
  if (
    trimmedName.length === 0 ||
    trimmedRootPath.length === 0 ||
    !Number.isInteger(source.priority)
  ) {
    throw new Error("Invalid source input");
  }

  const parsedSource = {
    ...source,
    name: trimmedName,
    root_path: trimmedRootPath,
    scanner_kind: source.scanner_kind ?? "mixed",
    source_origin: source.source_origin ?? "local_folder",
    scan_root: source.scan_root?.trim() ?? "",
  };

  try {
    return await invoke<Source>("create_source", { source: parsedSource });
  } catch (error) {
    if (isTauriRuntime()) {
      throw error;
    }
    return {
      ...parsedSource,
      id: parsedSource.id ?? crypto.randomUUID(),
      last_scanned_at: null,
      last_scan_status: "preview",
    };
  }
}

export async function updateSource(source: Source): Promise<Source> {
  try {
    return await invoke<Source>("update_source", { source });
  } catch (error) {
    if (isTauriRuntime()) {
      throw error;
    }
    return source;
  }
}

export async function deleteSource(id: string): Promise<void> {
  try {
    await invoke<void>("delete_source", { id });
  } catch (error) {
    if (isTauriRuntime()) {
      throw error;
    }
    return;
  }
}

export async function probeSourcePath(
  path: string,
): Promise<SourceProbeResult> {
  try {
    return await invoke<SourceProbeResult>("probe_source_path", { path });
  } catch (error) {
    if (isTauriRuntime()) {
      throw error;
    }
    return {
      candidates: [],
      default_source_origin: "local_folder",
      is_container: false,
      root_path: path,
    };
  }
}

export async function splitContainerSource(
  sourceId: string,
): Promise<Source[]> {
  try {
    return await invoke<Source[]>("split_container_source", { sourceId });
  } catch (error) {
    if (isTauriRuntime()) {
      throw error;
    }
    return [];
  }
}

export async function rehydrateSkills(
  params?: RehydrateParams,
): Promise<RehydrateResult> {
  try {
    return await invoke<RehydrateResult>("rehydrate_skills", {
      params: params ?? null,
    });
  } catch (error) {
    if (isTauriRuntime()) {
      throw error;
    }
    return {
      dryRun: params?.dryRun ?? false,
      mode: params?.mode ?? "branch",
      sources: [],
      upstreams: [],
      rescannedSkillCount: 0,
      reconcileResults: [],
    };
  }
}

export async function scanSources(kind?: AssetKind): Promise<Asset[]> {
  if (isTauriRuntime()) {
    throw new Error("Desktop source scans must use startSourceScan");
  }
  return kind
    ? fallbackAssets.filter((asset) => asset.kind === kind)
    : fallbackAssets;
}

export async function scanSkillSources(): Promise<Asset[]> {
  if (isTauriRuntime()) {
    throw new Error("Desktop source scans must use startSourceScan");
  }
  return fallbackAssets.filter((asset) => asset.kind === "skill");
}

export type SourceScanScope = "all" | "skills";

export async function startSourceScan(
  kind?: AssetKind,
  scope: SourceScanScope = "all",
): Promise<TaskView> {
  return await invoke<TaskView>("start_source_scan", {
    kind: kind ?? null,
    scope,
  });
}

export async function getSourceScanTask(taskId: string): Promise<TaskView> {
  return await invoke<TaskView>("get_source_scan_task", {
    taskId,
  });
}

export async function listSourceScanTasks(): Promise<TaskView[]> {
  return await invoke<TaskView[]>("list_source_scan_tasks");
}

export async function cancelSourceScan(taskId: string): Promise<TaskView> {
  return await invoke<TaskView>("cancel_source_scan", { taskId });
}

const GIT_SOURCE_PULL_TASK_UPDATED_EVENT = "git-source-pull-task-updated";

export async function startGitSourcePull(
  sourceIds: string[],
): Promise<GitSourcePullTaskSnapshot> {
  return await invoke<GitSourcePullTaskSnapshot>("start_git_source_pull", {
    sourceIds,
  });
}

export async function getGitSourcePullTask(
  taskId: string,
): Promise<GitSourcePullTaskSnapshot> {
  return await invoke<GitSourcePullTaskSnapshot>("get_git_source_pull_task", {
    taskId,
  });
}

export async function listGitSourcePullTasks(): Promise<
  GitSourcePullTaskSnapshot[]
> {
  return await invoke<GitSourcePullTaskSnapshot[]>(
    "list_git_source_pull_tasks",
  );
}

export async function cancelGitSourcePull(
  taskId: string,
): Promise<GitSourcePullTaskSnapshot> {
  return await invoke<GitSourcePullTaskSnapshot>("cancel_git_source_pull", {
    taskId,
  });
}

export function subscribeGitSourcePullTasks(
  listener: (snapshot: GitSourcePullTaskSnapshot) => void,
) {
  return listen<GitSourcePullTaskSnapshot>(
    GIT_SOURCE_PULL_TASK_UPDATED_EVENT,
    (event) => {
      listener(event.payload);
    },
  );
}
