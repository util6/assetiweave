import { existsSync, statSync } from "node:fs";
import path from "node:path";
import { expandPath, fileUriToProjectPath, getHomeDir, isAppDataPath, isInternalExecutionPath } from "../../lib/paths.mjs";
import { firstNonEmptyString } from "../../lib/protocol.mjs";
import { listTables, queryAll, tableColumns } from "../../lib/sqlite.mjs";

const AIONUI_TEMP_WORKSPACE_PATTERN =
  /(?:[\\/]\.?aionui[\\/]conversations[\\/]|(?:antigravity|opencode|claude|codex)-temp-[a-z0-9-]+(?:[\\/]|$))/i;

export function isAionUiTempWorkspace(candidate) {
  if (!candidate || typeof candidate !== "string") return false;
  const normalized = candidate.replace(/\\/g, "/");
  return AIONUI_TEMP_WORKSPACE_PATTERN.test(normalized);
}

function parseJsonSafe(raw) {
  if (typeof raw !== "string" || !raw.trim()) return null;
  try {
    return JSON.parse(raw);
  } catch {
    return null;
  }
}

export function resolveAionUiDatabasePath() {
  const envHome = process.env.ASSETIWEAVE_AIONUI_HOME?.trim();
  if (envHome) {
    const resolved = path.resolve(expandPath(envHome));
    if (existsSync(resolved)) {
      try {
        if (statSync(resolved).isFile()) return resolved;
      } catch {}
      const candidate = path.join(resolved, "aionui-backend.db");
      if (existsSync(candidate)) return candidate;
    }
    return null;
  }

  const home = getHomeDir();
  const candidates = [
    path.join(home, ".aionui", "aionui-backend.db"),
    path.join(home, "Library", "Application Support", "AionUi", "aionui", "aionui-backend.db"),
    path.join(home, ".local", "share", "AionUi", "aionui", "aionui-backend.db"),
  ];
  for (const candidate of candidates) {
    try {
      if (existsSync(candidate) && statSync(candidate).isFile()) {
        return candidate;
      }
    } catch {}
  }
  return null;
}

function isValidRealProjectPath(candidate, projectKind) {
  if (!candidate || typeof candidate !== "string") return false;
  const trimmed = candidate.trim();
  if (!trimmed || projectKind === "temp") return false;
  if (isAionUiTempWorkspace(trimmed)) return false;
  if (isAppDataPath(trimmed) || isInternalExecutionPath(trimmed)) return false;
  return true;
}

