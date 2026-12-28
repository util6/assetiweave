/**
 * @file Parameterized T3 Code orchestration v2 thread list and single-thread user message queries.
 * Zero message body reads during list stage.
 */
import { sortProviderTurns } from "./alignment.mjs";
import {
  buildProviderConditions,
  decodeUriSafe,
  extractNativeSessionId,
  firstString,
  importBaseOf,
  loadClaimedNativeIds,
  MIRROR_NAMESPACE,
  PROVIDER_THREADS,
  PROVIDER_TURNS,
  resolveTurnNativeSessionId,
  THREADS,
} from "./claim.mjs";
import { columnOrNull, jsonAt, listTables, queryAll, tableColumns } from "./schema-db.mjs";

export { buildProviderConditions, extractNativeSessionId, loadClaimedNativeIds };

const PROVIDER_SESSIONS = "orchestration_v2_projection_provider_sessions";
const MESSAGES = "orchestration_v2_projection_messages";
const PROJECTS = "projection_projects";

function extractTurnNumber(value) {
  if (typeof value !== "string") return null;
  const match = decodeUriSafe(value).match(/:turn:(\d+)$/i);
  return match ? Number.parseInt(match[1], 10) : null;
}

function extractProviderInstanceFromId(rawId) {
  if (typeof rawId !== "string") return null;
  const match = decodeUriSafe(rawId).match(/provider-instance:([^:]+):/i);
  return match?.[1]?.trim() || null;
}

function extractRunIdFromTurn(row) {
  for (const candidate of [row.payload_run_id, row.run_attempt_id, row.payload_node_id, row.node_id]) {
    if (typeof candidate !== "string") continue;
    const match = decodeUriSafe(candidate).match(/(run:thread:[^:]+:ordinal:\d+)/);
    if (match) return match[1];
  }
  return null;
}

function buildOwnershipClause(host, dbPath, tables, binding) {
  const clauses = [];
  if (tables.has(PROVIDER_THREADS)) {
    const columns = tableColumns(host, dbPath, PROVIDER_THREADS);
    const { sql } = buildProviderConditions(columns, "pt", binding);
    if (sql && columns.has("thread_id")) {
      clauses.push(`EXISTS (SELECT 1 FROM ${PROVIDER_THREADS} pt WHERE pt.thread_id = t.thread_id AND ${sql})`);
    }
  }
  if (tables.has(PROVIDER_TURNS)) {
    const columns = tableColumns(host, dbPath, PROVIDER_TURNS);
    const { sql } = buildProviderConditions(columns, "tn", binding, { turn: true });
    if (sql && columns.has("thread_id")) {
      clauses.push(`EXISTS (SELECT 1 FROM ${PROVIDER_TURNS} tn WHERE tn.thread_id = t.thread_id AND ${sql})`);
    }
  }
  return clauses.length ? clauses.join(" OR ") : null;
}

function loadProjectRoots(host, dbPath, tables) {
  const roots = new Map();
  if (!tables.has(PROJECTS)) return roots;
  const columns = tableColumns(host, dbPath, PROJECTS);
  if (!columns.has("project_id")) return roots;
  const selects = [
    columnOrNull(columns, "project_id", "project_id", "p"),
    columnOrNull(columns, "workspace_root", "workspace_root", "p"),
  ];
  for (const row of queryAll(host, dbPath, `SELECT ${selects.join(", ")} FROM ${PROJECTS} p;`)) {
    if (row?.project_id) roots.set(row.project_id, row.workspace_root);
  }
  return roots;
}

