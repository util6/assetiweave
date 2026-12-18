import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type {
  RemoteSkillAcquireTaskSnapshot,
  SkillAcquireResult,
  SkillRemoteSource,
  SkillSearchResult,
} from "../../types";
import { isTauriRuntime } from "../runtime";

export async function searchSkills(
  query: string,
  limit = 8,
  provider = "github",
): Promise<SkillSearchResult> {
  const trimmedQuery = query.trim();
  if (!trimmedQuery) {
    throw new Error("Skill search query is required");
  }

  try {
    return await invoke<SkillSearchResult>("search_skills", {
      params: { query: trimmedQuery, provider, limit },
    });
  } catch (error) {
    if (isTauriRuntime()) {
      throw error;
    }

    return fallbackSkillSearch(trimmedQuery);
  }
}

export async function acquireSkill(params: {
  url: string;
  branch?: string | null;
  path?: string | null;
  name?: string | null;
  dryRun?: boolean;
}): Promise<SkillAcquireResult> {
  const payload = skillAcquirePayload(params);

  try {
    let task = await startSkillAcquire(params);
    for (;;) {
      if (task.status === "completed" && task.result) {
        return task.result;
      }
      if (task.status === "failed" || task.status === "cancelled") {
        throw new Error(task.error?.message ?? "Skill acquire task failed");
      }
      await new Promise((resolve) => window.setTimeout(resolve, 150));
      const next = await getSkillAcquireTask(task.id);
      if (!next) {
        throw new Error("Skill acquire task disappeared");
      }
      task = next;
    }
  } catch (error) {
    if (isTauriRuntime()) {
      throw error;
    }

    return fallbackSkillAcquire(payload);
  }
}

export async function startSkillAcquire(params: {
  url: string;
  branch?: string | null;
  path?: string | null;
  name?: string | null;
  dryRun?: boolean;
}): Promise<RemoteSkillAcquireTaskSnapshot> {
  return await invoke<RemoteSkillAcquireTaskSnapshot>("start_skill_acquire", {
    params: skillAcquirePayload(params),
  });
}

export async function getSkillAcquireTask(
  taskId?: string,
): Promise<RemoteSkillAcquireTaskSnapshot | null> {
  return await invoke<RemoteSkillAcquireTaskSnapshot | null>(
    "get_skill_acquire_task",
    {
      taskId: taskId ?? null,
    },
  );
}

export async function listSkillAcquireTasks(): Promise<
  RemoteSkillAcquireTaskSnapshot[]
> {
  return await invoke<RemoteSkillAcquireTaskSnapshot[]>(
    "list_skill_acquire_tasks",
  );
}

export async function cancelSkillAcquireTask(
  taskId: string,
): Promise<RemoteSkillAcquireTaskSnapshot> {
  return await invoke<RemoteSkillAcquireTaskSnapshot>(
    "cancel_skill_acquire_task",
    { taskId },
  );
}

export function subscribeSkillAcquireTasks(
  listener: (snapshot: RemoteSkillAcquireTaskSnapshot) => void,
) {
  return listen<RemoteSkillAcquireTaskSnapshot>(
    "skill-remote://acquire-task-updated",
    (event) => {
      listener(event.payload);
    },
  );
}

export async function listSkillRemoteSources(): Promise<SkillRemoteSource[]> {
  return await invoke<SkillRemoteSource[]>("list_skill_remote_sources");
}

export async function checkSkillRemoteSources(
  assetId?: string | null,
): Promise<SkillRemoteSource[]> {
  const trimmedAssetId = assetId?.trim();
  return await invoke<SkillRemoteSource[]>("check_skill_remote_sources", {
    params: trimmedAssetId ? { asset_id: trimmedAssetId } : {},
  });
}

function skillAcquirePayload(params: {
  url: string;
  branch?: string | null;
  path?: string | null;
  name?: string | null;
  dryRun?: boolean;
}) {
  return {
    url: params.url,
    branch: params.branch?.trim() || null,
    path: params.path?.trim() || null,
    name: params.name?.trim() || null,
    dry_run: params.dryRun ?? false,
    yes: params.dryRun ? false : true,
  };
}

function fallbackSkillSearch(query: string): SkillSearchResult {
  const normalizedQuery = query.toLowerCase();
  const candidates = [
    {
      acquire_command:
        "aiwc skill acquire --url https://github.com/browser-act/skills --yes",
      clone_url: "https://github.com/browser-act/skills.git",
      default_branch: "main",
      description: "Browser automation and agent workflow skills.",
      match_reason:
        "Repository fallback: preview data for non-Tauri development",
      name: "browser-act/skills",
      stars: 2032,
      url: "https://github.com/browser-act/skills",
    },
    {
      acquire_command:
        "aiwc skill acquire --url https://github.com/util6/util6-agents/tree/main/skills/browser --yes",
      clone_url: "https://github.com/util6/util6-agents.git",
      default_branch: "main",
      description:
        "Personal agent skill collection with browser and workflow helpers.",
      match_reason:
        "Resolved concrete Skill directory from skills/browser/SKILL.md",
      name: "util6/util6-agents/skills/browser",
      path: "skills/browser",
      stars: 0,
      url: "https://github.com/util6/util6-agents/tree/main/skills/browser",
    },
  ].filter(
    (candidate) =>
      `${candidate.name} ${candidate.description}`
        .toLowerCase()
        .includes(normalizedQuery) || normalizedQuery.length > 0,
  );

  return {
    candidates,
    provider: "github",
    query,
    warnings: [],
  };
}

function fallbackSkillAcquire(params: {
  url: string;
  branch?: string | null;
  path?: string | null;
  name?: string | null;
  dry_run: boolean;
}): SkillAcquireResult {
  const pathParts = params.path?.split("/").filter(Boolean) ?? [];
  const urlParts = params.url.split("/").filter(Boolean);
  const inferredName =
    params.name ||
    pathParts[pathParts.length - 1] ||
    urlParts[urlParts.length - 1] ||
    "downloaded-skill";
  return {
    branch: params.branch ?? "main",
    dry_run: params.dry_run,
    name: inferredName,
    path: params.path ?? null,
    provider: "github",
    repo_url: params.url.endsWith(".git")
      ? params.url
      : `${params.url.replace(/\/tree\/.*$/, "")}.git`,
    security_notice:
      "Review the remote Skill contents before importing; AssetIWeave does not execute or trust remote code automatically.",
    skill_path: `~/.assetiweave/skills/staging/${inferredName}`,
    staging_path: `~/.assetiweave/skills/staging/${inferredName}`,
    url: params.url,
    import: params.dry_run
      ? undefined
      : {
          dry_run: false,
          asset: {
            stored_path: `~/.assetiweave/skills/downloaded/${inferredName}`,
            content_hash: null,
            discovered_at: new Date().toISOString(),
            entry_file: "SKILL.md",
            format: "directory",
            id: `fallback-${inferredName}`,
            kind: "skill",
            name: inferredName,
            relative_path: `downloaded/${inferredName}`,
            source_id: "assetiweave-library-skills",
            updated_at: new Date().toISOString(),
          },
        },
  };
}
