import { existsSync, statSync } from "node:fs";
import { listTables, queryAll, tableColumns } from "../../lib/sqlite.mjs";
import { sortProviderTurns } from "./prompt-unwrap.mjs";

const THREADS = "orchestration_v2_projection_threads";
const PROVIDER_THREADS = "orchestration_v2_projection_provider_threads";
const PROVIDER_TURNS = "orchestration_v2_projection_provider_turns";
const MESSAGES = "orchestration_v2_projection_messages";
const PROJECTS = "projection_projects";

const UUID_RE = /[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}/i;

function firstNonEmpty(...values) {
  for (const value of values) {
    if (typeof value === "string" && value.trim()) return value.trim();
    if (typeof value === "number" && Number.isFinite(value)) return String(value);
  }
  return null;
}

function decodeSafe(text) {
  try {
    return decodeURIComponent(text);
  } catch {
    return text;
  }
}

/** 从 provider thread / turn 的任意标识里解析原生会话 UUID 与轮次序号。 */
export function extractNativeRef(value) {
  if (typeof value !== "string" || !value) return null;
  const decoded = decodeSafe(value);
  const turnMatch = decoded.match(/([0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}):turn:(\d+)/i);
  if (turnMatch) return { uuid: turnMatch[1].toLowerCase(), turnNumber: parseInt(turnMatch[2], 10) };
  const tailMatch = decoded.match(/([0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})\s*$/i);
  if (tailMatch) return { uuid: tailMatch[1].toLowerCase(), turnNumber: null };
  const anyMatch = decoded.match(UUID_RE);
  if (anyMatch) return { uuid: anyMatch[0].toLowerCase(), turnNumber: null };
  return null;
}

function extractInstanceFromText(value) {
  if (typeof value !== "string") return null;
  const match = decodeSafe(value).match(/provider-instance:([^:]+):/i);
  return match?.[1]?.trim() || null;
}

function extractRunIdFromText(value) {
  if (typeof value !== "string") return null;
  const match = decodeSafe(value).match(/(run:thread:[^:]+:ordinal:\d+)/);
  return match?.[1] ?? null;
}

function quoteSqlLiteral(value) {
  return `'${String(value).replace(/'/g, "''")}'`;
}

function selectColumn(parts, columns, name, alias = name) {
  parts.push(columns.has(name) ? name : `NULL AS ${alias}`);
}

function selectJson(parts, columns, path, alias) {
  parts.push(columns.has("payload_json") ? `json_extract(payload_json, '${path}') AS ${alias}` : `NULL AS ${alias}`);
}

export function detectT3CodeSchemaDialect(dbPath) {
  if (!dbPath || !existsSync(dbPath)) return null;
  try {
    if (!statSync(dbPath).isFile()) return null;
  } catch {
    return null;
  }
  try {
    const tables = listTables(dbPath);
    if (tables.has(THREADS) && (tables.has(PROVIDER_TURNS) || tables.has(PROVIDER_THREADS))) {
      return { dbPath, tables };
    }
  } catch {
    return null;
  }
  return null;
}

function selectThreadRows(dbPath, tables) {
  const columns = tableColumns(dbPath, THREADS);
  if (!columns.has("thread_id")) return [];
  const parts = [];
  selectColumn(parts, columns, "thread_id");
  selectColumn(parts, columns, "project_id");
  selectColumn(parts, columns, "title");
  selectColumn(parts, columns, "created_at");
  selectColumn(parts, columns, "updated_at");
  selectColumn(parts, columns, "archived_at");
  selectColumn(parts, columns, "deleted_at");
  selectColumn(parts, columns, "provider_instance_id");
  selectColumn(parts, columns, "worktree_path");
  selectJson(parts, columns, "$.worktreePath", "payload_worktree_path");
  selectJson(parts, columns, "$.creationSource", "creation_source");
  selectJson(parts, columns, "$.lineage.relationshipToParent", "relationship_to_parent");
  selectJson(parts, columns, "$.lineage.parentThreadId", "parent_thread_id");
  selectJson(parts, columns, "$.lineage.delegatedFrom", "delegated_from");
  selectJson(parts, columns, "$.historyOrigin", "history_origin");
  selectJson(parts, columns, "$.providerInstanceId", "payload_instance");
  selectJson(parts, columns, "$.deletedAt", "payload_deleted_at");
  // 删除态双路判断：列与 payload_json.$.deletedAt 任一命中即视为已删除。
  const wheres = [];
  if (columns.has("deleted_at")) wheres.push("deleted_at IS NULL");
  if (columns.has("payload_json")) {
    wheres.push("(CASE WHEN json_valid(payload_json) THEN json_extract(payload_json, '$.deletedAt') END) IS NULL");
  }
  const where = wheres.length ? `WHERE ${wheres.join(" AND ")}` : "";
  return queryAll(dbPath, `SELECT ${parts.join(", ")} FROM ${THREADS} ${where};`);
}

