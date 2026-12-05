/**
 * @file T3 Code 编排库读取：驱动过滤、删除态与子线程标记、短字段列表、单线程原话点查。
 */
import { existsSync, statSync } from "node:fs";
import { extractNativeSessionId, normalizeNativeSessionId } from "./ids.mjs";
import { listTables, queryAll, tableColumns } from "../../lib/sqlite.mjs";
import { compareProviderTurns } from "./prompt-unwrap.mjs";

const THREADS = "orchestration_v2_projection_threads";
const PROVIDER_THREADS = "orchestration_v2_projection_provider_threads";
const PROVIDER_TURNS = "orchestration_v2_projection_provider_turns";
const MESSAGES = "orchestration_v2_projection_messages";
const PROJECTS = "projection_projects";
const MIRROR_NAMESPACE = "thread:subagent:";
const DRIVER_VALUES = ["claude", "claude-code"];

function driverLiterals() {
  return DRIVER_VALUES.map((value) => `'${value}'`).join(", ");
}

function firstNonEmpty(...values) {
  for (const value of values) {
    if (typeof value === "string" && value.trim()) return value.trim();
    if (typeof value === "number" && Number.isFinite(value)) return String(value);
  }
  return null;
}

// 表达式只引用本模块常量 JSON 路径，不接受外部输入。
function jsonAt(qualifiedColumn, jsonPath) {
  return `(CASE WHEN json_valid(${qualifiedColumn}) THEN json_extract(${qualifiedColumn}, '${jsonPath}') END)`;
}

function columnOrNull(columns, name, alias = name, qualifier = "t") {
  return columns.has(name) ? `${qualifier}.${name} AS ${alias}` : `NULL AS ${alias}`;
}

function jsonOrNull(columns, path, alias, qualifier = "t") {
  return columns.has("payload_json")
    ? `${jsonAt(`${qualifier}.payload_json`, path)} AS ${alias}`
    : `NULL AS ${alias}`;
}

function providerThreadClaudePredicates(columns, qualifier = "pt") {
  const predicates = [];
  if (columns.has("provider")) predicates.push(`${qualifier}.provider IN (${driverLiterals()})`);
  if (columns.has("driver")) predicates.push(`${qualifier}.driver IN (${driverLiterals()})`);
  if (columns.has("provider_thread_id")) {
    predicates.push(`${qualifier}.provider_thread_id LIKE '%:provider:claude:%'`);
    predicates.push(`${qualifier}.provider_thread_id LIKE '%:provider:claude-code:%'`);
  }
  if (columns.has("payload_json")) {
    predicates.push(`${jsonAt(`${qualifier}.payload_json`, "$.driver")} IN (${driverLiterals()})`);
  }
  return predicates;
}

function providerTurnClaudePredicates(columns, qualifier = "tn") {
  const predicates = [];
  if (columns.has("provider_turn_id")) {
    predicates.push(`${qualifier}.provider_turn_id LIKE '%:provider:claude:%'`);
    predicates.push(`${qualifier}.provider_turn_id LIKE '%:provider:claude-code:%'`);
  }
  if (columns.has("provider_thread_id")) {
    predicates.push(`${qualifier}.provider_thread_id LIKE '%:provider:claude:%'`);
    predicates.push(`${qualifier}.provider_thread_id LIKE '%:provider:claude-code:%'`);
  }
  if (columns.has("driver")) predicates.push(`${qualifier}.driver IN (${driverLiterals()})`);
  if (columns.has("payload_json")) {
    predicates.push(`${jsonAt(`${qualifier}.payload_json`, "$.nativeTurnRef.driver")} IN (${driverLiterals()})`);
  }
  return predicates;
}

