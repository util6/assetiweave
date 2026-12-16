import { sqliteJson, tableColumns } from "../../lib/sqlite.mjs";
import { detectT3CodeSchemaDialect } from "./source-resolve.mjs";
import { sortProviderTurns } from "./prompt-unwrap.mjs";

const THREADS = "orchestration_v2_projection_threads";
const PROVIDER_THREADS = "orchestration_v2_projection_provider_threads";
const PROVIDER_TURNS = "orchestration_v2_projection_provider_turns";
const PROVIDER_SESSIONS = "orchestration_v2_projection_provider_sessions";
const MESSAGES = "orchestration_v2_projection_messages";
const PROJECTS = "projection_projects";
const DRIVER = "opencode";
const MIRROR_NAMESPACE = "thread:subagent:";

function decodeSafe(text) {
  try {
    return decodeURIComponent(text);
  } catch {
    return text;
  }
}

function firstNonEmpty(...values) {
  for (const value of values) {
    if (typeof value === "string" && value.trim()) return value.trim();
    if (typeof value === "number" && Number.isFinite(value)) return String(value);
  }
  return null;
}

/**
 * opencode 的原生会话标识是不透明字符串（真实形态 `ses_452226c30ffenrO2EUn9ydN6MW`），
 * 绝不能用 UUID 正则做前置校验，否则全部会话会被静默丢弃。
 * 解析顺序：payload `nativeThreadRef/nativeTurnRef.nativeId` 原值优先，其次从
 * provider thread/turn id 的 `native-thread:` / `native-turn:` 尾部取整段（URL 解码后）。
 */
export function extractNativeSessionId(...values) {
  for (const value of values) {
    if (typeof value !== "string") continue;
    let candidate = decodeSafe(value).trim();
    if (!candidate) continue;
    const threadMarker = candidate.match(/native-thread:(.+)$/i);
    if (threadMarker) {
      candidate = threadMarker[1];
    } else {
      const turnMarker = candidate.match(/native-turn:(.+)$/i);
      if (turnMarker) candidate = turnMarker[1];
    }
    candidate = candidate
      .replace(/^provider-instance:[^:]+:/i, "")
      .replace(/^msg_t3_turn_/i, "")
      .replace(/:(?:run-attempt|attempt):.*$/i, "")
      .replace(/:turn:\d+$/i, "")
      .trim();
    const lower = candidate.toLowerCase();
    if (!candidate || lower.startsWith("pending:") || lower.startsWith("msg_")) continue;
    return candidate;
  }
  return null;
}

export function extractInstanceFromText(value) {
  if (typeof value !== "string") return null;
  const match = decodeSafe(value).match(/provider-instance:([^:]+):/i);
  return match?.[1]?.trim() || null;
}

export function extractRunIdFromText(value) {
  if (typeof value !== "string") return null;
  let decoded = decodeSafe(value);
  if (decoded.includes("%")) decoded = decodeSafe(decoded);
  const match = decoded.match(/(run:thread:[^:]+:ordinal:\d+)/);
  return match?.[1] ?? null;
}

function literal(value) {
  return `'${String(value).replaceAll("'", "''")}'`;
}

// JSON 路径全部是本模块常量，不接受外部输入。
function jsonAt(qualified, jsonPath) {
  return `(CASE WHEN json_valid(${qualified}) THEN json_extract(${qualified}, ${literal(jsonPath)}) END)`;
}

function columnOrNull(columns, name, alias = name, qualifier = "t") {
  return columns.has(name) ? `${qualifier}.${name} AS ${alias}` : `NULL AS ${alias}`;
}

function providerCondition(columns, driver) {
  const conditions = [];
  if (columns.has("provider")) conditions.push(`pt.provider = ${literal(driver)}`);
  if (columns.has("driver")) conditions.push(`pt.driver = ${literal(driver)}`);
  if (columns.has("provider_thread_id")) conditions.push(`pt.provider_thread_id LIKE ${literal(`%:provider:${driver}:%`)}`);
  if (columns.has("payload_json")) conditions.push(`${jsonAt("pt.payload_json", "$.driver")} = ${literal(driver)}`);
  return conditions;
}