function selectAcpProviderThreads(dbPath, tables) {
  if (!tables.has(PROVIDER_THREADS)) return [];
  const columns = tableColumns(dbPath, PROVIDER_THREADS);
  if (!columns.has("provider_thread_id")) return [];
  const parts = [];
  selectColumn(parts, columns, "provider_thread_id");
  selectColumn(parts, columns, "thread_id");
  selectColumn(parts, columns, "provider");
  selectColumn(parts, columns, "driver");
  selectColumn(parts, columns, "provider_instance_id");
  selectColumn(parts, columns, "updated_at");
  selectJson(parts, columns, "$.nativeThreadRef.nativeId", "native_id");
  selectJson(parts, columns, "$.providerInstanceId", "payload_instance");
  selectJson(parts, columns, "$.driver", "payload_driver");

  const predicates = [];
  if (columns.has("provider")) predicates.push("provider = 'acpRegistry'");
  if (columns.has("driver")) predicates.push("driver = 'acpRegistry'");
  predicates.push("provider_thread_id LIKE '%:provider:acpRegistry:%'");
  if (columns.has("payload_json")) predicates.push("json_extract(payload_json, '$.driver') = 'acpRegistry'");
  return queryAll(dbPath, `SELECT ${parts.join(", ")} FROM ${PROVIDER_THREADS} WHERE ${predicates.join(" OR ")};`);
}

function selectAcpProviderTurns(dbPath, tables) {
  if (!tables.has(PROVIDER_TURNS)) return [];
  const columns = tableColumns(dbPath, PROVIDER_TURNS);
  if (!columns.has("provider_turn_id")) return [];
  const parts = [];
  selectColumn(parts, columns, "provider_turn_id");
  selectColumn(parts, columns, "thread_id");
  selectColumn(parts, columns, "provider_thread_id");
  selectColumn(parts, columns, "node_id");
  selectColumn(parts, columns, "ordinal");
  selectColumn(parts, columns, "started_at");
  selectColumn(parts, columns, "completed_at");
  selectColumn(parts, columns, "provider_instance_id");
  selectJson(parts, columns, "$.nativeTurnRef.nativeId", "native_turn_id");
  selectJson(parts, columns, "$.nativeTurnRef.driver", "native_driver");
  selectJson(parts, columns, "$.nodeId", "payload_node_id");
  selectJson(parts, columns, "$.runId", "payload_run_id");
  selectJson(parts, columns, "$.providerInstanceId", "payload_instance");

  const predicates = ["provider_turn_id LIKE '%:provider:acpRegistry:%'"];
  if (columns.has("payload_json")) predicates.push("json_extract(payload_json, '$.nativeTurnRef.driver') = 'acpRegistry'");
  if (columns.has("driver")) predicates.push("driver = 'acpRegistry'");
  const order = columns.has("ordinal") ? "ORDER BY ordinal ASC, started_at ASC" : "";
  return queryAll(dbPath, `SELECT ${parts.join(", ")} FROM ${PROVIDER_TURNS} WHERE ${predicates.join(" OR ")} ${order};`);
}

/**
 * 列表阶段只读取短元数据字段（线程、provider thread/turn 的标识与时间），
 * 永不触碰 messages / turn_items / 事件流等重表，也不把完整 payload 载入内存。
 */
