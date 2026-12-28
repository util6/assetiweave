/**
 * @file OpenCode legacy JSON-in-row SQLite reader (`session` / `message` / `part`).
 * Uses `host.sqlite.query` exclusively (zero node:* imports, zero sqlite3 CLI).
 */
import { messageWireFromParts, wireFlagTrue } from "../omo-routing.mjs";
import {
  IGNORED_PART_TYPES,
  attachSummaryDiff,
  jsonExtract,
  messageKey,
  normalizePart,
  normalizeTimestamp,
  parseJson,
  pick,
  quoteIdent,
  resolvePrompt,
  sqlCoalesce,
  turnsForSession,
  valueText,
} from "../parts.mjs";
import { accumulateTurnUsage } from "../usage.mjs";

function placeholders(count) {
  return Array.from({ length: count }, () => "?").join(", ");
}

function tableColumns(host, dbPath, tableName) {
  return host.sqlite.query(dbPath, `PRAGMA table_info(${quoteIdent(tableName)})`)
    .map((row) => row.name)
    .filter((name) => typeof name === "string");
}

export function buildLegacyJsonContext(host, dbPath, tables) {
  if (!tables.has("session") || !tables.has("message") || !tables.has("part")) return null;
  const sessionColumns = tableColumns(host, dbPath, "session");
  const messageColumns = tableColumns(host, dbPath, "message");
  const partColumns = tableColumns(host, dbPath, "part");
  const idCol = pick(sessionColumns, ["id", "session_id"]);
  const messageSessionCol = pick(messageColumns, ["session_id", "sessionID", "session"]);
  if (!idCol || !messageColumns.length || !partColumns.length || !messageSessionCol) return null;
  const messageIdCol = pick(messageColumns, ["id", "message_id"]);
  const partSessionCol = pick(partColumns, ["session_id", "sessionID", "session"]);
  const partMessageCol = pick(partColumns, ["message_id", "messageID", "message"]);
  const messageTimeCol = pick(messageColumns, ["time_updated", "updated_at", "time_created", "created_at"]);
  const partTimeCol = pick(partColumns, ["time_updated", "updated_at", "time_created", "created_at"]);
  const messageMaxExpr = messageTimeCol ? `MAX(m.${quoteIdent(messageTimeCol)})` : "MAX(m.rowid)";
  const partMaxExpr = partTimeCol ? `MAX(p.${quoteIdent(partTimeCol)})` : "MAX(p.rowid)";
  return {
    table: "session",
    schemaKind: "legacy_json",
    sessionColumns,
    messageColumns,
    partColumns,
    idCol,
    titleCol: pick(sessionColumns, ["title", "name"]),
    projectCol: pick(sessionColumns, ["project", "project_path", "cwd", "directory", "path"]),
    updatedCol: pick(sessionColumns, ["updated_at", "time_updated", "timeUpdated", "created_at"]),
    parentCol: pick(sessionColumns, ["parent_id", "parentID", "parent_session_id", "parent"]),
    messageVersionExpr: `(SELECT COALESCE(${messageMaxExpr}, 0) || ':' || COUNT(*) FROM message m WHERE m.${quoteIdent(messageSessionCol)} = s.${quoteIdent(idCol)})`,
    partVersionExpr: partSessionCol
      ? `(SELECT COALESCE(${partMaxExpr}, 0) || ':' || COUNT(*) FROM part p WHERE p.${quoteIdent(partSessionCol)} = s.${quoteIdent(idCol)})`
      : messageIdCol && partMessageCol
        ? `(SELECT COALESCE(${partMaxExpr}, 0) || ':' || COUNT(*) FROM part p JOIN message m ON p.${quoteIdent(partMessageCol)} = m.${quoteIdent(messageIdCol)} WHERE m.${quoteIdent(messageSessionCol)} = s.${quoteIdent(idCol)})`
        : "0",
    msgCountExpr: "0",
    partCountExpr: "0",
  };
}