function loadProviderThreads(host, dbPath, tables, binding, threadId) {
  const byThread = new Map();
  const byProviderThread = new Map();
  if (!tables.has(PROVIDER_THREADS)) return { byThread, byProviderThread };
  const columns = tableColumns(host, dbPath, PROVIDER_THREADS);
  if (!columns.has("provider_thread_id")) return { byThread, byProviderThread };
  const { sql } = buildProviderConditions(columns, "pt", binding);
  if (!sql) return { byThread, byProviderThread };

  const wheres = [sql];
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
    columns.has("payload_json") ? `${jsonAt("pt.payload_json", "$.providerInstanceId")} AS payload_instance_id` : "NULL AS payload_instance_id",
    columns.has("payload_json") ? `${jsonAt("pt.payload_json", "$.createdAt")} AS payload_created_at` : "NULL AS payload_created_at",
  ];

  for (const row of queryAll(host, dbPath, `SELECT ${selects.join(", ")} FROM ${PROVIDER_THREADS} pt WHERE ${wheres.join(" AND ")};`, params)) {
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

function loadTurns(host, dbPath, tables, binding, providerThreads, threadId) {
  const turnsByThread = new Map();
  if (!tables.has(PROVIDER_TURNS)) return turnsByThread;
  const columns = tableColumns(host, dbPath, PROVIDER_TURNS);
  if (!columns.has("thread_id")) return turnsByThread;
  const { sql } = buildProviderConditions(columns, "tn", binding, { turn: true });
  if (!sql) return turnsByThread;

  const wheres = [sql];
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
    columns.has("payload_json") ? `${jsonAt("tn.payload_json", "$.runId")} AS payload_run_id` : "NULL AS payload_run_id",
    columns.has("payload_json") ? `${jsonAt("tn.payload_json", "$.nodeId")} AS payload_node_id` : "NULL AS payload_node_id",
    columns.has("payload_json") ? `${jsonAt("tn.payload_json", "$.startedAt")} AS payload_started_at` : "NULL AS payload_started_at",
    columns.has("payload_json") ? `${jsonAt("tn.payload_json", "$.completedAt")} AS payload_completed_at` : "NULL AS payload_completed_at",
  ];
  const orderClause = columns.has("ordinal")
    ? ` ORDER BY tn.ordinal ASC${columns.has("started_at") ? ", tn.started_at ASC" : ""}`
    : "";

  for (const row of queryAll(host, dbPath, `SELECT ${selects.join(", ")} FROM ${PROVIDER_TURNS} tn WHERE ${wheres.join(" AND ")}${orderClause};`, params)) {
    const providerThread = providerThreads.byProviderThread.get(row.provider_thread_id);
    const nativeSessionId = resolveTurnNativeSessionId({
      payloadNativeTurnId: row.payload_native_turn_id,
      providerThreadNativeId: providerThread?.nativeId,
      providerThreadId: row.provider_thread_id,
      providerTurnId: row.provider_turn_id,
      preferThreadNativeId: Boolean(binding?.preferThreadNativeId),
    });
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
  return { parentThreadId, delegatedFrom, relationshipToParent: relationship, creationSource };
}

function buildCwdSubquery(host, dbPath, tables, binding) {
  if (!tables.has(PROVIDER_SESSIONS)) return "NULL AS session_cwd";
  const columns = tableColumns(host, dbPath, PROVIDER_SESSIONS);
  if (!columns.has("thread_id") || !columns.has("payload_json")) return "NULL AS session_cwd";
  const { sql } = buildProviderConditions(columns, "ps", binding);
  const conds = ["ps.thread_id = t.thread_id", "json_valid(ps.payload_json)"];
  if (sql) conds.push(sql);
  return `(SELECT ${jsonAt("ps.payload_json", "$.cwd")} FROM ${PROVIDER_SESSIONS} ps WHERE ${conds.join(" AND ")} LIMIT 1) AS session_cwd`;
}

export function loadThreads(host, dbPath, binding, options = {}) {
  const threadId = options.threadId ?? null;
  const includeDeleted = options.includeDeleted === true;
  const includeImport = options.includeImport === true;
  const tables = listTables(host, dbPath);
  if (!tables.has(THREADS)) return [];
  const columns = tableColumns(host, dbPath, THREADS);
  if (!columns.has("thread_id")) return [];

  const hasPayload = columns.has("payload_json");
  const wheres = [`t.thread_id NOT LIKE '${MIRROR_NAMESPACE}%'`];
  const params = [];
  if (!includeDeleted) {
    if (columns.has("deleted_at")) wheres.push("t.deleted_at IS NULL");
    if (hasPayload) wheres.push(`${jsonAt("t.payload_json", "$.deletedAt")} IS NULL`);
  }
  if (hasPayload) {
    wheres.push(`NOT (COALESCE(${jsonAt("t.payload_json", "$.creationSource")}, '') = 'provider' AND COALESCE(${jsonAt("t.payload_json", "$.lineage.relationshipToParent")}, '') = 'subagent')`);
  }
  if (!includeImport) wheres.push("t.thread_id NOT LIKE 'import:%'");
  if (threadId) {
    wheres.push("t.thread_id = ?");
    params.push(threadId);
  }
  const ownership = buildOwnershipClause(host, dbPath, tables, binding);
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
    buildCwdSubquery(host, dbPath, tables, binding),
  ];
  const rows = queryAll(host, dbPath, `SELECT ${selects.join(", ")} FROM ${THREADS} t WHERE ${wheres.join(" AND ")};`, params);
  if (!rows.length) return [];

  const projectRoots = loadProjectRoots(host, dbPath, tables);
  const providerThreads = loadProviderThreads(host, dbPath, tables, binding, threadId);
  const turnsByThread = loadTurns(host, dbPath, tables, binding, providerThreads, threadId);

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
      ) ?? binding?.driverId ?? "agent",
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

/** Point-lookup clean user messages for a single thread (read phase only). */
export function loadUserMessages(host, dbPath, threadId) {
  if (!threadId) return [];
  const tables = listTables(host, dbPath);
  if (!tables.has(MESSAGES)) return [];
  const columns = tableColumns(host, dbPath, MESSAGES);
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
  for (const row of queryAll(host, dbPath, `SELECT ${selects.join(", ")} FROM ${MESSAGES} m WHERE ${wheres.join(" AND ")}${orderClause};`, [threadId])) {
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
