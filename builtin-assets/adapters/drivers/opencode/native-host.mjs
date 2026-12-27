/**
 * @file OpenCode native host: dual-schema SQLite discovery, stable row reads, and subagent bundling.
 * Supports both legacy JSON-in-row tables (`session`/`message`/`part`) and normalized SQLite
 * tables (`session_v2`/`session_message`/`session_part`) via `host.sqlite` and `host.fs`.
 */
import {
  linkChildrenToAnchors,
  parseSubagentTitle,
  summarizeChildTurns,
} from "./domain/subagents.mjs";
import {
  compactObject,
  normalizeTimestamp,
  quoteIdent,
  resolvePatchBudgetBytes,
  sanitizeSessionShortTitle,
} from "./raw/part-parser.mjs";
import {
  buildLegacyJsonContext,
  readLegacyJsonTurnsBySession,
} from "./raw/session-turns-json.mjs";
import {
  buildSqliteSchemaContext,
  readSqliteTurnsBySession,
} from "./raw/session-turns-sqlite.mjs";
import { resolveOpencodeDbPaths } from "./t3code-binding.mjs";

const CONTENT_CARD_SCHEMA_VERSION = "opencode-content-cards-v9";
const MAX_STABLE_READ_ATTEMPTS = 3;

function placeholders(count) {
  return Array.from({ length: count }, () => "?").join(", ");
}

function parseTimestampScore(value) {
  if (value == null) return Number.NEGATIVE_INFINITY;
  if (typeof value === "number" && Number.isFinite(value)) return value;
  const text = String(value).trim();
  if (!text) return Number.NEGATIVE_INFINITY;
  if (/^\d{10,16}$/.test(text)) {
    const num = Number(text);
    return Number.isFinite(num) ? (num >= 1e11 ? num : num * 1000) : Number.NEGATIVE_INFINITY;
  }
  const parsed = Date.parse(text);
  return Number.isFinite(parsed) ? parsed : Number.NEGATIVE_INFINITY;
}

function listTables(host, dbPath) {
  try {
    const rows = host.sqlite.query(dbPath, "SELECT name FROM sqlite_master WHERE type = 'table'");
    return new Set(rows.map((r) => r?.name).filter((n) => typeof n === "string"));
  } catch {
    return new Set();
  }
}

export function sessionVersionToken(host, row) {
  return host.sha256([
    CONTENT_CARD_SCHEMA_VERSION,
    String(row.id),
    String(row.updated_at ?? ""),
    String(row.message_version ?? 0),
    String(row.part_version ?? 0),
  ].join("\0"));
}

export function sessionQueryContext(host, dbPath) {
  const tables = listTables(host, dbPath);
  const legacyJson = buildLegacyJsonContext(host, dbPath, tables);
  const normalizedSqlite = buildSqliteSchemaContext(host, dbPath, tables);
  if (!legacyJson && !normalizedSqlite) return null;
  return {
    legacyJson,
    normalizedSqlite,
    idCol: normalizedSqlite?.idCol ?? legacyJson.idCol,
    parentCol: normalizedSqlite?.parentCol ?? legacyJson?.parentCol ?? null,
    messageColumns: legacyJson?.messageColumns ?? [],
    partColumns: legacyJson?.partColumns ?? [],
  };
}

function sessionSelectSql(subCtx) {
  const {
    table,
    schemaKind,
    idCol,
    titleCol,
    projectCol,
    updatedCol,
    parentCol,
    messageVersionExpr,
    partVersionExpr,
    msgCountExpr,
    partCountExpr,
  } = subCtx;
  const parentExpr = parentCol ? `s.${quoteIdent(parentCol)}` : "NULL";
  return `SELECT s.${quoteIdent(idCol)} AS id, ${titleCol ? `s.${quoteIdent(titleCol)}` : "NULL"} AS title, ${projectCol ? `s.${quoteIdent(projectCol)}` : "NULL"} AS project_path, ${updatedCol ? `s.${quoteIdent(updatedCol)}` : "NULL"} AS updated_at, ${parentExpr} AS parent_id, ${messageVersionExpr} AS message_version, ${partVersionExpr} AS part_version, '${schemaKind}' AS schema_kind, ${msgCountExpr} AS sqlite_msg_count, ${partCountExpr} AS sqlite_part_count FROM ${quoteIdent(table)} s`;
}

