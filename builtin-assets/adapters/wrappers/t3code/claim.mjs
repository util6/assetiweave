/**
 * @file T3 Code provider matching, native session ID extraction, and claim-set queries.
 * `import:*` threads never claim their `importBase` native session; mirror rows are excluded.
 */
import { columnOrNull, jsonAt, listTables, queryAll, tableColumns } from "./schema-db.mjs";

export const MIRROR_NAMESPACE = "thread:subagent:";
export const THREADS = "orchestration_v2_projection_threads";
export const PROVIDER_THREADS = "orchestration_v2_projection_provider_threads";
export const PROVIDER_TURNS = "orchestration_v2_projection_provider_turns";

export function firstString(...values) {
  for (const value of values) {
    if (typeof value === "string" && value.trim()) return value.trim();
    if (typeof value === "number" && Number.isFinite(value)) return String(value);
  }
  return null;
}

export function decodeUriSafe(text) {
  try {
    return decodeURIComponent(text);
  } catch {
    return text;
  }
}

function stripInstancePrefix(raw) {
  const match = String(raw || "").match(/^provider-instance:[^:]+:(.+)$/i);
  return match ? match[1] : raw;
}

function looksOpaqueId(value) {
  return typeof value === "string" &&
    value.length > 0 &&
    !value.includes(":provider:") &&
    !value.includes("/") &&
    /^[A-Za-z0-9._:-]+$/.test(value);
}

export function isTurnScopedId(value) {
  return typeof value === "string" && /^(?:msg_|turn:|pending:)/i.test(value.trim());
}

export function resolveTurnNativeSessionId({
  payloadNativeTurnId,
  providerThreadNativeId,
  providerThreadId,
  providerTurnId,
  preferThreadNativeId = false,
}) {
  if (preferThreadNativeId && providerThreadNativeId && !isTurnScopedId(providerThreadNativeId)) {
    return providerThreadNativeId;
  }
  const fromTurnPayload = extractNativeSessionId(payloadNativeTurnId);
  if (fromTurnPayload && !isTurnScopedId(fromTurnPayload)) {
    return fromTurnPayload;
  }
  const fromThread = firstString(
    providerThreadNativeId,
    extractNativeSessionId(providerThreadId),
  );
  if (fromThread && !isTurnScopedId(fromThread)) {
    return fromThread;
  }
  const fromTurnId = extractNativeSessionId(providerTurnId);
  if (fromTurnId && !isTurnScopedId(fromTurnId)) {
    return fromTurnId;
  }
  return fromTurnPayload ?? fromThread ?? fromTurnId ?? null;
}