function turnCondition(columns, qualifier, driver) {
  const conditions = [];
  if (columns.has("provider_turn_id")) conditions.push(`${qualifier}.provider_turn_id LIKE ${literal(`%:provider:${driver}:%`)}`);
  if (columns.has("provider_thread_id")) conditions.push(`${qualifier}.provider_thread_id LIKE ${literal(`%:provider:${driver}:%`)}`);
  if (columns.has("payload_json")) conditions.push(`${jsonAt(`${qualifier}.payload_json`, "$.nativeTurnRef.driver")} = ${literal(driver)}`);
  return conditions;
}

function buildOwnershipClause(dbPath, tables) {
  const clauses = [];
  if (tables.has(PROVIDER_THREADS)) {
    const columns = tableColumns(dbPath, PROVIDER_THREADS);
    const conditions = providerCondition(columns, DRIVER);
    if (conditions.length && columns.has("thread_id")) {
      clauses.push(`EXISTS (SELECT 1 FROM ${PROVIDER_THREADS} pt WHERE pt.thread_id = t.thread_id AND (${conditions.join(" OR ")}))`);
    }
  }
  if (tables.has(PROVIDER_TURNS)) {
    const columns = tableColumns(dbPath, PROVIDER_TURNS);
    const conditions = turnCondition(columns, "tn", DRIVER);
    if (conditions.length && columns.has("thread_id")) {
      clauses.push(`EXISTS (SELECT 1 FROM ${PROVIDER_TURNS} tn WHERE tn.thread_id = t.thread_id AND (${conditions.join(" OR ")}))`);
    }
  }
  return clauses.length ? clauses.join(" OR ") : null;
}

function buildSessionCwd(dbPath, tables) {
  if (!tables.has(PROVIDER_SESSIONS)) return "NULL AS session_cwd";
  const columns = tableColumns(dbPath, PROVIDER_SESSIONS);
  if (!columns.has("thread_id") || !columns.has("payload_json")) return "NULL AS session_cwd";
  const conditions = ["ps.thread_id = t.thread_id", "json_valid(ps.payload_json)"];
  if (columns.has("provider")) conditions.push(`ps.provider = ${literal(DRIVER)}`);
  else if (columns.has("driver")) conditions.push(`ps.driver = ${literal(DRIVER)}`);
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
  for (const row of sqliteJson(dbPath, `SELECT ${selects.join(", ")} FROM ${PROJECTS} p;`)) {
    if (row?.project_id) roots.set(row.project_id, row.workspace_root);
  }
  return roots;
}

function loadProviderThreads(dbPath, tables, threadId) {
  const byThread = new Map();
  const byId = new Map();
  if (!tables.has(PROVIDER_THREADS)) return { byThread, byId };
  const columns = tableColumns(dbPath, PROVIDER_THREADS);
  if (!columns.has("provider_thread_id")) return { byThread, byId };

  const conditions = providerCondition(columns, DRIVER);
  if (!conditions.length) return { byThread, byId };
  const wheres = [`(${conditions.join(" OR ")})`];
  if (threadId) {
    if (!columns.has("thread_id")) return { byThread, byId };
    wheres.push(`pt.thread_id = ${literal(threadId)}`);
  }
  const selects = [
    columnOrNull(columns, "provider_thread_id", "provider_thread_id", "pt"),
    columnOrNull(columns, "thread_id", "thread_id", "pt"),
    columnOrNull(columns, "provider_instance_id", "provider_instance_id", "pt"),
    columnOrNull(columns, "updated_at", "updated_at", "pt"),
    columns.has("payload_json") ? `${jsonAt("pt.payload_json", "$.nativeThreadRef.nativeId")} AS payload_native_id` : "NULL AS payload_native_id",
    columns.has("payload_json") ? `${jsonAt("pt.payload_json", "$.providerInstanceId")} AS payload_instance_id` : "NULL AS payload_instance_id",
    columns.has("payload_json") ? `${jsonAt("pt.payload_json", "$.createdAt")} AS payload_created_at` : "NULL AS payload_created_at",
  ];
  const rows = sqliteJson(dbPath, `SELECT ${selects.join(", ")} FROM ${PROVIDER_THREADS} pt WHERE ${wheres.join(" AND ")};`);
  for (const row of rows) {
    const nativeSessionId = extractNativeSessionId(row.payload_native_id, row.provider_thread_id);
    const info = {
      providerThreadId: row.provider_thread_id,
      threadId: row.thread_id ?? null,
      providerInstanceId: firstNonEmpty(row.provider_instance_id, row.payload_instance_id, extractInstanceFromText(row.provider_thread_id)),
      nativeSessionId,
      createdAt: row.payload_created_at ?? null,
      updatedAt: row.updated_at ?? null,
    };
    if (info.providerThreadId) byId.set(info.providerThreadId, info);
    if (info.threadId) {
      const list = byThread.get(info.threadId) ?? [];
      list.push(info);
      byThread.set(info.threadId, list);
    }
  }
  return { byThread, byId };
}

