import { columnOrNull, jsonAt, listTables, queryAll, tableColumns } from "./t3-sqlite.mjs";
import { sortProviderTurns } from "./prompt-unwrap.mjs";

const DRIVER = "codex";
const MIRROR_NAMESPACE = "thread:subagent:";

const THREADS = "orchestration_v2_projection_threads";
const PROVIDER_THREADS = "orchestration_v2_projection_provider_threads";
const PROVIDER_TURNS = "orchestration_v2_projection_provider_turns";
const PROVIDER_SESSIONS = "orchestration_v2_projection_provider_sessions";
const MESSAGES = "orchestration_v2_projection_messages";
const PROJECTS = "projection_projects";

function firstString(...values) {
  for (const value of values) {
    if (typeof value === "string" && value.trim()) return value.trim();
    if (typeof value === "number" && Number.isFinite(value)) return String(value);
  }
  return null;
}

function decodeUriSafe(text) {
  try {
    return decodeURIComponent(text);
  } catch {
    return text;
  }
}

function looksOpaqueId(value) {
  return typeof value === "string"
    && value.length > 0
    && !value.includes(":provider:")
    && !value.includes("/")
    && /^[A-Za-z0-9._:-]+$/.test(value);
}

/**
 * 提取底层原生会话标识。codex 的绑定是 UUID，但一律按不透明字符串处理，
 * 优先取 `payload.nativeThreadRef.nativeId`，其次取 ID 中的 `native-thread:` 段。
 */