export function readThreadSummaries(dbPath, options = {}) {
  const instanceIds = options.instanceIds instanceof Set ? options.instanceIds : null;
  const detected = detectT3CodeSchemaDialect(dbPath);
  if (!detected) return { threads: [] };

  const projectRoots = new Map();
  if (detected.tables.has(PROJECTS)) {
    for (const row of queryAll(dbPath, `SELECT project_id, workspace_root FROM ${PROJECTS};`)) {
      if (row?.project_id && row?.workspace_root) projectRoots.set(row.project_id, row.workspace_root);
    }
  }

  const providerThreadsByThread = new Map();
  const providerThreadsById = new Map();
  for (const row of selectAcpProviderThreads(dbPath, detected.tables)) {
    const driver = firstNonEmpty(row.driver, row.payload_driver, row.provider);
    if (driver && driver !== "acpRegistry") continue;
    const info = {
      providerThreadId: row.provider_thread_id,
      threadId: row.thread_id ?? null,
      providerInstanceId: firstNonEmpty(
        row.provider_instance_id,
        row.payload_instance,
        extractInstanceFromText(row.provider_thread_id),
      ),
      nativeId: firstNonEmpty(row.native_id),
      updatedAt: row.updated_at ?? null,
    };
    // 只接管经 Cockpit 挂载的 WorkBuddy / CodeBuddy 实例线程，其他 ACP 驱动实例一律不认领。
    if (instanceIds && info.providerInstanceId && !instanceIds.has(info.providerInstanceId)) continue;
    providerThreadsById.set(info.providerThreadId, info);
    if (info.threadId) {
      const list = providerThreadsByThread.get(info.threadId) ?? [];
      list.push(info);
      providerThreadsByThread.set(info.threadId, list);
    }
  }

  const turnsByThread = new Map();
  for (const row of selectAcpProviderTurns(dbPath, detected.tables)) {
    const pt = providerThreadsById.get(row.provider_thread_id);
    const driver = firstNonEmpty(row.native_driver, pt ? "acpRegistry" : null, row.provider);
    if (driver && driver !== "acpRegistry") continue;
    const extracted = extractNativeRef(row.native_turn_id)
      || extractNativeRef(row.provider_turn_id)
      || extractNativeRef(pt?.nativeId)
      || extractNativeRef(row.provider_thread_id);
    if (!extracted?.uuid) continue;
    const threadId = row.thread_id ?? pt?.threadId;
    if (!threadId) continue;
    const providerInstanceId = firstNonEmpty(
      row.provider_instance_id,
      row.payload_instance,
      pt?.providerInstanceId,
      extractInstanceFromText(row.provider_turn_id),
      extractInstanceFromText(row.provider_thread_id),
    );
    // 轮次级实例归属校验：非 WorkBuddy / CodeBuddy 实例的轮次不得混入。
    if (instanceIds && !instanceIds.has(String(providerInstanceId ?? ""))) continue;
    const list = turnsByThread.get(threadId) ?? [];
    list.push({
      ordinal: Number.isInteger(row.ordinal) ? row.ordinal : list.length + 1,
      nativeSessionId: extracted.uuid,
      nativeTurnNumber: extracted.turnNumber,
      providerInstanceId,
      nodeId: firstNonEmpty(row.node_id, row.payload_node_id),
      runId: extractRunIdFromText(firstNonEmpty(row.payload_run_id, row.payload_node_id)),
      startedAt: row.started_at ?? null,
      completedAt: row.completed_at ?? null,
    });
    turnsByThread.set(threadId, list);
  }

  const threads = [];
  for (const row of selectThreadRows(dbPath, detected.tables)) {
    if (!row?.thread_id || row.deleted_at || row.payload_deleted_at) continue;
    const acpProviderThreads = providerThreadsByThread.get(row.thread_id) ?? [];
    let acpTurns = turnsByThread.get(row.thread_id) ?? [];
    if (acpTurns.length === 0) {
      for (const pt of acpProviderThreads) {
        const extracted = extractNativeRef(pt.nativeId) || extractNativeRef(pt.providerThreadId);
        if (!extracted?.uuid) continue;
        acpTurns.push({
          ordinal: acpTurns.length + 1,
          nativeSessionId: extracted.uuid,
          nativeTurnNumber: extracted.turnNumber,
          providerInstanceId: pt.providerInstanceId,
          nodeId: null,
          runId: null,
          startedAt: null,
          completedAt: pt.updatedAt,
        });
      }
    }
    if (acpTurns.length === 0 && acpProviderThreads.length === 0) continue;
    acpTurns = sortProviderTurns(acpTurns);

    threads.push({
      threadId: row.thread_id,
      title: firstNonEmpty(row.title),
      createdAt: row.created_at ?? null,
      updatedAt: row.updated_at ?? null,
      archivedAt: row.archived_at ?? null,
      worktreePath: firstNonEmpty(row.worktree_path, row.payload_worktree_path),
      workspaceRoot: projectRoots.get(row.project_id) ?? null,
      providerInstanceId: firstNonEmpty(row.provider_instance_id, row.payload_instance, acpTurns[0]?.providerInstanceId),
      creationSource: firstNonEmpty(row.creation_source),
      relationshipToParent: firstNonEmpty(row.relationship_to_parent),
      parentThreadId: firstNonEmpty(row.parent_thread_id),
      delegatedFrom: firstNonEmpty(row.delegated_from),
      historyOrigin: firstNonEmpty(row.history_origin),
      acpTurns,
    });
  }
  return { threads };
}

/** 读取阶段仅对单条目标线程点查用户消息正文，解析完即可回收。 */
export function readThreadMessages(dbPath, threadId) {
  if (!threadId) return [];
  const tables = listTables(dbPath);
  if (!tables.has(MESSAGES)) return [];
  const columns = tableColumns(dbPath, MESSAGES);
  if (!columns.has("thread_id")) return [];
  const parts = [];
  selectColumn(parts, columns, "message_id");
  selectColumn(parts, columns, "run_id");
  selectColumn(parts, columns, "node_id");
  selectColumn(parts, columns, "role");
  selectJson(parts, columns, "$.role", "payload_role");
  selectColumn(parts, columns, "created_at");
  selectJson(parts, columns, "$.text", "payload_text");
  selectJson(parts, columns, "$.runId", "payload_run_id");
  selectJson(parts, columns, "$.nodeId", "payload_node_id");
  const order = columns.has("created_at") ? "ORDER BY created_at ASC, message_id ASC" : "";
  const rows = queryAll(
    dbPath,
    `SELECT ${parts.join(", ")} FROM ${MESSAGES} WHERE thread_id = ${quoteSqlLiteral(threadId)} ${order};`,
  );
  const messages = [];
  for (const row of rows) {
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