export function detectT3CodeSchemaDialect(dbPath) {
  if (!dbPath || !existsSync(dbPath)) return null;
  try {
    if (!statSync(dbPath).isFile()) return null;
  } catch {
    return null;
  }
  const tables = listTables(dbPath);
  if (tables.has(THREADS) && (tables.has(PROVIDER_TURNS) || tables.has(PROVIDER_THREADS))) {
    return { dbPath, tables };
  }
  return null;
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
    if (row?.project_id && row?.workspace_root) roots.set(row.project_id, row.workspace_root);
  }
  return roots;
}

function selectThreadRows(dbPath, tables, threadId) {
  const columns = tableColumns(dbPath, THREADS);
  if (!columns.has("thread_id")) return [];
  const selects = [
    columnOrNull(columns, "thread_id", "thread_id"),
    columnOrNull(columns, "project_id", "project_id"),
    columnOrNull(columns, "title", "title"),
    columnOrNull(columns, "created_at", "created_at"),
    columnOrNull(columns, "updated_at", "updated_at"),
    columnOrNull(columns, "archived_at", "archived_at"),
    columnOrNull(columns, "deleted_at", "deleted_at"),
    columnOrNull(columns, "provider_instance_id", "provider_instance_id"),
    columnOrNull(columns, "worktree_path", "worktree_path"),
    jsonOrNull(columns, "$.worktreePath", "payload_worktree_path"),
    jsonOrNull(columns, "$.creationSource", "payload_creation_source"),
    jsonOrNull(columns, "$.lineage.relationshipToParent", "payload_relationship"),
    jsonOrNull(columns, "$.lineage.parentThreadId", "payload_parent_thread_id"),
    jsonOrNull(columns, "$.lineage.delegatedFrom", "payload_delegated_from"),
    jsonOrNull(columns, "$.historyOrigin", "payload_history_origin"),
    jsonOrNull(columns, "$.providerInstanceId", "payload_instance_id"),
    jsonOrNull(columns, "$.deletedAt", "payload_deleted_at"),
  ];
  const params = [];
  let where = "";
  if (threadId && columns.has("thread_id")) {
    where = "WHERE t.thread_id = ?";
    params.push(threadId);
  }
  return queryAll(dbPath, `SELECT ${selects.join(", ")} FROM ${THREADS} t ${where};`, params);
}

function selectProviderThreads(dbPath, tables, threadId) {
  if (!tables.has(PROVIDER_THREADS)) return [];
  const columns = tableColumns(dbPath, PROVIDER_THREADS);
  if (!columns.has("provider_thread_id")) return [];
  const conditions = providerThreadClaudePredicates(columns);
  if (conditions.length === 0) return [];
  const params = [];
  const where = [`(${conditions.join(" OR ")})`];
  if (threadId) {
    if (!columns.has("thread_id")) return [];
    where.push("pt.thread_id = ?");
    params.push(threadId);
  }
  const selects = [
    columnOrNull(columns, "provider_thread_id", "provider_thread_id", "pt"),
    columnOrNull(columns, "thread_id", "thread_id", "pt"),
    columnOrNull(columns, "provider_instance_id", "provider_instance_id", "pt"),
    columnOrNull(columns, "updated_at", "updated_at", "pt"),
    jsonOrNull(columns, "$.nativeThreadRef.nativeId", "payload_native_id", "pt"),
    jsonOrNull(columns, "$.providerInstanceId", "payload_instance_id", "pt"),
  ];
  return queryAll(
    dbPath,
    `SELECT ${selects.join(", ")} FROM ${PROVIDER_THREADS} pt WHERE ${where.join(" AND ")};`,
    params,
  );
}