export function extractNativeSessionId(value) {
  if (typeof value !== "string" || !value.trim()) return null;
  const decoded = decodeUriSafe(value).trim();
  const threadMatch = decoded.match(/native-thread:([^:?#/]+)/i);
  if (threadMatch?.[1]?.trim()) return threadMatch[1].trim();
  const turnMatch = decoded.match(/native-turn:([^:]+?)(?::turn:\d+)?$/i);
  if (turnMatch?.[1]?.trim() && !turnMatch[1].includes(":turn:")) return turnMatch[1].trim();
  const bareTurnMatch = decoded.match(/^(.+?):turn:\d+$/i);
  if (bareTurnMatch?.[1]?.trim()) return bareTurnMatch[1].trim();
  return looksOpaqueId(decoded) ? decoded : null;
}

function extractTurnNumber(value) {
  if (typeof value !== "string") return null;
  const decoded = decodeUriSafe(value);
  const match = decoded.match(/native-turn:[^:]*:turn:(\d+)/i) ?? decoded.match(/:turn:(\d+)$/i);
  return match ? Number.parseInt(match[1], 10) : null;
}

function extractProviderInstanceFromId(rawId) {
  if (typeof rawId !== "string") return null;
  const match = decodeUriSafe(rawId).match(/provider-instance:([^:]+):/i);
  return match?.[1]?.trim() || null;
}

function extractRunIdFromTurn(row) {
  const candidates = [row.payload_run_id, row.run_attempt_id, row.payload_node_id, row.node_id];
  for (const candidate of candidates) {
    if (typeof candidate !== "string") continue;
    const match = decodeUriSafe(candidate).match(/(run:thread:[^:]+:ordinal:\d+)/);
    if (match) return match[1];
  }
  return null;
}

export function codexConditions(columns, qualifier, { turn = false } = {}) {
  const conditions = [];
  const driverPath = turn ? "$.nativeTurnRef.driver" : "$.nativeThreadRef.driver";
  if (columns.has("provider")) conditions.push(`${qualifier}.provider = '${DRIVER}'`);
  if (columns.has("driver")) conditions.push(`${qualifier}.driver = '${DRIVER}'`);
  if (columns.has("provider_thread_id")) conditions.push(`${qualifier}.provider_thread_id LIKE '%:provider:${DRIVER}:%'`);
  if (turn && columns.has("provider_turn_id")) conditions.push(`${qualifier}.provider_turn_id LIKE '%:provider:${DRIVER}:%'`);
  if (columns.has("payload_json")) {
    conditions.push(`${jsonAt(`${qualifier}.payload_json`, driverPath)} = '${DRIVER}'`);
  }
  return conditions;
}

function buildOwnershipClause(dbPath, tables) {
  const clauses = [];
  if (tables.has(PROVIDER_THREADS)) {
    const columns = tableColumns(dbPath, PROVIDER_THREADS);
    const conditions = codexConditions(columns, "pt");
    if (conditions.length && columns.has("thread_id")) {
      clauses.push(`EXISTS (SELECT 1 FROM ${PROVIDER_THREADS} pt WHERE pt.thread_id = t.thread_id AND (${conditions.join(" OR ")}))`);
    }
  }
  if (tables.has(PROVIDER_TURNS)) {
    const columns = tableColumns(dbPath, PROVIDER_TURNS);
    const conditions = codexConditions(columns, "tn", { turn: true });
    if (conditions.length && columns.has("thread_id")) {
      clauses.push(`EXISTS (SELECT 1 FROM ${PROVIDER_TURNS} tn WHERE tn.thread_id = t.thread_id AND (${conditions.join(" OR ")}))`);
    }
  }
  return clauses.length ? clauses.join(" OR ") : null;
}

function buildCwdSubquery(dbPath, tables) {
  if (!tables.has(PROVIDER_SESSIONS)) return "NULL AS session_cwd";
  const columns = tableColumns(dbPath, PROVIDER_SESSIONS);
  if (!columns.has("thread_id") || !columns.has("payload_json")) return "NULL AS session_cwd";
  const conditions = ["ps.thread_id = t.thread_id", "json_valid(ps.payload_json)"];
  if (columns.has("provider")) conditions.push(`ps.provider = '${DRIVER}'`);
  else if (columns.has("driver")) conditions.push(`ps.driver = '${DRIVER}'`);
  return `(SELECT ${jsonAt("ps.payload_json", "$.cwd")} FROM ${PROVIDER_SESSIONS} ps WHERE ${conditions.join(" AND ")} LIMIT 1) AS session_cwd`;
}

function loadProjectRoots(dbPath, tables) {
  const roots = new Map();
  if (!tables.has(PROJECTS)) return roots;
  const columns = tableColumns(dbPath, PROJECTS);
  if (!columns.has("project_id")) return roots;
  const selects = [
    columnOrNull(columns, "project_id", "project_id", "p"),
    columnOrNull(columns, "workspace_root", "workspace_root", "p"),
  ];
  for (const row of queryAll(dbPath, `SELECT ${selects.join(", ")} FROM ${PROJECTS} p;`)) {
    if (row?.project_id) roots.set(row.project_id, row.workspace_root);
  }
  return roots;
}

function loadProviderThreads(dbPath, tables, threadId) {
  const byThread = new Map();
  const byProviderThread = new Map();
  if (!tables.has(PROVIDER_THREADS)) return { byThread, byProviderThread };
  const columns = tableColumns(dbPath, PROVIDER_THREADS);
  if (!columns.has("provider_thread_id")) return { byThread, byProviderThread };

  const conditions = codexConditions(columns, "pt");
  if (!conditions.length) return { byThread, byProviderThread };

  const wheres = [`(${conditions.join(" OR ")})`];
  const params = [];
  if (threadId) {
    if (!columns.has("thread_id")) return { byThread, byProviderThread };
    wheres.push("pt.thread_id = ?");
    params.push(threadId);
  }

  const selects = [
    columnOrNull(columns, "provider_thread_id", "provider_thread_id", "pt"),
    columnOrNull(columns, "thread_id", "thread_id", "pt"),
    columnOrNull(columns, "provider", "provider", "pt"),
    columnOrNull(columns, "driver", "driver", "pt"),
    columnOrNull(columns, "provider_instance_id", "provider_instance_id", "pt"),
    columnOrNull(columns, "updated_at", "updated_at", "pt"),
    columns.has("payload_json") ? `${jsonAt("pt.payload_json", "$.nativeThreadRef.nativeId")} AS payload_native_id` : "NULL AS payload_native_id",
    columns.has("payload_json") ? `${jsonAt("pt.payload_json", "$.driver")} AS payload_driver` : "NULL AS payload_driver",
    columns.has("payload_json") ? `${jsonAt("pt.payload_json", "$.providerInstanceId")} AS payload_instance_id` : "NULL AS payload_instance_id",
    columns.has("payload_json") ? `${jsonAt("pt.payload_json", "$.createdAt")} AS payload_created_at` : "NULL AS payload_created_at",
  ];

  for (const row of queryAll(dbPath, `SELECT ${selects.join(", ")} FROM ${PROVIDER_THREADS} pt WHERE ${wheres.join(" AND ")};`, params)) {
    const info = {
      providerThreadId: row.provider_thread_id,
      threadId: row.thread_id ?? null,
      providerInstanceId: firstString(row.provider_instance_id, row.payload_instance_id),
      nativeId: firstString(extractNativeSessionId(row.payload_native_id), extractNativeSessionId(row.provider_thread_id)),
      createdAt: row.payload_created_at ?? null,
      updatedAt: row.updated_at ?? null,
    };
    if (info.providerThreadId) byProviderThread.set(info.providerThreadId, info);
    if (info.threadId) {
      const list = byThread.get(info.threadId) ?? [];
      list.push(info);
      byThread.set(info.threadId, list);
    }
  }
  return { byThread, byProviderThread };
}

function loadTurns(dbPath, tables, providerThreads, threadId) {
  const turnsByThread = new Map();
  if (!tables.has(PROVIDER_TURNS)) return turnsByThread;
  const columns = tableColumns(dbPath, PROVIDER_TURNS);
  if (!columns.has("thread_id")) return turnsByThread;

  const conditions = codexConditions(columns, "tn", { turn: true });
  if (!conditions.length) return turnsByThread;

  const wheres = [`(${conditions.join(" OR ")})`];
  const params = [];
  if (threadId) {
    wheres.push("tn.thread_id = ?");
    params.push(threadId);
  }

  const selects = [
    columnOrNull(columns, "provider_turn_id", "provider_turn_id", "tn"),
    columnOrNull(columns, "thread_id", "thread_id", "tn"),
    columnOrNull(columns, "provider_thread_id", "provider_thread_id", "tn"),
    columnOrNull(columns, "node_id", "node_id", "tn"),
    columnOrNull(columns, "run_attempt_id", "run_attempt_id", "tn"),
    columnOrNull(columns, "ordinal", "ordinal", "tn"),
    columnOrNull(columns, "started_at", "started_at", "tn"),
    columnOrNull(columns, "completed_at", "completed_at", "tn"),
    columns.has("payload_json") ? `${jsonAt("tn.payload_json", "$.nativeTurnRef.nativeId")} AS payload_native_turn_id` : "NULL AS payload_native_turn_id",
    columns.has("payload_json") ? `${jsonAt("tn.payload_json", "$.nativeTurnRef.driver")} AS payload_driver` : "NULL AS payload_driver",
    columns.has("payload_json") ? `${jsonAt("tn.payload_json", "$.runId")} AS payload_run_id` : "NULL AS payload_run_id",
    columns.has("payload_json") ? `${jsonAt("tn.payload_json", "$.nodeId")} AS payload_node_id` : "NULL AS payload_node_id",
    columns.has("payload_json") ? `${jsonAt("tn.payload_json", "$.startedAt")} AS payload_started_at` : "NULL AS payload_started_at",
    columns.has("payload_json") ? `${jsonAt("tn.payload_json", "$.completedAt")} AS payload_completed_at` : "NULL AS payload_completed_at",
  ];
  const orderClause = columns.has("ordinal")
    ? ` ORDER BY tn.ordinal ASC${columns.has("started_at") ? ", tn.started_at ASC" : ""}`
    : "";
  const rows = queryAll(
    dbPath,
    `SELECT ${selects.join(", ")} FROM ${PROVIDER_TURNS} tn WHERE ${wheres.join(" AND ")}${orderClause};`,
    params,
  );

  for (const row of rows) {
    const providerThread = providerThreads.byProviderThread.get(row.provider_thread_id);
    const driver = firstString(row.payload_driver, providerThread?.driver, providerThread?.provider);
    const isCodex = driver === DRIVER
      || String(row.provider_turn_id ?? "").includes(`:provider:${DRIVER}:`)
      || String(row.provider_thread_id ?? "").includes(`:provider:${DRIVER}:`);
    if (!isCodex) continue;

    const nativeSessionId = firstString(
      extractNativeSessionId(row.payload_native_turn_id),
      extractNativeSessionId(providerThread?.nativeId),
      extractNativeSessionId(row.provider_thread_id),
      extractNativeSessionId(row.provider_turn_id),
    );
    if (!nativeSessionId) continue;

    const list = turnsByThread.get(row.thread_id) ?? [];
    list.push({
      ordinal: Number.isInteger(row.ordinal) ? row.ordinal : list.length + 1,
      nativeSessionId,
      nativeTurnNumber: extractTurnNumber(row.payload_native_turn_id) ?? extractTurnNumber(row.provider_turn_id),
      providerInstanceId: firstString(
        providerThread?.providerInstanceId,
        extractProviderInstanceFromId(row.provider_turn_id),
        extractProviderInstanceFromId(row.provider_thread_id),
      ),
      nodeId: firstString(row.node_id, row.payload_node_id),
      runId: extractRunIdFromTurn(row),
      startedAt: row.started_at ?? row.payload_started_at ?? null,
      completedAt: row.completed_at ?? row.payload_completed_at ?? null,
    });
    turnsByThread.set(row.thread_id, list);
  }
  return turnsByThread;
}

function buildDelegation(row) {
  const parentThreadId = firstString(row.payload_parent_thread_id);
  const delegatedFrom = firstString(row.payload_delegated_from);
  const relationship = firstString(row.payload_relationship);
  const creationSource = firstString(row.payload_creation_source);
  if (!parentThreadId && !delegatedFrom && !(relationship === "subagent" && creationSource !== "provider")) {
    return null;
  }
  return {
    parentThreadId,
    delegatedFrom,
    relationshipToParent: relationship,
    creationSource,
  };
}

function importBaseOf(threadId) {
  const match = String(threadId ?? "").match(/^import:[^:]+:(.+)$/);
  return match ? match[1] : null;
}

/**
 * 列表阶段：SQL 侧按驱动过滤并排除原生子代理镜像行，只取短元数据与轮次序信息。
 * 消息正文与重型执行项表在列表阶段完全不触碰。
 */
export function loadCodexThreads(dbPath, options = {}) {
  const threadId = options.threadId ?? null;
  const includeDeleted = options.includeDeleted === true;
  const includeImport = options.includeImport === true;
  const tables = listTables(dbPath);
  if (!tables.has(THREADS)) return [];
  const columns = tableColumns(dbPath, THREADS);
  if (!columns.has("thread_id")) return [];

  const hasPayload = columns.has("payload_json");
  const wheres = [];
  const params = [];
  if (!includeDeleted) {
    if (columns.has("deleted_at")) wheres.push("t.deleted_at IS NULL");
    if (hasPayload) wheres.push(`${jsonAt("t.payload_json", "$.deletedAt")} IS NULL`);
  }
  wheres.push(`t.thread_id NOT LIKE '${MIRROR_NAMESPACE}%'`);
  if (hasPayload) {
    wheres.push(`NOT (COALESCE(${jsonAt("t.payload_json", "$.creationSource")}, '') = 'provider' AND COALESCE(${jsonAt("t.payload_json", "$.lineage.relationshipToParent")}, '') = 'subagent')`);
  }
  if (!includeImport) wheres.push("t.thread_id NOT LIKE 'import:%'");
  if (threadId) {
    wheres.push("t.thread_id = ?");
    params.push(threadId);
  }
  const ownership = buildOwnershipClause(dbPath, tables);
  if (!ownership) return [];
  wheres.push(`(${ownership})`);

  const selects = [
    columnOrNull(columns, "thread_id", "thread_id"),
    columnOrNull(columns, "project_id", "project_id"),
    columnOrNull(columns, "title", "title"),
    columnOrNull(columns, "default_provider", "default_provider"),
    columnOrNull(columns, "provider_instance_id", "provider_instance_id"),
    columnOrNull(columns, "created_at", "created_at"),
    columnOrNull(columns, "updated_at", "updated_at"),
    columnOrNull(columns, "archived_at", "archived_at"),
    hasPayload ? `${jsonAt("t.payload_json", "$.worktreePath")} AS payload_worktree_path` : "NULL AS payload_worktree_path",
    hasPayload ? `${jsonAt("t.payload_json", "$.providerInstanceId")} AS payload_instance_id` : "NULL AS payload_instance_id",
    hasPayload ? `${jsonAt("t.payload_json", "$.title")} AS payload_title` : "NULL AS payload_title",
    hasPayload ? `${jsonAt("t.payload_json", "$.createdAt")} AS payload_created_at` : "NULL AS payload_created_at",
    hasPayload ? `${jsonAt("t.payload_json", "$.updatedAt")} AS payload_updated_at` : "NULL AS payload_updated_at",
    hasPayload ? `${jsonAt("t.payload_json", "$.archivedAt")} AS payload_archived_at` : "NULL AS payload_archived_at",
    hasPayload ? `${jsonAt("t.payload_json", "$.creationSource")} AS payload_creation_source` : "NULL AS payload_creation_source",
    hasPayload ? `${jsonAt("t.payload_json", "$.historyOrigin")} AS payload_history_origin` : "NULL AS payload_history_origin",
    hasPayload ? `${jsonAt("t.payload_json", "$.lineage.relationshipToParent")} AS payload_relationship` : "NULL AS payload_relationship",
    hasPayload ? `${jsonAt("t.payload_json", "$.lineage.parentThreadId")} AS payload_parent_thread_id` : "NULL AS payload_parent_thread_id",
    hasPayload ? `${jsonAt("t.payload_json", "$.lineage.delegatedFrom")} AS payload_delegated_from` : "NULL AS payload_delegated_from",
    buildCwdSubquery(dbPath, tables),
  ];
  const rows = queryAll(dbPath, `SELECT ${selects.join(", ")} FROM ${THREADS} t WHERE ${wheres.join(" AND ")};`, params);
  if (!rows.length) return [];

  const projectRoots = loadProjectRoots(dbPath, tables);
  const providerThreads = loadProviderThreads(dbPath, tables, threadId);
  const turnsByThread = loadTurns(dbPath, tables, providerThreads, threadId);

  const threads = [];
  for (const row of rows) {
    const providerThreadList = providerThreads.byThread.get(row.thread_id) ?? [];
    const threadTurns = [...(turnsByThread.get(row.thread_id) ?? [])];
    if (threadTurns.length === 0) {
      for (const pt of providerThreadList) {
        if (!pt.nativeId) continue;
        threadTurns.push({
          ordinal: threadTurns.length + 1,
          nativeSessionId: pt.nativeId,
          nativeTurnNumber: null,
          providerInstanceId: pt.providerInstanceId,
          nodeId: null,
          runId: null,
          startedAt: pt.createdAt,
          completedAt: pt.updatedAt,
        });
      }
    }
    if (threadTurns.length === 0) continue;
    const sortedTurns = sortProviderTurns(threadTurns);

    const importBase = importBaseOf(row.thread_id);
    threads.push({
      threadId: row.thread_id,
      projectId: row.project_id,
      title: firstString(row.title, row.payload_title),
      providerInstanceId: firstString(
        row.provider_instance_id,
        row.payload_instance_id,
        sortedTurns[0]?.providerInstanceId,
        providerThreadList[0]?.providerInstanceId,
      ) ?? DRIVER,
      worktreePath: firstString(row.payload_worktree_path),
      workspaceRoot: firstString(projectRoots.get(row.project_id), row.session_cwd),
      createdAt: row.created_at ?? row.payload_created_at ?? null,
      updatedAt: row.updated_at ?? row.payload_updated_at ?? null,
      archivedAt: row.archived_at ?? row.payload_archived_at ?? null,
      isImport: Boolean(importBase) || firstString(row.payload_history_origin) === "v1_import",
      importBase,
      nativeTurns: sortedTurns,
      delegation: buildDelegation(row),
    });
  }
  return threads;
}

/**
 * 读取阶段：仅对单个目标线程点查干净用户原话，正文取 `payload_json.text`（兼容 text 列）。
 */
export function loadCodexUserMessages(dbPath, threadId) {
  if (!threadId) return [];
  const tables = listTables(dbPath);
  if (!tables.has(MESSAGES)) return [];
  const columns = tableColumns(dbPath, MESSAGES);
  if (!columns.has("thread_id")) return [];

  const hasText = columns.has("text");
  const hasPayload = columns.has("payload_json");
  const textExpr = hasText && hasPayload
    ? `COALESCE(NULLIF(m.text, ''), ${jsonAt("m.payload_json", "$.text")})`
    : hasText
      ? "m.text"
      : hasPayload
        ? jsonAt("m.payload_json", "$.text")
        : "NULL";

  const selects = [
    columnOrNull(columns, "message_id", "message_id", "m"),
    columnOrNull(columns, "run_id", "run_id", "m"),
    columnOrNull(columns, "node_id", "node_id", "m"),
    columnOrNull(columns, "created_at", "created_at", "m"),
    hasPayload ? `${jsonAt("m.payload_json", "$.runId")} AS payload_run_id` : "NULL AS payload_run_id",
    hasPayload ? `${jsonAt("m.payload_json", "$.nodeId")} AS payload_node_id` : "NULL AS payload_node_id",
    hasPayload ? `${jsonAt("m.payload_json", "$.createdAt")} AS payload_created_at` : "NULL AS payload_created_at",
    `${textExpr} AS message_text`,
  ];
  const wheres = ["m.thread_id = ?"];
  if (columns.has("role")) wheres.push("m.role = 'user'");
  const orderParts = [];
  if (columns.has("created_at")) orderParts.push("m.created_at ASC");
  if (columns.has("message_id")) orderParts.push("m.message_id ASC");
  const orderClause = orderParts.length ? ` ORDER BY ${orderParts.join(", ")}` : "";

  const messages = [];
  for (const row of queryAll(
    dbPath,
    `SELECT ${selects.join(", ")} FROM ${MESSAGES} m WHERE ${wheres.join(" AND ")}${orderClause};`,
    [threadId],
  )) {
    const text = firstString(row.message_text);
    if (!text) continue;
    messages.push({
      messageId: row.message_id,
      runId: firstString(row.run_id, row.payload_run_id),
      nodeId: firstString(row.node_id, row.payload_node_id),
      text,
      createdAt: row.created_at ?? row.payload_created_at ?? null,
    });
  }
  return messages;
}