function loadTurns(dbPath, tables, providerThreads, threadId) {
  const turnsByThread = new Map();
  if (!tables.has(PROVIDER_TURNS)) return turnsByThread;
  const columns = tableColumns(dbPath, PROVIDER_TURNS);
  if (!columns.has("thread_id")) return turnsByThread;

  const conditions = turnCondition(columns, "tn", DRIVER);
  if (!conditions.length) return turnsByThread;
  const wheres = [`(${conditions.join(" OR ")})`];
  if (threadId) wheres.push(`tn.thread_id = ${literal(threadId)}`);

  const selects = [
    columnOrNull(columns, "provider_turn_id", "provider_turn_id", "tn"),
    columnOrNull(columns, "thread_id", "thread_id", "tn"),
    columnOrNull(columns, "provider_thread_id", "provider_thread_id", "tn"),
    columnOrNull(columns, "node_id", "node_id", "tn"),
    columnOrNull(columns, "run_attempt_id", "run_attempt_id", "tn"),
    columnOrNull(columns, "ordinal", "ordinal", "tn"),
    columnOrNull(columns, "started_at", "started_at", "tn"),
    columnOrNull(columns, "completed_at", "completed_at", "tn"),
    columnOrNull(columns, "provider_instance_id", "provider_instance_id", "tn"),
    columns.has("payload_json") ? `${jsonAt("tn.payload_json", "$.nativeTurnRef.nativeId")} AS payload_native_id` : "NULL AS payload_native_id",
    columns.has("payload_json") ? `${jsonAt("tn.payload_json", "$.nativeTurnRef.driver")} AS payload_driver` : "NULL AS payload_driver",
    columns.has("payload_json") ? `${jsonAt("tn.payload_json", "$.runId")} AS payload_run_id` : "NULL AS payload_run_id",
    columns.has("payload_json") ? `${jsonAt("tn.payload_json", "$.nodeId")} AS payload_node_id` : "NULL AS payload_node_id",
    columns.has("payload_json") ? `${jsonAt("tn.payload_json", "$.providerInstanceId")} AS payload_instance_id` : "NULL AS payload_instance_id",
    columns.has("payload_json") ? `${jsonAt("tn.payload_json", "$.startedAt")} AS payload_started_at` : "NULL AS payload_started_at",
    columns.has("payload_json") ? `${jsonAt("tn.payload_json", "$.completedAt")} AS payload_completed_at` : "NULL AS payload_completed_at",
  ];
  const order = columns.has("ordinal")
    ? ` ORDER BY tn.ordinal ASC${columns.has("started_at") ? ", tn.started_at ASC" : ""}`
    : "";
  const rows = sqliteJson(dbPath, `SELECT ${selects.join(", ")} FROM ${PROVIDER_TURNS} tn WHERE ${wheres.join(" AND ")}${order};`);
  for (const row of rows) {
    const pt = providerThreads.byId.get(row.provider_thread_id);
    const nativeSessionId = extractNativeSessionId(row.payload_native_id, row.provider_turn_id, pt?.nativeSessionId);
    if (!nativeSessionId) continue;
    const list = turnsByThread.get(row.thread_id) ?? [];
    list.push({
      ordinal: Number.isInteger(row.ordinal) ? row.ordinal : list.length + 1,
      nativeSessionId,
      providerInstanceId: firstNonEmpty(row.provider_instance_id, row.payload_instance_id, pt?.providerInstanceId, extractInstanceFromText(row.provider_turn_id)),
      nodeId: firstNonEmpty(row.node_id, row.payload_node_id),
      runId: extractRunIdFromText(firstNonEmpty(row.payload_run_id, row.node_id, row.payload_node_id, row.run_attempt_id)),
      startedAt: row.started_at ?? row.payload_started_at ?? null,
      completedAt: row.completed_at ?? row.payload_completed_at ?? null,
    });
    turnsByThread.set(row.thread_id, list);
  }
  return turnsByThread;
}

