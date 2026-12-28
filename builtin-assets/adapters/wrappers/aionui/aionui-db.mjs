/**
 * @file AionUI SQLite metadata index loader using host.sqlite & host.fs exclusively.
 * Zero node:* imports, zero process.env access, silent degradation on missing/corrupt DB.
 */

const AIONUI_TEMP_WORKSPACE_PATTERN =
  /(?:[\\/]\.?aionui[\\/]conversations[\\/]|(?:antigravity|opencode|claude|codex)-temp-[a-z0-9-]+(?:[\\/]|$))/i;

const INTERNAL_RUNTIME_SEGMENTS = [
  "/agent-executions/",
  "/agent-runs/",
  "/agent-runtimes/",
  "/smoke_workspace/",
  "/.system_generated/",
  "/test-scratch/",
  "/execution-scratch/",
  "/assetiweave-probe/",
];

const APP_DATA_SEGMENTS = [
  "/.assetiweave/",
  "/library/application support/assetiweave/",
  "/.gemini/",
  "/.codebuddy/",
  "/.claude/",
  "/.codex/",
];

function joinPath(dir, name) {
  const clean = String(dir ?? "").replace(/[\\/]+$/, "");
  return clean ? `${clean}/${name}` : String(name ?? "");
}

const _warnedSandboxPaths = new Set();

function warnIfSandboxDenied(host, filePath, err) {
  const msg = String(err?.message ?? err ?? "");
  if (!msg.includes("escapes allowed roots")) return;
  const key = `${filePath}\0${msg}`;
  if (_warnedSandboxPaths.has(key)) return;
  _warnedSandboxPaths.add(key);
  host?.warn?.(`aionui sandbox denied path ${filePath}: ${msg}`);
}

function safeStat(host, filePath) {
  if (!filePath || typeof filePath !== "string") return null;
  try {
    return host.fs.stat(filePath);
  } catch (err) {
    warnIfSandboxDenied(host, filePath, err);
    return null;
  }
}

function queryAll(host, dbPath, sql, params = []) {
  const st = safeStat(host, dbPath);
  if (!st || !st.isFile) return [];
  try {
    return host.sqlite.query(dbPath, sql, params) || [];
  } catch (err) {
    warnIfSandboxDenied(host, dbPath, err);
    return [];
  }
}

function listTables(host, dbPath) {
  return new Set(
    queryAll(host, dbPath, "SELECT name FROM sqlite_master WHERE type='table';")
      .map((row) => row?.name)
      .filter((name) => typeof name === "string"),
  );
}

function tableColumns(host, dbPath, tableName) {
  if (!/^[A-Za-z0-9_]+$/.test(String(tableName ?? ""))) return new Set();
  return new Set(
    queryAll(host, dbPath, `PRAGMA table_info(${tableName});`)
      .map((row) => row?.name)
      .filter((name) => typeof name === "string"),
  );
}

function parseJsonObject(value) {
  if (typeof value !== "string") return null;
  const text = value.trim();
  if (!text.startsWith("{")) return null;
  try {
    const parsed = JSON.parse(text);
    return parsed && typeof parsed === "object" && !Array.isArray(parsed) ? parsed : null;
  } catch {
    return null;
  }
}

function firstNonEmptyString(...values) {
  for (const value of values) {
    if (typeof value === "string" && value.trim()) return value.trim();
  }
  return null;
}

function isInternalPath(candidate) {
  if (!candidate || typeof candidate !== "string") return false;
  const norm = candidate.replace(/\\/g, "/").toLowerCase();
  const padded = `${norm}/`;
  if (INTERNAL_RUNTIME_SEGMENTS.some((seg) => padded.includes(seg))) return true;
  const probeIdx = padded.indexOf("/probe/");
  if (probeIdx >= 0 && probeIdx + "/probe/".length < padded.length) return true;
  return norm.includes("/mock_");
}

function isAppDataPath(candidate) {
  if (!candidate || typeof candidate !== "string") return false;
  const norm = candidate.replace(/\\/g, "/").toLowerCase();
  const trimmed = norm.replace(/\/+$/, "");
  return (
    APP_DATA_SEGMENTS.some((seg) => norm.includes(seg))
    || trimmed.endsWith("/.assetiweave")
  );
}

function fileUriToProjectPath(uri) {
  if (!uri || typeof uri !== "string") return null;
  const trimmed = uri.trim();
  if (!trimmed.startsWith("file://")) {
    if (trimmed.startsWith("/") || /^[A-Za-z]:[\\/]/.test(trimmed)) return trimmed;
    return null;
  }
  let rest = trimmed.slice("file://".length);
  if (/^localhost\//i.test(rest)) {
    rest = rest.slice("localhost".length);
  } else if (!rest.startsWith("/")) {
    const slash = rest.indexOf("/");
    rest = slash >= 0 ? rest.slice(slash) : `/${rest}`;
  }
  let decoded = rest;
  try {
    decoded = decodeURIComponent(rest);
  } catch {}
  if (/^\/[A-Za-z]:[\\/]/.test(decoded)) return decoded.slice(1);
  return decoded;
}

