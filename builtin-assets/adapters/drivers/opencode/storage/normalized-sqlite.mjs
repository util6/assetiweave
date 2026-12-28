/**
 * @file OpenCode normalized SQLite schema reader (`session_v2` / `session_message` / `session_part`).
 * Uses `host.sqlite.query` exclusively (zero node:* imports, zero sqlite3 CLI).
 */
import { messageWireFromParts, wireFlagTrue } from "../omo-routing.mjs";
import {
  IGNORED_PART_TYPES,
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

export function buildSqliteSchemaContext(host, dbPath, tables) {
  if (!tables.has("session_v2") || !tables.has("session_message")) return null;
  const sessionColumns = tableColumns(host, dbPath, "session_v2");
  const messageColumns = tableColumns(host, dbPath, "session_message");
  const hasPartTable = tables.has("session_part");
  const partColumns = hasPartTable ? tableColumns(host, dbPath, "session_part") : [];
  const idCol = pick(sessionColumns, ["id", "session_id"]);
  const msgSessionCol = pick(messageColumns, ["session_id", "sessionID", "session"]);
  if (!idCol || !messageColumns.length || !msgSessionCol) return null;
  const msgTimeCol = pick(messageColumns, ["time_updated", "updated_at", "time_created", "created_at"]);
  const partSessionCol = pick(partColumns, ["session_id", "sessionID", "session"]);
  const partTimeCol = pick(partColumns, ["time_updated", "updated_at", "time_created", "created_at"]);
  const msgMaxExpr = msgTimeCol ? `MAX(sm.${quoteIdent(msgTimeCol)})` : "MAX(sm.rowid)";
  const partMaxExpr = partTimeCol ? `MAX(sp.${quoteIdent(partTimeCol)})` : "MAX(sp.rowid)";
  return {
    table: "session_v2",
    schemaKind: "normalized_sqlite",
    sessionColumns,
    messageColumns,
    partColumns,
    idCol,
    titleCol: pick(sessionColumns, ["title", "name"]),
    projectCol: pick(sessionColumns, ["directory", "project", "project_path", "cwd", "path"]),
    updatedCol: pick(sessionColumns, ["time_updated", "updated_at", "time_created", "created_at"]),
    parentCol: pick(sessionColumns, ["parent_id", "parentID", "parent_session_id", "parent"]),
    messageVersionExpr: `(SELECT COALESCE(${msgMaxExpr}, 0) || ':' || COUNT(*) FROM session_message sm WHERE sm.${quoteIdent(msgSessionCol)} = s.${quoteIdent(idCol)})`,
    partVersionExpr: hasPartTable && partSessionCol
      ? `(SELECT COALESCE(${partMaxExpr}, 0) || ':' || COUNT(*) FROM session_part sp WHERE sp.${quoteIdent(partSessionCol)} = s.${quoteIdent(idCol)})`
      : "0",
    msgCountExpr: `(SELECT COUNT(*) FROM session_message sm WHERE sm.${quoteIdent(msgSessionCol)} = s.${quoteIdent(idCol)})`,
    partCountExpr: hasPartTable && partSessionCol
      ? `(SELECT COUNT(*) FROM session_part sp WHERE sp.${quoteIdent(partSessionCol)} = s.${quoteIdent(idCol)})`
      : "0",
  };
}

function querySqlitePartsByMessage(host, dbPath, sqliteCtx, sessionIds) {
  const partsByMessage = new Map();
  const partColumns = sqliteCtx?.partColumns ?? [];
  if (!partColumns.length) return partsByMessage;

  const partSession = pick(partColumns, ["session_id", "sessionID", "session"]);
  const partMessage = pick(partColumns, ["message_id", "messageID", "message"]);
  const partKind = pick(partColumns, ["type", "kind"]);
  const partCallId = pick(partColumns, ["call_id", "callID"]);
  const partData = pick(partColumns, ["data", "json", "metadata"]);
  const partOrdinal = pick(partColumns, ["ordinal"]);
  if (!partMessage) return partsByMessage;

  const idPlaceholders = placeholders(sessionIds.length);
  const ignoredLiterals = IGNORED_PART_TYPES.map((t) => `'${t}'`).join(", ");
  const filters = [];
  const params = [];
  if (partSession) {
    filters.push(`${quoteIdent(partSession)} IN (${idPlaceholders})`);
    params.push(...sessionIds);
  }
  const kindExpr = partKind ? quoteIdent(partKind) : partData ? jsonExtract(partData, "$.type") : "NULL";
  filters.push(`COALESCE(${kindExpr}, '') NOT IN (${ignoredLiterals})`);
  const where = `WHERE ${filters.join(" AND ")}`;

  const textExpr = partData
    ? sqlCoalesce([
      jsonExtract(partData, "$.text"),
      jsonExtract(partData, "$.content"),
      jsonExtract(partData, "$.state.output"),
      jsonExtract(partData, "$.state.content"),
      jsonExtract(partData, "$.state.error.message"),
      jsonExtract(partData, "$.error.message"),
      jsonExtract(partData, "$.state.metadata.output"),
    ])
    : "NULL";
  const commandExpr = partData
    ? sqlCoalesce([
      jsonExtract(partData, "$.command"),
      jsonExtract(partData, "$.state.input.command"),
      jsonExtract(partData, "$.input.command"),
    ])
    : "NULL";
  const cwdExpr = partData
    ? sqlCoalesce([
      jsonExtract(partData, "$.workdir"),
      jsonExtract(partData, "$.cwd"),
      jsonExtract(partData, "$.directory"),
      jsonExtract(partData, "$.state.input.workdir"),
      jsonExtract(partData, "$.state.input.cwd"),
      jsonExtract(partData, "$.input.workdir"),
      jsonExtract(partData, "$.input.cwd"),
    ])
    : "NULL";
  const statusExpr = partData ? sqlCoalesce([jsonExtract(partData, "$.status"), jsonExtract(partData, "$.state.status")]) : "NULL";
  const exitExpr = partData
    ? sqlCoalesce([jsonExtract(partData, "$.exit_code"), jsonExtract(partData, "$.state.metadata.exit"), jsonExtract(partData, "$.state.exit")])
    : "NULL";
  const toolExpr = partData ? sqlCoalesce([jsonExtract(partData, "$.name"), jsonExtract(partData, "$.tool"), jsonExtract(partData, "$.tool_name")]) : "NULL";
  const toolInputExpr = partData
    ? `CASE WHEN COALESCE(${toolExpr}, '') IN ('write', 'edit') THEN NULL ELSE ${sqlCoalesce([jsonExtract(partData, "$.state.input"), jsonExtract(partData, "$.input")])} END`
    : "NULL";
  const titleExpr = partData ? sqlCoalesce([jsonExtract(partData, "$.title"), jsonExtract(partData, "$.state.title")]) : "NULL";
  const descriptionExpr = partData ? sqlCoalesce([jsonExtract(partData, "$.description"), jsonExtract(partData, "$.state.input.description")]) : "NULL";
  const childSessionExpr = partData
    ? sqlCoalesce([
      jsonExtract(partData, "$.state.metadata.sessionId"),
      jsonExtract(partData, "$.state.metadata.sessionID"),
      jsonExtract(partData, "$.metadata.sessionId"),
      jsonExtract(partData, "$.sessionId"),
      jsonExtract(partData, "$.childSessionId"),
    ])
    : "NULL";
  const subagentTypeExpr = partData
    ? sqlCoalesce([jsonExtract(partData, "$.state.input.subagent_type"), jsonExtract(partData, "$.input.subagent_type"), jsonExtract(partData, "$.subagent_type")])
    : "NULL";
  const subagentPromptExpr = partData
    ? sqlCoalesce([jsonExtract(partData, "$.state.input.prompt"), jsonExtract(partData, "$.input.prompt"), jsonExtract(partData, "$.prompt")])
    : "NULL";
  const execSources = [];
  if (partCallId) execSources.push(quoteIdent(partCallId));
  if (partData) {
    execSources.push(jsonExtract(partData, "$.id"), jsonExtract(partData, "$.callID"), jsonExtract(partData, "$.call_id"));
  }
  const sourceExecExpr = execSources.length ? sqlCoalesce(execSources) : "NULL";
  const syntheticExpr = partData
    ? `CASE WHEN json_valid(${quoteIdent(partData)}) AND json_extract(${quoteIdent(partData)}, '$.synthetic') IN (1, 'true') THEN 1 ELSE 0 END`
    : "0";
  const ignoredExpr = partData
    ? `CASE WHEN json_valid(${quoteIdent(partData)}) AND json_extract(${quoteIdent(partData)}, '$.ignored') IN (1, 'true') THEN 1 ELSE 0 END`
    : "0";
  const maxDiffDataBytes = 4 * 1024 * 1024;
  const editDiffsExpr = partData
    ? `CASE
         WHEN ${quoteIdent(partData)} IS NOT NULL
          AND LENGTH(${quoteIdent(partData)}) <= ${maxDiffDataBytes}
          AND json_valid(${quoteIdent(partData)})
          AND json_type(${quoteIdent(partData)}, '$.state.metadata.files') = 'array'
         THEN (
           SELECT json_group_array(
             json_object(
               'file', json_extract(value, '$.file'),
               'path', json_extract(value, '$.path'),
               'status', json_extract(value, '$.status'),
               'patch', json_extract(value, '$.patch')
             )
           )
           FROM json_each(${quoteIdent(partData)}, '$.state.metadata.files')
           WHERE json_extract(value, '$.patch') IS NOT NULL
             AND trim(json_extract(value, '$.patch')) != ''
         )
         ELSE NULL
       END`
    : "NULL";

  const orderBy = partOrdinal
    ? `ORDER BY ${quoteIdent(partMessage)} ASC, ${quoteIdent(partOrdinal)} ASC, rowid ASC`
    : "ORDER BY rowid ASC";
  const sql = `SELECT ${partSession ? quoteIdent(partSession) : "NULL"} AS session_id, ${quoteIdent(partMessage)} AS message_id, ${kindExpr} AS kind, ${textExpr} AS text, NULL AS data, ${commandExpr} AS command, ${cwdExpr} AS cwd, ${statusExpr} AS status, ${exitExpr} AS exit_code, ${toolExpr} AS tool, ${toolInputExpr} AS tool_input, ${titleExpr} AS title, ${descriptionExpr} AS description, ${childSessionExpr} AS child_session_id, ${subagentTypeExpr} AS subagent_type, ${subagentPromptExpr} AS subagent_prompt, ${sourceExecExpr} AS source_execution_id, ${syntheticExpr} AS synthetic, ${ignoredExpr} AS ignored, ${editDiffsExpr} AS edit_diffs FROM session_part ${where} ${orderBy}`;

  host.sqlite.forEachRow(dbPath, sql, params, (row) => {
    const key = partSession ? messageKey(String(row.session_id), String(row.message_id)) : String(row.message_id);
    const list = partsByMessage.get(key) ?? [];
    list.push(row);
    partsByMessage.set(key, list);
  });
  return partsByMessage;
}

function normalizeInlineContent(inlineContentJson, role, options) {
  const content = parseJson(inlineContentJson);
  if (!Array.isArray(content) || content.length === 0) return [];
  return content
    .filter((entry) => entry && typeof entry === "object")
    .flatMap((entry) => normalizePart({
      kind: entry.type ?? "text",
      text: entry.text ?? null,
      data: JSON.stringify(entry),
    }, role, options) ?? [])
    .filter(Boolean);
}

export function readSqliteTurnsBySession(host, dbPath, sqliteCtx, sessionIds, options = {}) {
  const turnsBySession = new Map();
  if (!sqliteCtx || !sessionIds.length) return turnsBySession;

  const msgCols = sqliteCtx.messageColumns ?? [];
  const msgId = pick(msgCols, ["id", "message_id"]);
  const msgSession = pick(msgCols, ["session_id", "sessionID", "session"]);
  if (!msgId || !msgSession) return turnsBySession;

  const typeCol = pick(msgCols, ["type", "role", "author"]);
  const seqCol = pick(msgCols, ["seq"]);
  const createdCol = pick(msgCols, ["time_created", "created_at"]);
  const updatedCol = pick(msgCols, ["time_updated", "updated_at"]);
  const dataCol = pick(msgCols, ["data", "json", "metadata"]);
  const hasPartSession = Boolean(pick(sqliteCtx.partColumns ?? [], ["session_id", "sessionID", "session"]));
  const partsByMessage = querySqlitePartsByMessage(host, dbPath, sqliteCtx, sessionIds);

  const roleExpr = typeCol ? quoteIdent(typeCol) : dataCol ? jsonExtract(dataCol, "$.role") : "'assistant'";
  const timestampExpr = createdCol
    ? dataCol
      ? sqlCoalesce([quoteIdent(createdCol), jsonExtract(dataCol, "$.time.created")])
      : quoteIdent(createdCol)
    : dataCol
      ? jsonExtract(dataCol, "$.time.created")
      : "NULL";
  const completedExpr = dataCol
    ? sqlCoalesce([
      jsonExtract(dataCol, "$.time.completed"),
      ...(updatedCol ? [quoteIdent(updatedCol)] : []),
      ...(createdCol ? [quoteIdent(createdCol)] : []),
    ])
    : updatedCol
      ? quoteIdent(updatedCol)
      : "NULL";
  const userTextExpr = dataCol
    ? `CASE WHEN ${roleExpr} = 'user' THEN ${jsonExtract(dataCol, "$.text")} ELSE NULL END`
    : "NULL";
  const modelExpr = dataCol
    ? `CASE WHEN ${roleExpr} = 'assistant' THEN ${jsonExtract(dataCol, "$.model")} ELSE NULL END`
    : "NULL";
  const tokensExpr = dataCol
    ? `CASE WHEN ${roleExpr} = 'assistant' THEN ${jsonExtract(dataCol, "$.tokens")} ELSE NULL END`
    : "NULL";
  const costExpr = dataCol
    ? `CASE WHEN ${roleExpr} = 'assistant' THEN ${jsonExtract(dataCol, "$.cost")} ELSE NULL END`
    : "NULL";
  const currencyExpr = dataCol
    ? `CASE WHEN ${roleExpr} = 'assistant' THEN ${jsonExtract(dataCol, "$.currency")} ELSE NULL END`
    : "NULL";
  const inlineContentExpr = dataCol
    ? `CASE WHEN ${roleExpr} = 'assistant' AND LENGTH(${quoteIdent(dataCol)}) <= 4194304 AND json_valid(${quoteIdent(dataCol)}) AND json_array_length(${quoteIdent(dataCol)}, '$.content') > 0 THEN ${jsonExtract(dataCol, "$.content")} ELSE NULL END`
    : "NULL";

  const roleFilter = typeCol ? ` AND ${quoteIdent(typeCol)} IN ('user', 'assistant')` : "";
  const orderBy = seqCol ? `ORDER BY ${quoteIdent(seqCol)} ASC, rowid ASC` : "ORDER BY rowid ASC";
  const msgSql = `SELECT ${quoteIdent(msgId)} AS id, ${quoteIdent(msgSession)} AS session_id, ${roleExpr} AS role, ${timestampExpr} AS timestamp, ${completedExpr} AS completed_at, ${userTextExpr} AS user_text, ${modelExpr} AS model_json, ${tokensExpr} AS tokens_json, ${costExpr} AS cost, ${currencyExpr} AS currency, ${inlineContentExpr} AS inline_content FROM session_message WHERE ${quoteIdent(msgSession)} IN (${placeholders(sessionIds.length)})${roleFilter} ${orderBy}`;

  const currentBySession = new Map();
  host.sqlite.forEachRow(dbPath, msgSql, sessionIds, (row) => {
    const sessionId = String(row.session_id);
    const role = String(row.role || "").toLowerCase();
    const partKey = hasPartSession ? messageKey(sessionId, String(row.id)) : String(row.id);
    const rawParts = partsByMessage.get(partKey) ?? [];
    const wire = messageWireFromParts(rawParts);

    if (role === "user") {
      const syntheticTexts = [];
      const effectiveRows = wire.synthetic
        ? rawParts
        : rawParts.filter((partRow) => {
          if (wireFlagTrue(partRow?.ignored) || wireFlagTrue(partRow?.data?.ignored)) return false;
          if (wireFlagTrue(partRow?.synthetic) || wireFlagTrue(partRow?.data?.synthetic)) {
            const rawText = String(partRow?.text ?? "").trim();
            if (rawText) syntheticTexts.push(rawText);
            return false;
          }
          return true;
        });
      const parts = effectiveRows
        .flatMap((partRow) => normalizePart(partRow, role, options) ?? [])
        .filter(Boolean);
      const partText = parts
        .filter((part) => part.role === "user" && part.kind === "text")
        .map((part) => part.text)
        .filter(Boolean)
        .join("\n\n");
      const effectiveUserText = resolvePrompt(row.user_text || partText, "User message");
      const turns = turnsForSession(turnsBySession, sessionId);
      const activeTurn = currentBySession.get(sessionId);
      if (activeTurn) turns.push(activeTurn);
      currentBySession.set(sessionId, {
        external_id: String(row.id),
        turn_index: turns.length,
        user_text: effectiveUserText,
        title: null,
        started_at: normalizeTimestamp(row.timestamp),
        ended_at: null,
        model: null,
        wire,
        synthetic_texts: syntheticTexts,
        parts: parts.filter((part) => part.role !== "user"),
      });
    } else if (role === "assistant" && currentBySession.has(sessionId)) {
      let parts = rawParts
        .flatMap((partRow) => normalizePart(partRow, role, options) ?? [])
        .filter(Boolean);
      const current = currentBySession.get(sessionId);
      if (parts.length === 0 && row.inline_content) {
        parts = normalizeInlineContent(row.inline_content, role, options);
      }
      const modelObj = parseJson(row.model_json);
      const tokensObj = parseJson(row.tokens_json);
      const usageData = {
        ...(modelObj && typeof modelObj === "object" ? { model: modelObj } : { model: row.model_json }),
        ...(tokensObj && typeof tokensObj === "object" ? { tokens: tokensObj } : {}),
        ...(typeof row.cost === "number" ? { cost: row.cost } : {}),
        ...(typeof row.currency === "string" ? { currency: row.currency } : {}),
      };
      accumulateTurnUsage(current, usageData);
      const modelId = typeof modelObj === "string"
        ? modelObj
        : modelObj?.id || modelObj?.modelID || (typeof row.model_json === "string" && !row.model_json.startsWith("{") ? row.model_json : null);
      if (modelId && !current.model) {
        current.model = modelId;
      }
      current.parts.push(...parts);
      current.ended_at = normalizeTimestamp(row.completed_at ?? row.timestamp) ?? current.ended_at;
    }
  });

  for (const [sessionId, current] of currentBySession) {
    turnsForSession(turnsBySession, sessionId).push(current);
  }
  return turnsBySession;
}