function hasNoVersionRows(versionValue) {
  const text = String(versionValue ?? "0").trim();
  if (!text || text === "0") return true;
  const colon = text.lastIndexOf(":");
  if (colon >= 0) return Number(text.slice(colon + 1)) === 0;
  return Number(text) === 0;
}

function shouldPreferSqliteOverLegacyJson(legacyRow, sqliteRow) {
  const sqliteTime = parseTimestampScore(sqliteRow.updated_at);
  const legacyTime = parseTimestampScore(legacyRow.updated_at);
  if (Number.isFinite(sqliteTime) && Number.isFinite(legacyTime) && sqliteTime > legacyTime) {
    return true;
  }
  if (Number(sqliteRow.sqlite_part_count ?? 0) > 0) {
    return true;
  }
  if (hasNoVersionRows(legacyRow.message_version) && Number(sqliteRow.sqlite_msg_count ?? 0) > 0) {
    return true;
  }
  return false;
}

function mergeSessionRows(legacyRows, sqliteRows, sortDirection = "DESC") {
  if (sqliteRows.length === 0) return legacyRows;
  if (legacyRows.length === 0) return sqliteRows;
  const merged = new Map();
  for (const row of legacyRows) {
    merged.set(String(row.id), row);
  }
  for (const row of sqliteRows) {
    const key = String(row.id);
    const existing = merged.get(key);
    if (!existing || shouldPreferSqliteOverLegacyJson(existing, row)) {
      merged.set(key, row);
    }
  }
  const list = [...merged.values()];
  list.sort((a, b) => {
    const scoreA = parseTimestampScore(a.updated_at);
    const scoreB = parseTimestampScore(b.updated_at);
    if (scoreA !== scoreB) {
      return sortDirection === "ASC" ? scoreA - scoreB : scoreB - scoreA;
    }
    return String(a.id).localeCompare(String(b.id));
  });
  return list;
}

function querySubContext(host, subCtx, dbPath, whereClause, params, orderDir) {
  if (!subCtx) return [];
  return host.sqlite.query(
    dbPath,
    `${sessionSelectSql(subCtx)}${whereClause} ORDER BY s.rowid ${orderDir}`,
    params,
  );
}

function allSessionRows(host, context, dbPath) {
  const legacyRows = querySubContext(host, context.legacyJson, dbPath, "", [], "DESC");
  const sqliteRows = querySubContext(host, context.normalizedSqlite, dbPath, "", [], "DESC");
  return mergeSessionRows(legacyRows, sqliteRows, "DESC");
}

function sessionRowsById(host, context, dbPath, sessionId) {
  const legacyRows = context.legacyJson
    ? querySubContext(host, context.legacyJson, dbPath, ` WHERE s.${quoteIdent(context.legacyJson.idCol)} = ?`, [sessionId], "DESC")
    : [];
  const sqliteRows = context.normalizedSqlite
    ? querySubContext(host, context.normalizedSqlite, dbPath, ` WHERE s.${quoteIdent(context.normalizedSqlite.idCol)} = ?`, [sessionId], "DESC")
    : [];
  return mergeSessionRows(legacyRows, sqliteRows, "DESC");
}

function topLevelSessionRows(host, context, dbPath) {
  const topWhere = (subCtx) => subCtx?.parentCol
    ? ` WHERE (s.${quoteIdent(subCtx.parentCol)} IS NULL OR s.${quoteIdent(subCtx.parentCol)} = '')`
    : "";
  const legacyRows = querySubContext(host, context.legacyJson, dbPath, topWhere(context.legacyJson), [], "DESC");
  const sqliteRows = querySubContext(host, context.normalizedSqlite, dbPath, topWhere(context.normalizedSqlite), [], "DESC");
  return mergeSessionRows(legacyRows, sqliteRows, "DESC");
}