export function readLegacyJsonTurnsBySession(host, dbPath, legacyCtx, sessionIds, options = {}) {
  const turnsBySession = new Map();
  if (!legacyCtx || !sessionIds.length) return turnsBySession;
  const messageColumns = legacyCtx.messageColumns ?? [];
  const partColumns = legacyCtx.partColumns ?? [];
  const msgId = pick(messageColumns, ["id", "message_id"]);
  const msgSession = pick(messageColumns, ["session_id", "sessionID", "session"]);
  if (!msgId || !msgSession) return turnsBySession;

  const roleCol = pick(messageColumns, ["role", "author"]);
  const timeCol = pick(messageColumns, ["created_at", "time_created", "timeCreated", "time"]);
  const dataCol = pick(messageColumns, ["data", "json", "metadata"]);
  const partMessage = pick(partColumns, ["message_id", "messageID", "message"]);
  const partId = pick(partColumns, ["id", "part_id", "partID"]);
  const partSession = pick(partColumns, ["session_id", "sessionID", "session"]);
  const partKind = pick(partColumns, ["type", "kind"]);
  const partTextCol = pick(partColumns, ["text", "content", "output"]);
  const partData = pick(partColumns, ["data", "json", "metadata"]);

  const idPlaceholders = placeholders(sessionIds.length);
  const ignoredLiterals = IGNORED_PART_TYPES.map((t) => `'${t}'`).join(", ");
  const partFilters = [];
  const partParams = [];
  if (partSession) {
    partFilters.push(`${quoteIdent(partSession)} IN (${idPlaceholders})`);
    partParams.push(...sessionIds);
  }
  const partTypeExpr = partKind ? quoteIdent(partKind) : partData ? jsonExtract(partData, "$.type") : null;
  if (partTypeExpr) partFilters.push(`COALESCE(${partTypeExpr}, '') NOT IN (${ignoredLiterals})`);
  const partWhere = partFilters.length ? `WHERE ${partFilters.join(" AND ")}` : "";

  const partKindExpr = partKind ? quoteIdent(partKind) : partData ? jsonExtract(partData, "$.type") : "NULL";
  const partTextExpr = partTextCol
    ? quoteIdent(partTextCol)
    : partData
      ? sqlCoalesce([
        jsonExtract(partData, "$.text"),
        jsonExtract(partData, "$.content"),
        jsonExtract(partData, "$.output"),
        jsonExtract(partData, "$.message"),
        jsonExtract(partData, "$.state.output"),
        jsonExtract(partData, "$.state.metadata.output"),
        jsonExtract(partData, "$.state.title"),
      ])
      : "NULL";
  const partCommandExpr = partData
    ? sqlCoalesce([
      jsonExtract(partData, "$.command"),
      jsonExtract(partData, "$.cmd"),
      jsonExtract(partData, "$.state.input.command"),
      jsonExtract(partData, "$.input.command"),
    ])
    : "NULL";
  const partCwdExpr = partData
    ? sqlCoalesce([
      jsonExtract(partData, "$.cwd"),
      jsonExtract(partData, "$.directory"),
      jsonExtract(partData, "$.state.input.cwd"),
      jsonExtract(partData, "$.input.cwd"),
    ])
    : "NULL";
  const partStatusExpr = partData ? sqlCoalesce([jsonExtract(partData, "$.status"), jsonExtract(partData, "$.state.status")]) : "NULL";
  const partExitExpr = partData
    ? sqlCoalesce([
      jsonExtract(partData, "$.exit_code"),
      jsonExtract(partData, "$.state.metadata.exit"),
      jsonExtract(partData, "$.state.exit"),
    ])
    : "NULL";
  const partToolExpr = partData ? sqlCoalesce([jsonExtract(partData, "$.tool"), jsonExtract(partData, "$.tool_name"), jsonExtract(partData, "$.toolName")]) : "NULL";
  const partToolInputExpr = partData
    ? sqlCoalesce([
      jsonExtract(partData, "$.state.input"),
      jsonExtract(partData, "$.input"),
      jsonExtract(partData, "$.tool_input"),
    ])
    : "NULL";
  const partTitleExpr = partData ? sqlCoalesce([jsonExtract(partData, "$.title"), jsonExtract(partData, "$.state.title")]) : "NULL";
  const partDescriptionExpr = partData ? sqlCoalesce([jsonExtract(partData, "$.description"), jsonExtract(partData, "$.state.input.description")]) : "NULL";
  const partChildSessionExpr = partData
    ? sqlCoalesce([
      jsonExtract(partData, "$.state.metadata.sessionId"),
      jsonExtract(partData, "$.state.metadata.sessionID"),
      jsonExtract(partData, "$.metadata.sessionId"),
      jsonExtract(partData, "$.sessionId"),
      jsonExtract(partData, "$.session_id"),
      jsonExtract(partData, "$.childSessionId"),
    ])
    : "NULL";
  const partSubagentTypeExpr = partData
    ? sqlCoalesce([
      jsonExtract(partData, "$.state.input.subagent_type"),
      jsonExtract(partData, "$.input.subagent_type"),
      jsonExtract(partData, "$.subagent_type"),
      jsonExtract(partData, "$.subagentType"),
    ])
    : "NULL";
  const partSubagentPromptExpr = partData
    ? sqlCoalesce([
      jsonExtract(partData, "$.state.input.prompt"),
      jsonExtract(partData, "$.input.prompt"),
      jsonExtract(partData, "$.prompt"),
    ])
    : "NULL";
  const partSyntheticExpr = partData
    ? `CASE WHEN json_valid(${quoteIdent(partData)}) AND json_extract(${quoteIdent(partData)}, '$.synthetic') IN (1, 'true') THEN 1 ELSE 0 END`
    : "0";
  const partIgnoredExpr = partData
    ? `CASE WHEN json_valid(${quoteIdent(partData)}) AND json_extract(${quoteIdent(partData)}, '$.ignored') IN (1, 'true') THEN 1 ELSE 0 END`
    : "0";
  const sourceExecutionExpressions = partData
    ? [
      jsonExtract(partData, "$.callID"),
      jsonExtract(partData, "$.call_id"),
      jsonExtract(partData, "$.tool_call_id"),
      jsonExtract(partData, "$.state.callID"),
      jsonExtract(partData, "$.state.call_id"),
    ]
    : [];
  if (partId) sourceExecutionExpressions.push(quoteIdent(partId));
  const sourceExecutionExpr = sourceExecutionExpressions.length
    ? sqlCoalesce(sourceExecutionExpressions)
    : "NULL";

  const partsByMessage = new Map();
  if (partMessage) {
    const partSql = `SELECT ${partSession ? quoteIdent(partSession) : "NULL"} AS session_id, ${quoteIdent(partMessage)} AS message_id, ${partKindExpr} AS kind, ${partTextExpr} AS text, NULL AS data, ${partCommandExpr} AS command, ${partCwdExpr} AS cwd, ${partStatusExpr} AS status, ${partExitExpr} AS exit_code, ${partToolExpr} AS tool, ${partToolInputExpr} AS tool_input, ${partTitleExpr} AS title, ${partDescriptionExpr} AS description, ${partChildSessionExpr} AS child_session_id, ${partSubagentTypeExpr} AS subagent_type, ${partSubagentPromptExpr} AS subagent_prompt, ${sourceExecutionExpr} AS source_execution_id, ${partSyntheticExpr} AS synthetic, ${partIgnoredExpr} AS ignored FROM part ${partWhere} ORDER BY rowid ASC`;
    host.sqlite.forEachRow(dbPath, partSql, partParams, (row) => {
      const key = partSession
        ? messageKey(String(row.session_id), String(row.message_id))
        : String(row.message_id);
      const list = partsByMessage.get(key) ?? [];
      list.push(row);
      partsByMessage.set(key, list);
    });
  }

  // Hard SQL guard against multi-megabyte `summary.diffs` blobs OOMing QuickJS;
  // smaller payloads still flow into `attachSummaryDiff` for `patchBudgetBytes` reduction.
  const maxDiffDataBytes = 4 * 1024 * 1024;
  const roleExpr = roleCol
    ? quoteIdent(roleCol)
    : dataCol
      ? sqlCoalesce([jsonExtract(dataCol, "$.role"), jsonExtract(dataCol, "$.author")])
      : "NULL";
  const timestampExpr = timeCol
    ? quoteIdent(timeCol)
    : dataCol
      ? sqlCoalesce([jsonExtract(dataCol, "$.time.created"), jsonExtract(dataCol, "$.created_at"), jsonExtract(dataCol, "$.time")])
      : "NULL";
  const completedExpr = dataCol
    ? sqlCoalesce([jsonExtract(dataCol, "$.time.completed"), jsonExtract(dataCol, "$.time.updated")])
    : "NULL";
  const modelIdExpr = dataCol
    ? sqlCoalesce([
      jsonExtract(dataCol, "$.modelID"),
      jsonExtract(dataCol, "$.model_id"),
      jsonExtract(dataCol, "$.model.id"),
      jsonExtract(dataCol, "$.model.modelID"),
      jsonExtract(dataCol, "$.model"),
    ])
    : "NULL";
  const providerIdExpr = dataCol
    ? sqlCoalesce([
      jsonExtract(dataCol, "$.providerID"),
      jsonExtract(dataCol, "$.provider"),
      jsonExtract(dataCol, "$.model.providerID"),
      jsonExtract(dataCol, "$.model.provider"),
    ])
    : "NULL";
  const tokensExpr = dataCol ? jsonExtract(dataCol, "$.tokens") : "NULL";
  const costExpr = dataCol ? jsonExtract(dataCol, "$.cost") : "NULL";
  const currencyExpr = dataCol ? jsonExtract(dataCol, "$.currency") : "NULL";
  const dataLenExpr = dataCol ? `LENGTH(${quoteIdent(dataCol)})` : "0";
  const summaryDiffsExpr = dataCol
    ? `CASE
         WHEN ${quoteIdent(dataCol)} IS NOT NULL
          AND LENGTH(${quoteIdent(dataCol)}) <= ${maxDiffDataBytes}
          AND json_valid(${quoteIdent(dataCol)})
          AND json_type(${quoteIdent(dataCol)}, '$.summary.diffs') = 'array'
         THEN (
           SELECT json_group_array(
             json_object(
               'file', json_extract(value, '$.file'),
               'path', json_extract(value, '$.path'),
               'status', json_extract(value, '$.status'),
               'patch', json_extract(value, '$.patch')
             )
           )
           FROM json_each(${quoteIdent(dataCol)}, '$.summary.diffs')
           WHERE json_extract(value, '$.patch') IS NOT NULL
             AND trim(json_extract(value, '$.patch')) != ''
         )
         ELSE NULL
       END`
    : "NULL";
  const oversizedSummaryExpr = dataCol
    ? `CASE
         WHEN ${quoteIdent(dataCol)} IS NOT NULL
          AND LENGTH(${quoteIdent(dataCol)}) > ${maxDiffDataBytes}
         THEN 1
         ELSE 0
       END`
    : "0";

  // Never SELECT raw `message.data` wholesale: multi-megabyte `summary.diffs` blobs OOM QuickJS.
  const msgSql = `SELECT ${quoteIdent(msgId)} AS id, ${quoteIdent(msgSession)} AS session_id, ${roleExpr} AS role, ${timestampExpr} AS timestamp, ${completedExpr} AS completed_at, ${modelIdExpr} AS model_id, ${providerIdExpr} AS provider_id, ${tokensExpr} AS tokens_json, ${costExpr} AS cost, ${currencyExpr} AS currency, ${dataLenExpr} AS data_len, ${oversizedSummaryExpr} AS oversized_summary_diffs, ${summaryDiffsExpr} AS summary_diffs FROM message WHERE ${quoteIdent(msgSession)} IN (${idPlaceholders}) ORDER BY rowid ASC`;
  const currentBySession = new Map();
  const summaryDiffsBySession = new Map();

  host.sqlite.forEachRow(dbPath, msgSql, sessionIds, (message) => {
    const sessionId = String(message.session_id);
    if (message.oversized_summary_diffs) {
      options?.warnFn?.(
        `OpenCode message ${message.id} skipped oversized data/summary.diffs (${message.data_len} bytes > ${maxDiffDataBytes} bytes)`,
      );
    }
    const role = message.role ?? "";
    const timestamp = message.timestamp ?? null;
    const completedAt = message.completed_at ?? timestamp;
    const model = typeof message.model_id === "string" && message.model_id.trim()
      ? message.model_id.trim()
      : null;
    const partKey = partSession
      ? messageKey(sessionId, String(message.id))
      : String(message.id);
    const rawPartRows = partsByMessage.get(partKey) ?? [];
    const wire = messageWireFromParts(rawPartRows);

    if (String(role).toLowerCase() === "user") {
      const summaryDiffs = message.summary_diffs ? parseJson(message.summary_diffs) : null;
      if (Array.isArray(summaryDiffs) && summaryDiffs.length > 0) {
        summaryDiffsBySession.set(sessionId, summaryDiffs);
      }
      const syntheticTexts = [];
      const effectiveRows = wire.synthetic
        ? rawPartRows
        : rawPartRows.filter((row) => {
          if (wireFlagTrue(row?.ignored) || wireFlagTrue(row?.data?.ignored)) return false;
          if (wireFlagTrue(row?.synthetic) || wireFlagTrue(row?.data?.synthetic)) {
            const rawText = String(row?.text ?? "").trim();
            if (rawText) syntheticTexts.push(rawText);
            return false;
          }
          return true;
        });
      const parts = effectiveRows
        .flatMap((row) => normalizePart(row, role, options) ?? [])
        .filter(Boolean);
      const userText = parts
        .filter((part) => part.role === "user" && part.kind === "text")
        .map((part) => part.text)
        .filter(Boolean)
        .join("\n\n");
      const effectiveUserText = resolvePrompt(userText, "User message");
      const turns = turnsForSession(turnsBySession, sessionId);
      const activeTurn = currentBySession.get(sessionId);
      if (activeTurn) turns.push(activeTurn);
      currentBySession.set(sessionId, {
        external_id: String(message.id),
        turn_index: turns.length,
        user_text: effectiveUserText,
        title: null,
        started_at: normalizeTimestamp(timestamp),
        ended_at: null,
        model: null,
        wire,
        synthetic_texts: syntheticTexts,
        parts: parts.filter((part) => part.role !== "user"),
      });
    } else if (currentBySession.has(sessionId)) {
      const parts = rawPartRows
        .flatMap((row) => normalizePart(row, role, options) ?? [])
        .filter(Boolean);
      const current = currentBySession.get(sessionId);
      const tokensObj = message.tokens_json ? parseJson(message.tokens_json) : null;
      const usageData = {
        ...(tokensObj && typeof tokensObj === "object" ? { tokens: tokensObj } : {}),
        ...(message.provider_id ? { providerID: message.provider_id } : {}),
        ...(typeof message.cost === "number" ? { cost: message.cost } : {}),
        ...(typeof message.currency === "string" ? { currency: message.currency } : {}),
        ...(model ? { modelID: model } : {}),
      };
      accumulateTurnUsage(current, usageData);
      if (model && !current.model) {
        current.model = model;
      }
      if (attachSummaryDiff(parts, summaryDiffsBySession.get(sessionId), options)) {
        summaryDiffsBySession.delete(sessionId);
      }
      current.parts.push(...parts);
      current.ended_at = normalizeTimestamp(completedAt) ?? current.ended_at;
    }
  });

  for (const [sessionId, current] of currentBySession) {
    turnsForSession(turnsBySession, sessionId).push(current);
  }
  return turnsBySession;
}