export function loadAionUiMetadataIndex(dbPath = resolveAionUiDatabasePath()) {
  const index = new Map();
  if (!dbPath || !existsSync(dbPath)) return index;

  try {
    const tables = listTables(dbPath);
    if (!tables.has("conversations") || !tables.has("acp_session")) {
      return index;
    }

    const convCols = tableColumns(dbPath, "conversations");
    const acpCols = tableColumns(dbPath, "acp_session");
    if (!convCols.has("id") || !acpCols.has("conversation_id") || !acpCols.has("session_id")) {
      return index;
    }

    const hasProjects = tables.has("projects");
    const hasProjectExplorer = tables.has("project_explorer");
    const hasFolders = tables.has("folders");
    const hasTeams = tables.has("teams");

    const projectKindMap = new Map();
    if (hasProjects) {
      const projCols = tableColumns(dbPath, "projects");
      if (projCols.has("project_id") && projCols.has("kind")) {
        for (const row of queryAll(dbPath, "SELECT project_id, kind FROM projects;")) {
          if (row?.project_id) projectKindMap.set(row.project_id, row.kind ?? null);
        }
      }
    }

    const folderUriById = new Map();
    if (hasFolders) {
      const fCols = tableColumns(dbPath, "folders");
      if (fCols.has("folder_id") && fCols.has("resource_uri")) {
        for (const row of queryAll(dbPath, "SELECT folder_id, resource_uri FROM folders;")) {
          if (row?.folder_id && row?.resource_uri) {
            folderUriById.set(row.folder_id, fileUriToProjectPath(row.resource_uri));
          }
        }
      }
    }

    const projectWorkspaceMap = new Map();
    if (hasProjectExplorer && hasFolders) {
      const peCols = tableColumns(dbPath, "project_explorer");
      if (peCols.has("project_id") && peCols.has("folder_id")) {
        const whereRole = peCols.has("role") ? "WHERE role = 'workspace'" : "";
        for (const row of queryAll(dbPath, `SELECT project_id, folder_id FROM project_explorer ${whereRole};`)) {
          if (row?.project_id && row?.folder_id && !projectWorkspaceMap.has(row.project_id)) {
            const p = folderUriById.get(row.folder_id);
            if (p) projectWorkspaceMap.set(row.project_id, p);
          }
        }
      }
    }

    const teamWorkspaceMap = new Map();
    if (hasTeams) {
      const tCols = tableColumns(dbPath, "teams");
      if (tCols.has("id") && tCols.has("workspace")) {
        for (const row of queryAll(dbPath, "SELECT id, workspace FROM teams;")) {
          if (row?.id && row?.workspace) teamWorkspaceMap.set(row.id, row.workspace);
        }
      }
    }

    const selectFields = [
      "a.session_id AS native_session_id",
      acpCols.has("last_active_at") ? "a.last_active_at AS last_active_at" : "NULL AS last_active_at",
      "c.id AS conversation_id",
      convCols.has("name") ? "c.name AS name" : "NULL AS name",
      convCols.has("type") ? "c.type AS conv_type" : "NULL AS conv_type",
      convCols.has("extra") ? "c.extra AS extra" : "NULL AS extra",
      convCols.has("project_id") ? "c.project_id AS project_id" : "NULL AS project_id",
      convCols.has("folder_id") ? "c.folder_id AS folder_id" : "NULL AS folder_id",
      convCols.has("name_source") ? "c.name_source AS name_source" : "NULL AS name_source",
      convCols.has("updated_at") ? "c.updated_at AS updated_at" : "NULL AS updated_at",
      convCols.has("created_at") ? "c.created_at AS created_at" : "NULL AS created_at",
    ];

    const rows = queryAll(
      dbPath,
      `SELECT ${selectFields.join(", ")} FROM acp_session a JOIN conversations c ON c.id = a.conversation_id WHERE a.session_id IS NOT NULL AND trim(a.session_id) != '';`,
    );

    for (const row of rows) {
      const extra = parseJsonSafe(row.extra) ?? {};
      const backend = firstNonEmptyString(extra.backend, row.conv_type);
      if (backend !== "antigravity" && row.conv_type !== "antigravity") continue;

      const nativeId = String(row.native_session_id).trim().toLowerCase();
      if (!nativeId) continue;

      const projectKind = row.project_id ? projectKindMap.get(row.project_id) ?? null : null;
      const folderPath = row.folder_id ? folderUriById.get(row.folder_id) ?? null : null;
      const projectExplorerPath = row.project_id ? projectWorkspaceMap.get(row.project_id) ?? null : null;
      const extraWorkspace = typeof extra.workspace === "string" ? extra.workspace.trim() : null;
      const teamWorkspace = extra.teamId ? teamWorkspaceMap.get(extra.teamId) ?? null : null;

      let realProjectPath = null;
      for (const [candidate, kindHint] of [
        [folderPath, projectKind],
        [projectExplorerPath, projectKind],
        [extraWorkspace, isAionUiTempWorkspace(extraWorkspace) ? "temp" : null],
        [teamWorkspace, null],
      ]) {
        if (isValidRealProjectPath(candidate, kindHint)) {
          realProjectPath = candidate;
          break;
        }
      }

      const role = typeof extra.role === "string" ? extra.role.trim().toLowerCase() : null;
      const isTeamTeammate = role === "teammate";

      index.set(nativeId, {
        nativeSessionId: nativeId,
        conversationId: row.conversation_id,
        title: typeof row.name === "string" ? row.name.trim() : null,
        nameSource: row.name_source ?? null,
        updatedAt: row.updated_at ?? row.last_active_at ?? row.created_at ?? null,
        isTeamTeammate,
        teamId: extra.teamId ?? null,
        projectKind,
        realProjectPath,
      });
    }
  } catch {
    return new Map();
  }

  return index;
}