function childRowsForParents(host, context, dbPath, parentIds) {
  if (parentIds.length === 0) return [];
  const ph = placeholders(parentIds.length);
  const queryChildren = (subCtx) => {
    if (!subCtx?.parentCol) return [];
    try {
      return querySubContext(
        host,
        subCtx,
        dbPath,
        ` WHERE s.${quoteIdent(subCtx.parentCol)} IN (${ph})`,
        parentIds,
        "ASC",
      );
    } catch {
      return [];
    }
  };
  const legacyRows = queryChildren(context.legacyJson);
  const sqliteRows = queryChildren(context.normalizedSqlite);
  return mergeSessionRows(legacyRows, sqliteRows, "ASC");
}

function readTurnsBySession(host, dbPath, context, rows, options) {
  if (!context || !rows.length) return new Map();
  const legacyIds = [];
  const sqliteIds = [];
  for (const row of rows) {
    const id = String(row.id);
    if (row.schema_kind === "normalized_sqlite" || !context.legacyJson) {
      sqliteIds.push(id);
    } else {
      legacyIds.push(id);
    }
  }
  const combined = new Map();
  if (legacyIds.length && context.legacyJson) {
    for (const [id, turns] of readLegacyJsonTurnsBySession(host, dbPath, context.legacyJson, legacyIds, options)) {
      combined.set(id, turns);
    }
  }
  if (sqliteIds.length && context.normalizedSqlite) {
    for (const [id, turns] of readSqliteTurnsBySession(host, dbPath, context.normalizedSqlite, sqliteIds, options)) {
      combined.set(id, turns);
    }
  }
  return combined;
}

function childSessionEntry(host, childRow, childTurns, dbPath, parentExternalId) {
  const parsed = parseSubagentTitle(childRow.title);
  const rawTitle = childRow.title == null ? null : String(childRow.title).trim();
  const turns = (childTurns ?? []).map((turn) => {
    const { prompt_kind: _kind, prompt_tag: _tag, ...rest } = turn;
    return rest;
  });
  const title = parsed.description
    || sanitizeSessionShortTitle(turns[0]?.user_text)
    || rawTitle
    || null;
  return {
    parsed,
    summary: summarizeChildTurns(turns),
    agentRole: parsed.agentRole ?? null,
    spawnAnchor: null,
    parentTurnIndex: null,
    parentExternalId,
    session: {
      external_id: String(childRow.id),
      title,
      project_path: childRow.project_path == null ? null : String(childRow.project_path),
      started_at: normalizeTimestamp(turns[0]?.started_at) ?? null,
      updated_at: normalizeTimestamp(turns.at(-1)?.ended_at ?? turns.at(-1)?.started_at ?? childRow.updated_at),
      source_locator: dbPath,
      source_fingerprint: sessionVersionToken(host, childRow),
      user_visible: false,
      execution_origin: "subagent",
      execution_purpose: null,
      turns,
    },
  };
}

function buildSessionBundles(host, rootRows, context, dbPath, excludeIds, options) {
  const roots = rootRows
    .filter((row) => !host.path.isInternalExecutionPath(row.project_path))
    .filter((row) => !excludeIds.has(String(row.id)));
  if (roots.length === 0) return [];
  const rootIds = roots.map((row) => String(row.id));
  const childRows = childRowsForParents(host, context, dbPath, rootIds)
    .filter((row) => !host.path.isInternalExecutionPath(row.project_path))
    .filter((row) => !excludeIds.has(String(row.id)));
  const childrenByParent = new Map();
  for (const childRow of childRows) {
    const parentId = String(childRow.parent_id);
    const list = childrenByParent.get(parentId) ?? [];
    list.push(childRow);
    childrenByParent.set(parentId, list);
  }
  const turnsBySession = readTurnsBySession(host, dbPath, context, [...roots, ...childRows], options);

  const bundles = [];
  for (const row of roots) {
    const sessionId = String(row.id);
    const parentTurns = (turnsBySession.get(sessionId) ?? []).map((turn, index) => ({
      ...turn,
      turn_index: index,
    }));
    if (parentTurns.length === 0) continue;
    const childEntries = (childrenByParent.get(sessionId) ?? []).map((childRow) => {
      const childTurns = (turnsBySession.get(String(childRow.id)) ?? []).map((turn, index) => ({
        ...turn,
        turn_index: index,
      }));
      return childSessionEntry(host, childRow, childTurns, dbPath, sessionId);
    });
    linkChildrenToAnchors(parentTurns, childEntries);
    const parentSession = {
      external_id: sessionId,
      title: (row.title == null || !String(row.title).trim())
        ? (sanitizeSessionShortTitle(parentTurns[0]?.user_text) || null)
        : String(row.title).trim(),
      project_path: row.project_path == null ? null : String(row.project_path),
      started_at: normalizeTimestamp(parentTurns[0]?.started_at) ?? null,
      updated_at: normalizeTimestamp(parentTurns.at(-1)?.ended_at ?? parentTurns.at(-1)?.started_at ?? row.updated_at),
      source_locator: dbPath,
      source_fingerprint: sessionVersionToken(host, row),
      user_visible: true,
      execution_origin: "opencode",
      execution_purpose: null,
      turns: parentTurns,
    };
    bundles.push([parentSession, ...childEntries.map((entry) => entry.session)]);
  }
  return bundles;
}