function buildDelegation(row) {
  const parentThreadId = firstNonEmpty(row.payload_parent_thread_id);
  const delegatedFrom = firstNonEmpty(row.payload_delegated_from);
  const relationship = firstNonEmpty(row.payload_relationship);
  const creationSource = firstNonEmpty(row.payload_creation_source);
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

export function isImportThread(thread) {
  return Boolean(thread?.threadId?.startsWith("import:") || thread?.historyOrigin === "v1_import");
}

/**
 * 列表阶段：SQL 侧按 opencode 驱动过滤，只取短元数据与轮次序信息；
 * 包含已删除线程（供屏蔽集合使用），由调用方决定是否输出。
 */
export function readOpencodeThreads(dbPath, options = {}) {
  const detected = detectT3CodeSchemaDialect(dbPath);
  if (!detected) return [];
  const { tables } = detected;
  const columns = tableColumns(dbPath, THREADS);
  if (!columns.has("thread_id")) return [];

  const threadId = options.threadId ?? null;
  const hasPayload = columns.has("payload_json");
  const wheres = [`t.thread_id NOT LIKE ${literal(`${MIRROR_NAMESPACE}%`)}`];
  if (hasPayload) {
    wheres.push(`NOT (COALESCE(${jsonAt("t.payload_json", "$.creationSource")}, '') = 'provider' AND COALESCE(${jsonAt("t.payload_json", "$.lineage.relationshipToParent")}, '') = 'subagent')`);
  }
  if (threadId) wheres.push(`t.thread_id = ${literal(threadId)}`);
  const ownership = buildOwnershipClause(dbPath, tables);
  if (!ownership) return [];
  wheres.push(`(${ownership})`);

  const selects = [
    columnOrNull(columns, "thread_id", "thread_id"),
    columnOrNull(columns, "project_id", "project_id"),
    columnOrNull(columns, "title", "title"),
    columnOrNull(columns, "provider_instance_id", "provider_instance_id"),
    columnOrNull(columns, "created_at", "created_at"),
    columnOrNull(columns, "updated_at", "updated_at"),
    columnOrNull(columns, "archived_at", "archived_at"),
    columnOrNull(columns, "deleted_at", "deleted_at"),
    columnOrNull(columns, "worktree_path", "worktree_path"),
    hasPayload ? `${jsonAt("t.payload_json", "$.worktreePath")} AS payload_worktree_path` : "NULL AS payload_worktree_path",
    hasPayload ? `${jsonAt("t.payload_json", "$.providerInstanceId")} AS payload_instance_id` : "NULL AS payload_instance_id",
    hasPayload ? `${jsonAt("t.payload_json", "$.title")} AS payload_title` : "NULL AS payload_title",
    hasPayload ? `${jsonAt("t.payload_json", "$.createdAt")} AS payload_created_at` : "NULL AS payload_created_at",
    hasPayload ? `${jsonAt("t.payload_json", "$.updatedAt")} AS payload_updated_at` : "NULL AS payload_updated_at",
    hasPayload ? `${jsonAt("t.payload_json", "$.archivedAt")} AS payload_archived_at` : "NULL AS payload_archived_at",
    hasPayload ? `${jsonAt("t.payload_json", "$.deletedAt")} AS payload_deleted_at` : "NULL AS payload_deleted_at",
    hasPayload ? `${jsonAt("t.payload_json", "$.creationSource")} AS payload_creation_source` : "NULL AS payload_creation_source",
    hasPayload ? `${jsonAt("t.payload_json", "$.lineage.relationshipToParent")} AS payload_relationship` : "NULL AS payload_relationship",
    hasPayload ? `${jsonAt("t.payload_json", "$.lineage.parentThreadId")} AS payload_parent_thread_id` : "NULL AS payload_parent_thread_id",
    hasPayload ? `${jsonAt("t.payload_json", "$.lineage.delegatedFrom")} AS payload_delegated_from` : "NULL AS payload_delegated_from",
    hasPayload ? `${jsonAt("t.payload_json", "$.historyOrigin")} AS payload_history_origin` : "NULL AS payload_history_origin",
    buildSessionCwd(dbPath, tables),
  ];
  const rows = sqliteJson(dbPath, `SELECT ${selects.join(", ")} FROM ${THREADS} t WHERE ${wheres.join(" AND ")};`);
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
        if (!pt.nativeSessionId) continue;
        threadTurns.push({
          ordinal: threadTurns.length + 1,
          nativeSessionId: pt.nativeSessionId,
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
      title: firstNonEmpty(row.title, row.payload_title),
      providerInstanceId: firstNonEmpty(
        row.provider_instance_id,
        row.payload_instance_id,
        sortedTurns[0]?.providerInstanceId,
        providerThreadList[0]?.providerInstanceId,
        DRIVER,
      ),
      worktreePath: firstNonEmpty(row.worktree_path, row.payload_worktree_path),
      workspaceRoot: firstNonEmpty(projectRoots.get(row.project_id), row.session_cwd),
      createdAt: row.created_at ?? row.payload_created_at ?? null,
      updatedAt: row.updated_at ?? row.payload_updated_at ?? null,
      archivedAt: row.archived_at ?? row.payload_archived_at ?? null,
      deletedAt: row.deleted_at ?? row.payload_deleted_at ?? null,
      historyOrigin: firstNonEmpty(row.payload_history_origin),
      creationSource: firstNonEmpty(row.payload_creation_source),
      relationshipToParent: firstNonEmpty(row.payload_relationship),
      segments: sortedTurns,
      delegation: buildDelegation(row),
    });
  }
  return threads;
}

/** 读取阶段仅对单条目标线程点查干净用户原话（正文在 payload_json.text）。 */
export function readOpencodeUserMessages(dbPath, threadId) {
  if (!threadId) return [];
  const detected = detectT3CodeSchemaDialect(dbPath);
  if (!detected || !detected.tables.has(MESSAGES)) return [];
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
    `${textExpr} AS message_text`,
  ];
  const wheres = [`m.thread_id = ${literal(threadId)}`];
  if (columns.has("role")) wheres.push("m.role = 'user'");
  const order = columns.has("created_at") ? " ORDER BY m.created_at ASC, m.message_id ASC" : "";
  const messages = [];
  for (const row of sqliteJson(dbPath, `SELECT ${selects.join(", ")} FROM ${MESSAGES} m WHERE ${wheres.join(" AND ")}${order};`)) {
    const text = firstNonEmpty(row.message_text);
    if (!text) continue;
    messages.push({
      messageId: row.message_id,
      runId: firstNonEmpty(row.run_id, row.payload_run_id),
      nodeId: firstNonEmpty(row.node_id, row.payload_node_id),
      text,
      createdAt: row.created_at ?? null,
    });
  }
  return messages;
}