function selectProviderTurns(dbPath, tables, threadId) {
  if (!tables.has(PROVIDER_TURNS)) return [];
  const columns = tableColumns(dbPath, PROVIDER_TURNS);
  if (!columns.has("thread_id")) return [];
  const conditions = providerTurnClaudePredicates(columns);
  if (conditions.length === 0) return [];
  const params = [];
  const where = [`(${conditions.join(" OR ")})`];
  if (threadId) {
    where.push("tn.thread_id = ?");
    params.push(threadId);
  }
  const selects = [
    columnOrNull(columns, "provider_turn_id", "provider_turn_id", "tn"),
    columnOrNull(columns, "thread_id", "thread_id", "tn"),
    columnOrNull(columns, "provider_thread_id", "provider_thread_id", "tn"),
    columnOrNull(columns, "node_id", "node_id", "tn"),
    columnOrNull(columns, "ordinal", "ordinal", "tn"),
    columnOrNull(columns, "started_at", "started_at", "tn"),
    columnOrNull(columns, "completed_at", "completed_at", "tn"),
    jsonOrNull(columns, "$.nativeTurnRef.nativeId", "payload_native_turn_id", "tn"),
    jsonOrNull(columns, "$.runId", "payload_run_id", "tn"),
    jsonOrNull(columns, "$.nodeId", "payload_node_id", "tn"),
  ];
  const order = columns.has("ordinal") ? " ORDER BY tn.ordinal ASC" : "";
  return queryAll(
    dbPath,
    `SELECT ${selects.join(", ")} FROM ${PROVIDER_TURNS} tn WHERE ${where.join(" AND ")}${order};`,
    params,
  );
}

/**
 * 读取本驱动全部线程的短元数据与轮次归属（含已删除线程），供列表、认领屏蔽与点查读取共用。
 * 列表阶段不触碰 messages / turn_items / 事件流等重表，也不载入完整 payload。
 */
export function readClaudeThreads(dbPath, { threadId = null } = {}) {
  const detected = detectT3CodeSchemaDialect(dbPath);
  if (!detected) return { threads: [] };

  const projectRoots = loadProjectRoots(dbPath, detected.tables);

  const providerThreadsByThread = new Map();
  const providerThreadsById = new Map();
  for (const row of selectProviderThreads(dbPath, detected.tables, threadId)) {
    const nativeId = extractNativeSessionId(row.payload_native_id)
      || extractNativeSessionId(row.provider_thread_id);
    const info = {
      providerThreadId: row.provider_thread_id,
      threadId: row.thread_id ?? null,
      providerInstanceId: firstNonEmpty(row.provider_instance_id, row.payload_instance_id),
      nativeId,
      updatedAt: row.updated_at ?? null,
    };
    if (info.providerThreadId) providerThreadsById.set(info.providerThreadId, info);
    if (info.threadId) {
      const list = providerThreadsByThread.get(info.threadId) ?? [];
      list.push(info);
      providerThreadsByThread.set(info.threadId, list);
    }
  }

  const turnsByThread = new Map();
  for (const row of selectProviderTurns(dbPath, detected.tables, threadId)) {
    const providerThread = providerThreadsById.get(row.provider_thread_id);
    const nativeId = extractNativeSessionId(row.payload_native_turn_id)
      || extractNativeSessionId(row.provider_turn_id)
      || providerThread?.nativeId
      || extractNativeSessionId(row.provider_thread_id);
    if (!nativeId) continue;
    const resolvedThreadId = row.thread_id ?? providerThread?.threadId;
    if (!resolvedThreadId) continue;
    const list = turnsByThread.get(resolvedThreadId) ?? [];
    list.push({
      ordinal: Number.isInteger(row.ordinal) ? row.ordinal : list.length + 1,
      nativeSessionId: nativeId,
      providerInstanceId: providerThread?.providerInstanceId ?? null,
      nodeId: firstNonEmpty(row.node_id, row.payload_node_id),
      runId: firstNonEmpty(row.payload_run_id),
      startedAt: row.started_at ?? null,
      completedAt: row.completed_at ?? null,
    });
    turnsByThread.set(resolvedThreadId, list);
  }

  const threads = [];
  for (const row of selectThreadRows(dbPath, detected.tables, threadId)) {
    const tid = row.thread_id;
    if (!tid) continue;
    const providerThreadList = providerThreadsByThread.get(tid) ?? [];
    const claudeTurns = turnsByThread.get(tid) ?? [];
    if (providerThreadList.length === 0 && claudeTurns.length === 0) continue;

    if (claudeTurns.length === 0) {
      for (const pt of providerThreadList) {
        if (!pt.nativeId) continue;
        claudeTurns.push({
          ordinal: claudeTurns.length + 1,
          nativeSessionId: pt.nativeId,
          providerInstanceId: pt.providerInstanceId,
          nodeId: null,
          runId: null,
          startedAt: null,
          completedAt: pt.updatedAt,
        });
      }
    }
    claudeTurns.sort(compareProviderTurns);

    const nativeIds = new Set();
    for (const pt of providerThreadList) {
      const normalized = normalizeNativeSessionId(pt.nativeId);
      if (normalized) nativeIds.add(normalized);
    }
    for (const turn of claudeTurns) {
      const normalized = normalizeNativeSessionId(turn.nativeSessionId);
      if (normalized) nativeIds.add(normalized);
    }

    const creationSource = firstNonEmpty(row.payload_creation_source);
    const relationshipToParent = firstNonEmpty(row.payload_relationship);
    const deletedAt = firstNonEmpty(row.deleted_at, row.payload_deleted_at);
    const historyOrigin = firstNonEmpty(row.payload_history_origin);

    threads.push({
      threadId: tid,
      title: firstNonEmpty(row.title),
      createdAt: row.created_at ?? null,
      updatedAt: row.updated_at ?? null,
      archivedAt: row.archived_at ?? null,
      deletedAt,
      deleted: Boolean(deletedAt),
      worktreePath: firstNonEmpty(row.worktree_path, row.payload_worktree_path),
      workspaceRoot: projectRoots.get(row.project_id) ?? null,
      providerInstanceId: firstNonEmpty(row.provider_instance_id, row.payload_instance_id),
      creationSource,
      relationshipToParent,
      parentThreadId: firstNonEmpty(row.payload_parent_thread_id),
      delegatedFrom: firstNonEmpty(row.payload_delegated_from),
      historyOrigin,
      isImport: tid.startsWith("import:") || historyOrigin === "v1_import",
      isMirror: tid.startsWith(MIRROR_NAMESPACE)
        || (creationSource === "provider" && relationshipToParent === "subagent"),
      claudeTurns,
      nativeIds: [...nativeIds],
    });
  }
  return { threads };
}