function buildOrphanChildSession(host, childRow, childTurns, dbPath, parentExternalId) {
  const entry = childSessionEntry(host, childRow, childTurns, dbPath, parentExternalId);
  entry.session.execution_purpose = JSON.stringify(compactObject({
    parent_external_id: parentExternalId,
    agent_role: entry.agentRole,
  }));
  return entry.session;
}

function snapshotTokenFor(host, context, dbPath, requestedSessionId, parentIdHint) {
  const rows = [];
  const current = sessionRowsById(host, context, dbPath, requestedSessionId);
  rows.push(...current);
  const targetRow = current[0] ?? null;
  if (targetRow && context.parentCol && targetRow.parent_id) {
    rows.push(...sessionRowsById(host, context, dbPath, String(targetRow.parent_id)));
    rows.push(...childRowsForParents(host, context, dbPath, [String(targetRow.parent_id)]));
  } else if (targetRow) {
    rows.push(...childRowsForParents(host, context, dbPath, [String(targetRow.id)]));
  } else if (parentIdHint) {
    rows.push(...sessionRowsById(host, context, dbPath, parentIdHint));
  }
  return rows
    .map((row) => [
      row.id ?? "",
      row.updated_at ?? "",
      row.message_version ?? "",
      row.part_version ?? "",
      row.sqlite_msg_count ?? "",
      row.sqlite_part_count ?? "",
      row.schema_kind ?? "",
    ].join(":"))
    .sort()
    .join("|");
}

function readStableSingleSession(host, context, dbPath, requestedSessionId, excludeIds, options) {
  const initialRows = sessionRowsById(host, context, dbPath, requestedSessionId);
  if (initialRows.length === 0) return [];
  const initialParentId = (context.parentCol && initialRows[0].parent_id)
    ? String(initialRows[0].parent_id)
    : null;

  for (let attempt = 0; attempt < MAX_STABLE_READ_ATTEMPTS; attempt += 1) {
    const beforeToken = snapshotTokenFor(host, context, dbPath, requestedSessionId, initialParentId);
    const targetRows = sessionRowsById(host, context, dbPath, requestedSessionId);
    if (targetRows.length === 0) return [];
    const target = targetRows[0];
    let value;
    if (!context.parentCol || !target.parent_id) {
      value = buildSessionBundles(host, targetRows, context, dbPath, excludeIds, options).flat();
    } else {
      const parentId = String(target.parent_id);
      const parentRows = sessionRowsById(host, context, dbPath, parentId);
      let found = null;
      if (parentRows.length > 0) {
        for (const bundle of buildSessionBundles(host, parentRows, context, dbPath, excludeIds, options)) {
          const child = bundle.find((session) => session.external_id === String(target.id));
          if (child) {
            found = [child];
            break;
          }
        }
      }
      if (found) {
        value = found;
      } else {
        const rawTurns = readTurnsBySession(host, dbPath, context, [target], options).get(String(target.id)) ?? [];
        const childTurns = rawTurns.map((turn, index) => ({ ...turn, turn_index: index }));
        value = [buildOrphanChildSession(host, target, childTurns, dbPath, parentId)];
      }
    }
    const afterToken = snapshotTokenFor(host, context, dbPath, requestedSessionId, initialParentId);
    if (afterToken === beforeToken) return value;
  }

  host.warn(`OpenCode session changed while reading: ${requestedSessionId}`);
  throw new Error(`OpenCode session changed while it was being read: ${requestedSessionId}`);
}

