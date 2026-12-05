import { isUuidDir } from "../../lib/paths.mjs";
import { firstNonEmptyString } from "../../lib/protocol.mjs";
import { listTables, queryAll, tableColumns } from "../../lib/sqlite.mjs";
import { sortProviderTurns } from "./prompt-unwrap.mjs";

const DRIVER = "antigravity";
const MIRROR_NAMESPACE = "thread:subagent:";

const THREADS = "orchestration_v2_projection_threads";
const PROVIDER_THREADS = "orchestration_v2_projection_provider_threads";
const PROVIDER_TURNS = "orchestration_v2_projection_provider_turns";
const PROVIDER_SESSIONS = "orchestration_v2_projection_provider_sessions";
const MESSAGES = "orchestration_v2_projection_messages";
const PROJECTS = "projection_projects";

function decodeUriSafe(text) {
  try {
    return decodeURIComponent(text);
  } catch {
    return text;
  }
}

function extractUuidFromText(text) {
  if (typeof text !== "string") return null;
  const decoded = decodeUriSafe(text);
  const match = decoded.match(/([0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})(?::turn:(\d+))?$/i);
  if (match && isUuidDir(match[1])) {
    return { uuid: match[1].toLowerCase(), turnNumber: match[2] ? parseInt(match[2], 10) : null };
  }
  const threadMatch = decoded.match(/native-thread:([0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})/i);
  if (threadMatch && isUuidDir(threadMatch[1])) {
    return { uuid: threadMatch[1].toLowerCase(), turnNumber: null };
  }
  const turnMatch = decoded.match(/([0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}):turn:(\d+)/i);
  if (turnMatch && isUuidDir(turnMatch[1])) {
    return { uuid: turnMatch[1].toLowerCase(), turnNumber: parseInt(turnMatch[2], 10) };
  }
  return null;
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

// 只提取短标量字段；表达式始终限定在本模块的常量 JSON 路径上，不接受外部输入。
function jsonAt(qualifiedColumn, jsonPath) {
  return `(CASE WHEN json_valid(${qualifiedColumn}) THEN json_extract(${qualifiedColumn}, '${jsonPath}') END)`;
}

function columnOrNull(columns, name, alias = name, qualifier = "t") {
  return columns.has(name) ? `${qualifier}.${name} AS ${alias}` : `NULL AS ${alias}`;
}

function antigravityTurnSql(columns, qualifier) {
  const conditions = [];
  if (columns.has("provider_turn_id")) conditions.push(`${qualifier}.provider_turn_id LIKE '%:provider:${DRIVER}:%'`);
  if (columns.has("provider_thread_id")) conditions.push(`${qualifier}.provider_thread_id LIKE '%:provider:${DRIVER}:%'`);
  if (columns.has("payload_json")) {
    conditions.push(`${jsonAt(`${qualifier}.payload_json`, "$.nativeTurnRef.driver")} = '${DRIVER}'`);
  }
  return conditions;
}

function buildOwnershipClause(dbPath, tables) {
  const clauses = [];
  if (tables.has(PROVIDER_THREADS)) {
    const columns = tableColumns(dbPath, PROVIDER_THREADS);
    const conditions = [];
    if (columns.has("provider")) conditions.push(`pt.provider = '${DRIVER}'`);
    if (columns.has("driver")) conditions.push(`pt.driver = '${DRIVER}'`);
    if (columns.has("provider_thread_id")) conditions.push(`pt.provider_thread_id LIKE '%:provider:${DRIVER}:%'`);
    if (conditions.length && columns.has("thread_id")) {
      clauses.push(`EXISTS (SELECT 1 FROM ${PROVIDER_THREADS} pt WHERE pt.thread_id = t.thread_id AND (${conditions.join(" OR ")}))`);
    }
  }
  if (tables.has(PROVIDER_TURNS)) {
    const columns = tableColumns(dbPath, PROVIDER_TURNS);
    const conditions = antigravityTurnSql(columns, "tn");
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

  const conditions = [];
  if (columns.has("provider")) conditions.push(`pt.provider = '${DRIVER}'`);
  if (columns.has("driver")) conditions.push(`pt.driver = '${DRIVER}'`);
  if (columns.has("provider_thread_id")) conditions.push(`pt.provider_thread_id LIKE '%:provider:${DRIVER}:%'`);
  if (!conditions.length) return { byThread, byProviderThread };

  const params = [];
  const wheres = [`(${conditions.join(" OR ")})`];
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

  const rows = queryAll(dbPath, `SELECT ${selects.join(", ")} FROM ${PROVIDER_THREADS} pt WHERE ${wheres.join(" AND ")};`, params);
  for (const row of rows) {
    const info = {
      providerThreadId: row.provider_thread_id,
      threadId: row.thread_id ?? null,
      provider: firstNonEmptyString(row.provider, row.payload_driver),
      driver: firstNonEmptyString(row.driver, row.payload_driver),
      providerInstanceId: firstNonEmptyString(row.provider_instance_id, row.payload_instance_id),
      nativeId: firstNonEmptyString(row.payload_native_id),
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

  const conditions = antigravityTurnSql(columns, "tn");
  if (!conditions.length) return turnsByThread;

  const params = [];
  const wheres = [`(${conditions.join(" OR ")})`];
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
  const rows = queryAll(dbPath, `SELECT ${selects.join(", ")} FROM ${PROVIDER_TURNS} tn WHERE ${wheres.join(" AND ")}${orderClause};`, params);

  for (const row of rows) {
    const providerThread = providerThreads.byProviderThread.get(row.provider_thread_id);
    const driver = firstNonEmptyString(row.payload_driver, providerThread?.driver, providerThread?.provider);
    const isAntigravity = driver === DRIVER
      || String(row.provider_turn_id ?? "").includes(`:provider:${DRIVER}:`)
      || String(row.provider_thread_id ?? "").includes(`:provider:${DRIVER}:`);
    if (!isAntigravity) continue;

    const extracted = extractUuidFromText(row.payload_native_turn_id)
      || extractUuidFromText(row.provider_turn_id)
      || extractUuidFromText(providerThread?.nativeId)
      || extractUuidFromText(row.provider_thread_id);
    if (!extracted?.uuid) continue;

    const list = turnsByThread.get(row.thread_id) ?? [];
    list.push({
      ordinal: Number.isInteger(row.ordinal) ? row.ordinal : list.length + 1,
      nativeSessionId: extracted.uuid,
      nativeTurnNumber: extracted.turnNumber,
      providerInstanceId: firstNonEmptyString(
        providerThread?.providerInstanceId,
        extractProviderInstanceFromId(row.provider_turn_id),
        extractProviderInstanceFromId(row.provider_thread_id),
      ),
      nodeId: firstNonEmptyString(row.node_id, row.payload_node_id),
      runId: extractRunIdFromTurn(row),
      startedAt: row.started_at ?? row.payload_started_at ?? null,
      completedAt: row.completed_at ?? row.payload_completed_at ?? null,
    });
    turnsByThread.set(row.thread_id, list);
  }
  return turnsByThread;
}

function buildDelegation(row) {
  const parentThreadId = firstNonEmptyString(row.payload_parent_thread_id);
  const delegatedFrom = firstNonEmptyString(row.payload_delegated_from);
  const relationship = firstNonEmptyString(row.payload_relationship);
  const creationSource = firstNonEmptyString(row.payload_creation_source);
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

/**
 * 列表阶段：SQL 侧按驱动过滤并排除原生子代理镜像行，只取短元数据与轮次序信息。
 * 消息正文与重型执行项表在列表阶段完全不触碰。
 */
export function loadAntigravityThreads(dbPath, options = {}) {
  const threadId = options.threadId ?? null;
  const tables = listTables(dbPath);
  if (!tables.has(THREADS)) return [];
  const columns = tableColumns(dbPath, THREADS);
  if (!columns.has("thread_id")) return [];

  const hasPayload = columns.has("payload_json");
  const params = [];
  const wheres = [];
  if (columns.has("deleted_at")) wheres.push("t.deleted_at IS NULL");
  if (hasPayload) wheres.push(`${jsonAt("t.payload_json", "$.deletedAt")} IS NULL`);
  wheres.push(`t.thread_id NOT LIKE '${MIRROR_NAMESPACE}%'`);
  if (hasPayload) {
    wheres.push(`NOT (COALESCE(${jsonAt("t.payload_json", "$.creationSource")}, '') = 'provider' AND COALESCE(${jsonAt("t.payload_json", "$.lineage.relationshipToParent")}, '') = 'subagent')`);
  }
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
        const extracted = extractUuidFromText(pt.nativeId) || extractUuidFromText(pt.providerThreadId);
        if (!extracted?.uuid) continue;
        threadTurns.push({
          ordinal: threadTurns.length + 1,
          nativeSessionId: extracted.uuid,
          nativeTurnNumber: extracted.turnNumber,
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

    threads.push({
      threadId: row.thread_id,
      projectId: row.project_id,
      title: firstNonEmptyString(row.title, row.payload_title),
      defaultProvider: row.default_provider ?? null,
      providerInstanceId: firstNonEmptyString(
        row.provider_instance_id,
        row.payload_instance_id,
        sortedTurns[0]?.providerInstanceId,
        providerThreadList[0]?.providerInstanceId,
      ) ?? DRIVER,
      worktreePath: firstNonEmptyString(row.payload_worktree_path),
      workspaceRoot: firstNonEmptyString(
        projectRoots.get(row.project_id),
        row.session_cwd,
      ),
      createdAt: row.created_at ?? row.payload_created_at ?? null,
      updatedAt: row.updated_at ?? row.payload_updated_at ?? null,
      archivedAt: row.archived_at ?? row.payload_archived_at ?? null,
      antigravityTurns: sortedTurns,
      delegation: buildDelegation(row),
    });
  }
  return threads;
}

/**
 * 读取阶段：仅对单个目标线程点查干净用户原话，正文取 payload_json.text（兼容 text 列）。
 */
export function loadAntigravityUserMessages(dbPath, threadId) {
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
  for (const row of queryAll(dbPath, `SELECT ${selects.join(", ")} FROM ${MESSAGES} m WHERE ${wheres.join(" AND ")}${orderClause};`, [threadId])) {
    const text = firstNonEmptyString(row.message_text);
    if (!text) continue;
    messages.push({
      messageId: row.message_id,
      runId: firstNonEmptyString(row.run_id, row.payload_run_id),
      nodeId: firstNonEmptyString(row.node_id, row.payload_node_id),
      text,
      createdAt: row.created_at ?? row.payload_created_at ?? null,
    });
  }
  return messages;
}
