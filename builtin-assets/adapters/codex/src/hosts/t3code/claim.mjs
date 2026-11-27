import { columnOrNull, jsonAt, listTables, queryAll, tableColumns } from "./t3-sqlite.mjs";
import { codexConditions, extractNativeSessionId } from "./thread-query.mjs";

const DRIVER = "codex";
const MIRROR_NAMESPACE = "thread:subagent:";

const THREADS = "orchestration_v2_projection_threads";
const PROVIDER_THREADS = "orchestration_v2_projection_provider_threads";
const PROVIDER_TURNS = "orchestration_v2_projection_provider_turns";

function firstString(...values) {
  for (const value of values) {
    if (typeof value === "string" && value.trim()) return value.trim();
  }
  return null;
}

function importBaseOf(threadId) {
  const match = String(threadId ?? "").match(/^import:[^:]+:(.+)$/);
  return match ? match[1] : null;
}

/**
 * 认领屏蔽集合：收集本驱动全部「非外部导入」T3 线程（含已删除）绑定的底层原生会话标识。
 * `import:*` 线程只认领其在 T3 中新增的独立续聊原生会话段，绝不屏蔽原始导入会话。
 */
export function loadClaimedNativeIds(dbPath) {
  const claimed = new Set();
  const tables = listTables(dbPath);
  if (!tables.has(THREADS)) return claimed;

  const importBases = new Map();
  const threadColumns = tableColumns(dbPath, THREADS);
  const threadSelects = [
    columnOrNull(threadColumns, "thread_id", "thread_id", "t"),
    threadColumns.has("payload_json")
      ? `${jsonAt("t.payload_json", "$.creationSource")} AS payload_creation_source`
      : "NULL AS payload_creation_source",
    threadColumns.has("payload_json")
      ? `${jsonAt("t.payload_json", "$.lineage.relationshipToParent")} AS payload_relationship`
      : "NULL AS payload_relationship",
  ];
  for (const row of queryAll(dbPath, `SELECT ${threadSelects.join(", ")} FROM ${THREADS} t;`)) {
    const threadId = row?.thread_id;
    if (typeof threadId !== "string" || threadId.startsWith(MIRROR_NAMESPACE)) continue;
    // 非命名空间形态的镜像行同样不是独立会话：双 JSON 字段同时命中即排除。
    if (row.payload_creation_source === "provider" && row.payload_relationship === "subagent") continue;
    importBases.set(threadId, importBaseOf(threadId));
  }

  const collect = (rows, nativeValueOf) => {
    for (const row of rows) {
      const threadId = row.thread_id;
      if (typeof threadId !== "string" || threadId.startsWith(MIRROR_NAMESPACE)) continue;
      if (!importBases.has(threadId)) continue;
      const nativeId = nativeValueOf(row);
      if (!nativeId) continue;
      if (importBases.get(threadId) === nativeId) continue;
      claimed.add(nativeId);
    }
  };

  if (tables.has(PROVIDER_THREADS)) {
    const columns = tableColumns(dbPath, PROVIDER_THREADS);
    const conditions = codexConditions(columns, "pt");
    if (conditions.length && columns.has("thread_id")) {
      const selects = [
        columnOrNull(columns, "thread_id", "thread_id", "pt"),
        columns.has("payload_json") ? `${jsonAt("pt.payload_json", "$.nativeThreadRef.nativeId")} AS payload_native_id` : "NULL AS payload_native_id",
        columnOrNull(columns, "provider_thread_id", "provider_thread_id", "pt"),
      ];
      collect(
        queryAll(dbPath, `SELECT ${selects.join(", ")} FROM ${PROVIDER_THREADS} pt WHERE (${conditions.join(" OR ")});`),
        (row) => firstString(extractNativeSessionId(row.payload_native_id), extractNativeSessionId(row.provider_thread_id)),
      );
    }
  }

  if (tables.has(PROVIDER_TURNS)) {
    const columns = tableColumns(dbPath, PROVIDER_TURNS);
    const conditions = codexConditions(columns, "tn", { turn: true });
    if (conditions.length && columns.has("thread_id")) {
      const selects = [
        columnOrNull(columns, "thread_id", "thread_id", "tn"),
        columnOrNull(columns, "provider_thread_id", "provider_thread_id", "tn"),
        columnOrNull(columns, "provider_turn_id", "provider_turn_id", "tn"),
        columns.has("payload_json") ? `${jsonAt("tn.payload_json", "$.nativeTurnRef.nativeId")} AS payload_native_turn_id` : "NULL AS payload_native_turn_id",
      ];
      collect(
        queryAll(dbPath, `SELECT ${selects.join(", ")} FROM ${PROVIDER_TURNS} tn WHERE (${conditions.join(" OR ")});`),
        (row) => firstString(
          extractNativeSessionId(row.payload_native_turn_id),
          extractNativeSessionId(row.provider_thread_id),
          extractNativeSessionId(row.provider_turn_id),
        ),
      );
    }
  }

  return claimed;
}