export function extractClaimedIds(params, context) {
  const claimed = new Set();
  for (const list of [params?.claimed_native_ids, context?.claimed_native_ids]) {
    if (!Array.isArray(list)) continue;
    for (const item of list) {
      if (typeof item === "string" && item.trim()) claimed.add(item.trim());
    }
  }
  return claimed;
}

export function listNativeSessions(host, source, context) {
  const excludeIds = extractClaimedIds(null, context);
  const dbPaths = resolveOpencodeDbPaths(host, source);
  const descriptors = [];
  const seen = new Set();

  host.progress({ stage: "reading", operation: "list_sessions" });

  for (const dbPath of dbPaths) {
    const queryCtx = sessionQueryContext(host, dbPath);
    if (!queryCtx) continue;
    const rows = allSessionRows(host, queryCtx, dbPath)
      .filter((row) => !host.path.isInternalExecutionPath(row.project_path))
      .filter((row) => !excludeIds.has(String(row.id)));

    for (let i = 0; i < rows.length; i += 1) {
      const row = rows[i];
      const id = String(row.id);
      if (seen.has(id)) continue;
      seen.add(id);
      if (i === 0 || i === rows.length - 1 || (i + 1) % 20 === 0) {
        host.progress({
          stage: "reading",
          operation: "list_sessions",
          current: i + 1,
          total: rows.length,
          path: id,
        });
      }
      descriptors.push({
        external_id: id,
        updated_at: normalizeTimestamp(row.updated_at),
        source_locator: dbPath,
        version_token: sessionVersionToken(host, row),
      });
    }
  }

  return descriptors;
}

export function readNativeSessions(host, source, params, context) {
  const excludeIds = extractClaimedIds(params, context);
  const requestedSessionId = typeof params?.session_id === "string" && params.session_id.trim()
    ? params.session_id.trim()
    : null;
  if (requestedSessionId && excludeIds.has(requestedSessionId)) return [];

  const options = {
    patchBudgetBytes: resolvePatchBudgetBytes(source?.config),
    warnFn: (msg) => host.warn(msg),
  };

  const dbPaths = resolveOpencodeDbPaths(host, source);
  const sessions = [];
  const seen = new Set();

  for (const dbPath of dbPaths) {
    const queryCtx = sessionQueryContext(host, dbPath);
    if (!queryCtx) continue;
    if (requestedSessionId) {
      const bundle = readStableSingleSession(host, queryCtx, dbPath, requestedSessionId, excludeIds, options);
      if (bundle.length > 0) return bundle;
      continue;
    }
    const bundles = buildSessionBundles(
      host,
      topLevelSessionRows(host, queryCtx, dbPath),
      queryCtx,
      dbPath,
      excludeIds,
      options,
    );
    for (const session of bundles.flat()) {
      if (seen.has(session.external_id)) continue;
      seen.add(session.external_id);
      sessions.push(session);
    }
  }

  return sessions;
}

/**
 * Delegated entry invoked by `wrappers/t3code` via `delegate.readNativeSession(nativeSessionId, opts)`.
 * Always searches aggregated OpenCode databases and returns `{ root, children }` (or `null`).
 */
export function readNativeSessionBundle(host, ref) {
  const nativeSessionId = typeof ref?.nativeSessionId === "string" ? ref.nativeSessionId.trim() : "";
  if (!nativeSessionId) return null;
  const dbPaths = resolveOpencodeDbPaths(host, null, { forDelegation: true });
  const options = { warnFn: (msg) => host.warn(msg) };
  const emptyExclude = new Set();

  for (const dbPath of dbPaths) {
    const queryCtx = sessionQueryContext(host, dbPath);
    if (!queryCtx) continue;
    const bundle = readStableSingleSession(host, queryCtx, dbPath, nativeSessionId, emptyExclude, options);
    if (bundle.length > 0) {
      return {
        root: bundle[0],
        children: bundle.slice(1),
      };
    }
  }
  return null;
}