export function extractNativeSessionId(value) {
  if (typeof value !== "string" || !value.trim()) return null;
  const decoded = decodeUriSafe(value).trim();
  const rejectPending = (candidate) => {
    const cleaned = candidate ? stripInstancePrefix(candidate.trim()) : "";
    if (!cleaned || /^pending:/i.test(cleaned)) return null;
    return cleaned;
  };
  const threadMatch = decoded.match(/native-thread:([^:?#/]+)/i);
  if (threadMatch?.[1]?.trim()) return rejectPending(threadMatch[1]);
  const turnMatch = decoded.match(/native-turn:([^:]+?)(?::turn:\d+)?$/i);
  if (turnMatch?.[1]?.trim() && !turnMatch[1].includes(":turn:")) {
    return rejectPending(turnMatch[1]);
  }
  const instTurnMatch = decoded.match(/native-turn:provider-instance:[^:]+:([^:]+):turn:\d+$/i);
  if (instTurnMatch?.[1]?.trim()) return rejectPending(instTurnMatch[1]);
  const bareInstTurn = decoded.match(/^provider-instance:[^:]+:([^:]+):turn:\d+$/i);
  if (bareInstTurn?.[1]?.trim()) return rejectPending(bareInstTurn[1]);
  const bareTurnMatch = decoded.match(/^(.+?):turn:\d+$/i);
  if (bareTurnMatch?.[1]?.trim()) return rejectPending(bareTurnMatch[1]);
  return looksOpaqueId(decoded) ? rejectPending(decoded) : null;
}

export function importBaseOf(threadId) {
  const match = String(threadId ?? "").match(/^import:[^:]+:(.+)$/);
  return match ? match[1] : null;
}

export function isMirrorRow(threadId, creationSource, relationship) {
  if (typeof threadId !== "string" || threadId.startsWith(MIRROR_NAMESPACE)) return true;
  return creationSource === "provider" && relationship === "subagent";
}

function sqlLiteral(value) {
  return `'${String(value).replace(/'/g, "''")}'`;
}

export function buildProviderConditions(columns, qualifier, binding, { turn = false } = {}) {
  const providers = Array.isArray(binding?.providerNames) ? binding.providerNames : [];
  const instances = Array.isArray(binding?.instanceIds) ? binding.instanceIds : [];
  const conditions = [];
  const driverPath = turn ? "$.nativeTurnRef.driver" : "$.nativeThreadRef.driver";

  if (providers.length > 0) {
    const inList = providers.map(sqlLiteral).join(", ");
    if (columns.has("provider")) conditions.push(`${qualifier}.provider IN (${inList})`);
    if (columns.has("driver")) conditions.push(`${qualifier}.driver IN (${inList})`);
    if (columns.has("payload_json")) {
      conditions.push(`${jsonAt(`${qualifier}.payload_json`, driverPath)} IN (${inList})`);
    }
    for (const p of providers) {
      if (columns.has("provider_thread_id")) {
        conditions.push(`${qualifier}.provider_thread_id LIKE ${sqlLiteral(`%:provider:${p}:%`)}`);
      }
      if (turn && columns.has("provider_turn_id")) {
        conditions.push(`${qualifier}.provider_turn_id LIKE ${sqlLiteral(`%:provider:${p}:%`)}`);
      }
    }
  }

  if (instances.length > 0) {
    const instClauseParts = [];
    for (const inst of instances) {
      const low = String(inst).toLowerCase();
      if (columns.has("provider_instance_id")) {
        instClauseParts.push(`(LOWER(${qualifier}.provider_instance_id) = ${sqlLiteral(low)} OR LOWER(${qualifier}.provider_instance_id) LIKE ${sqlLiteral(`${low}\\_%`)} ESCAPE '\\' OR LOWER(${qualifier}.provider_instance_id) LIKE ${sqlLiteral(`${low}-%`)})`);
      }
      if (columns.has("payload_json")) {
        const jsonInst = jsonAt(`${qualifier}.payload_json`, "$.providerInstanceId");
        instClauseParts.push(`(LOWER(${jsonInst}) = ${sqlLiteral(low)} OR LOWER(${jsonInst}) LIKE ${sqlLiteral(`${low}\\_%`)} ESCAPE '\\' OR LOWER(${jsonInst}) LIKE ${sqlLiteral(`${low}-%`)})`);
      }
      if (columns.has("provider_thread_id")) {
        instClauseParts.push(`(${qualifier}.provider_thread_id LIKE ${sqlLiteral(`%:provider-instance:${inst}:%`)} OR ${qualifier}.provider_thread_id LIKE ${sqlLiteral(`%:provider-instance:${inst}_%`)} OR ${qualifier}.provider_thread_id LIKE ${sqlLiteral(`%:provider-instance:${inst}-%`)})`);
      }
      if (turn && columns.has("provider_turn_id")) {
        instClauseParts.push(`(${qualifier}.provider_turn_id LIKE ${sqlLiteral(`%:provider-instance:${inst}:%`)} OR ${qualifier}.provider_turn_id LIKE ${sqlLiteral(`%:provider-instance:${inst}_%`)} OR ${qualifier}.provider_turn_id LIKE ${sqlLiteral(`%:provider-instance:${inst}-%`)})`);
      }
    }
    if (instClauseParts.length > 0) {
      return {
        sql: conditions.length > 0
          ? `((${conditions.join(" OR ")}) AND (${instClauseParts.join(" OR ")}))`
          : `(${instClauseParts.join(" OR ")})`,
      };
    }
  }

  return { sql: conditions.length > 0 ? `(${conditions.join(" OR ")})` : null };
}

/**
 * Collect native session IDs claimed by non-import T3 threads (including deleted threads).
 * `import:*` threads never claim their `importBase` native session.
 */
export function loadClaimedNativeIds(host, dbPath, binding) {
  const claimed = new Set();
  const tables = listTables(host, dbPath);
  if (!tables.has(THREADS)) return claimed;

  const importBases = new Map();
  const threadColumns = tableColumns(host, dbPath, THREADS);
  const threadSelects = [
    columnOrNull(threadColumns, "thread_id", "thread_id", "t"),
    threadColumns.has("payload_json")
      ? `${jsonAt("t.payload_json", "$.creationSource")} AS payload_creation_source`
      : "NULL AS payload_creation_source",
    threadColumns.has("payload_json")
      ? `${jsonAt("t.payload_json", "$.lineage.relationshipToParent")} AS payload_relationship`
      : "NULL AS payload_relationship",
  ];
  for (const row of queryAll(host, dbPath, `SELECT ${threadSelects.join(", ")} FROM ${THREADS} t;`)) {
    if (isMirrorRow(row?.thread_id, row?.payload_creation_source, row?.payload_relationship)) {
      continue;
    }
    importBases.set(row.thread_id, importBaseOf(row.thread_id));
  }

  const collect = (rows, nativeOf) => {
    for (const row of rows) {
      const threadId = row.thread_id;
      if (typeof threadId !== "string" || !importBases.has(threadId)) continue;
      const nativeId = nativeOf(row);
      if (!nativeId) continue;
      if (importBases.get(threadId) === nativeId) continue;
      claimed.add(nativeId);
    }
  };

  const ptNativeByProviderThreadId = new Map();
  if (tables.has(PROVIDER_THREADS)) {
    const columns = tableColumns(host, dbPath, PROVIDER_THREADS);
    const { sql } = buildProviderConditions(columns, "pt", binding);
    if (sql && columns.has("thread_id")) {
      const selects = [
        columnOrNull(columns, "thread_id", "thread_id", "pt"),
        columns.has("payload_json")
          ? `${jsonAt("pt.payload_json", "$.nativeThreadRef.nativeId")} AS payload_native_id`
          : "NULL AS payload_native_id",
        columnOrNull(columns, "provider_thread_id", "provider_thread_id", "pt"),
      ];
      collect(
        queryAll(host, dbPath, `SELECT ${selects.join(", ")} FROM ${PROVIDER_THREADS} pt WHERE ${sql};`),
        (row) => {
          const nativeId = firstString(
            extractNativeSessionId(row.payload_native_id),
            extractNativeSessionId(row.provider_thread_id),
          );
          if (nativeId && row.provider_thread_id) {
            ptNativeByProviderThreadId.set(row.provider_thread_id, nativeId);
          }
          return nativeId;
        },
      );
    }
  }

  if (tables.has(PROVIDER_TURNS)) {
    const columns = tableColumns(host, dbPath, PROVIDER_TURNS);
    const { sql } = buildProviderConditions(columns, "tn", binding, { turn: true });
    if (sql && columns.has("thread_id")) {
      const selects = [
        columnOrNull(columns, "thread_id", "thread_id", "tn"),
        columnOrNull(columns, "provider_thread_id", "provider_thread_id", "tn"),
        columnOrNull(columns, "provider_turn_id", "provider_turn_id", "tn"),
        columns.has("payload_json")
          ? `${jsonAt("tn.payload_json", "$.nativeTurnRef.nativeId")} AS payload_native_turn_id`
          : "NULL AS payload_native_turn_id",
      ];
      collect(
        queryAll(host, dbPath, `SELECT ${selects.join(", ")} FROM ${PROVIDER_TURNS} tn WHERE ${sql};`),
        (row) => resolveTurnNativeSessionId({
          payloadNativeTurnId: row.payload_native_turn_id,
          providerThreadNativeId: ptNativeByProviderThreadId.get(row.provider_thread_id),
          providerThreadId: row.provider_thread_id,
          providerTurnId: row.provider_turn_id,
          preferThreadNativeId: Boolean(binding?.preferThreadNativeId),
        }),
      );
    }
  }

  return claimed;
}