/** 读取阶段仅对单条目标线程点查用户原话（正文在 payload_json.text）。 */
export function readClaudeUserMessages(dbPath, threadId) {
  if (!threadId) return [];
  const tables = listTables(dbPath);
  if (!tables.has(MESSAGES)) return [];
  const columns = tableColumns(dbPath, MESSAGES);
  if (!columns.has("thread_id")) return [];
  const selects = [
    columnOrNull(columns, "message_id", "message_id", "m"),
    columnOrNull(columns, "run_id", "run_id", "m"),
    columnOrNull(columns, "node_id", "node_id", "m"),
    columnOrNull(columns, "role", "role", "m"),
    columnOrNull(columns, "created_at", "created_at", "m"),
    jsonOrNull(columns, "$.role", "payload_role", "m"),
    jsonOrNull(columns, "$.text", "payload_text", "m"),
    jsonOrNull(columns, "$.runId", "payload_run_id", "m"),
    jsonOrNull(columns, "$.nodeId", "payload_node_id", "m"),
  ];
  const orderParts = [];
  if (columns.has("created_at")) orderParts.push("m.created_at ASC");
  if (columns.has("message_id")) orderParts.push("m.message_id ASC");
  const order = orderParts.length ? ` ORDER BY ${orderParts.join(", ")}` : "";
  const messages = [];
  for (const row of queryAll(
    dbPath,
    `SELECT ${selects.join(", ")} FROM ${MESSAGES} m WHERE m.thread_id = ?${order};`,
    [threadId],
  )) {
    const role = firstNonEmpty(row.role, row.payload_role);
    if (role && role !== "user") continue;
    const text = firstNonEmpty(row.payload_text);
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