export function isAionUiTempWorkspace(candidate) {
  if (!candidate || typeof candidate !== "string") return false;
  const normalized = candidate.replace(/\\/g, "/");
  return AIONUI_TEMP_WORKSPACE_PATTERN.test(normalized);
}

export function resolveAionUiDatabasePath(host, source = null) {
  const configured = typeof source?.config?.aionui_home === "string"
    ? source.config.aionui_home.trim()
    : "";
  if (configured) {
    const resolved = host.path.normalize(host.path.expandHome(configured));
    const st = safeStat(host, resolved);
    if (!st || !st.exists) return null;
    if (st.isFile) return resolved;
    const candidate = joinPath(resolved, "aionui-backend.db");
    return safeStat(host, candidate)?.isFile ? candidate : null;
  }

  const candidates = [
    host.path.normalize(host.path.expandHome("~/.aionui/aionui-backend.db")),
    host.path.normalize(host.path.expandHome("~/Library/Application Support/AionUi/aionui/aionui-backend.db")),
    host.path.normalize(host.path.expandHome("~/.local/share/AionUi/aionui/aionui-backend.db")),
  ];
  for (const candidate of candidates) {
    if (safeStat(host, candidate)?.isFile) return candidate;
  }
  return null;
}

function isValidRealProjectPath(candidate, projectKind) {
  if (!candidate || typeof candidate !== "string") return false;
  const trimmed = candidate.trim();
  if (!trimmed || projectKind === "temp") return false;
  if (isAionUiTempWorkspace(trimmed)) return false;
  if (isAppDataPath(trimmed) || isInternalPath(trimmed)) return false;
  return true;
}

export function loadAionUiMetadataIndex(host, dbPath) {
  const index = new Map();
  if (!dbPath || !safeStat(host, dbPath)?.isFile) return index;

  try {
    const tables = listTables(host, dbPath);
    if (!tables.has("conversations") || !tables.has("acp_session")) {
      return index;
    }

    const convCols = tableColumns(host, dbPath, "conversations");
    const acpCols = tableColumns(host, dbPath, "acp_session");
    if (!convCols.has("id") || !acpCols.has("conversation_id") || !acpCols.has("session_id")) {
      return index;
    }

    const projectKindMap = new Map();
    if (tables.has("projects")) {
      const projCols = tableColumns(host, dbPath, "projects");
      if (projCols.has("project_id") && projCols.has("kind")) {
        for (const row of queryAll(host, dbPath, "SELECT project_id, kind FROM projects;")) {
          if (row?.project_id) projectKindMap.set(row.project_id, row.kind ?? null);
        }
      }
    }

    const folderUriById = new Map();
    if (tables.has("folders")) {
      const fCols = tableColumns(host, dbPath, "folders");
      if (fCols.has("folder_id") && fCols.has("resource_uri")) {
        for (const row of queryAll(host, dbPath, "SELECT folder_id, resource_uri FROM folders;")) {
          if (row?.folder_id && row?.resource_uri) {
            folderUriById.set(row.folder_id, fileUriToProjectPath(row.resource_uri));
          }
        }
      }
    }

    const projectWorkspaceMap = new Map();
    if (tables.has("project_explorer") && tables.has("folders")) {
      const peCols = tableColumns(host, dbPath, "project_explorer");
      if (peCols.has("project_id") && peCols.has("folder_id")) {
        const whereRole = peCols.has("role") ? "WHERE role = 'workspace'" : "";
        for (const row of queryAll(host, dbPath, `SELECT project_id, folder_id FROM project_explorer ${whereRole};`)) {
          if (row?.project_id && row?.folder_id && !projectWorkspaceMap.has(row.project_id)) {
            const p = folderUriById.get(row.folder_id);
            if (p) projectWorkspaceMap.set(row.project_id, p);
          }
        }
      }
    }

    const teamWorkspaceMap = new Map();
    if (tables.has("teams")) {
      const tCols = tableColumns(host, dbPath, "teams");
      if (tCols.has("id") && tCols.has("workspace")) {
        for (const row of queryAll(host, dbPath, "SELECT id, workspace FROM teams;")) {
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
      host,
      dbPath,
      `SELECT ${selectFields.join(", ")} FROM acp_session a JOIN conversations c ON c.id = a.conversation_id WHERE a.session_id IS NOT NULL AND trim(a.session_id) != '';`,
    );

    for (const row of rows) {
      const extra = parseJsonObject(row.extra) ?? {};
      const backend = firstNonEmptyString(extra.backend, row.conv_type);
      if (backend !== "antigravity") continue;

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
