import { normalizeTimestamp, parseJson, resolvePrompt } from "../lib/protocol.mjs";
import {
  jsonExtract,
  pick,
  quoteIdent,
  sqlCoalesce,
  sqliteJson,
  sqlString,
} from "../lib/sqlite.mjs";
import { normalizePart } from "./part-parser.mjs";
import { accumulateTurnUsage } from "./turn-usage.mjs";
import { classifyPromptText, promptEnvelopePart } from "../domain/protocol-runtime.mjs";
import { messageWireFromParts, routeProtocolFrame, shouldRouteProtocolFrame, wireFlagTrue } from "../domain/omo-routing.mjs";
import { markExplicitFinalAnswers } from "../domain/final-answer.mjs";
import { buildAbsorbedProtocolPart } from "../../protocol-frames/index.mjs";
import { turnHasAnswer } from "../../payload-policy.mjs";

function messageKey(sessionId, messageId) {
  return `${sessionId}\u0000${messageId}`;
}

function turnsForSession(turnsBySession, sessionId) {
  const existing = turnsBySession.get(sessionId);
  if (existing) return existing;
  const turns = [];
  turnsBySession.set(sessionId, turns);
  return turns;
}

function queryV2PartsByMessage(dbPath, v2Context, sessionList) {
  const partsByMessage = new Map();
  const partColumns = v2Context?.partColumns ?? [];
  if (!partColumns.length) return partsByMessage;

  const partSession = pick(partColumns, ["session_id", "sessionID", "session"]);
  const partMessage = pick(partColumns, ["message_id", "messageID", "message"]);
  const partKind = pick(partColumns, ["type", "kind"]);
  const partCallId = pick(partColumns, ["call_id", "callID"]);
  const partData = pick(partColumns, ["data", "json", "metadata"]);
  const partOrdinal = pick(partColumns, ["ordinal"]);
  if (!partMessage) return partsByMessage;

  const ignoredPartTypes = ["reasoning", "step-start", "step-finish", "step_finish", "compaction", "retry", "snapshot"];
  const filters = [];
  if (partSession) filters.push(`${quoteIdent(partSession)} IN (${sessionList})`);
  const kindExpr = partKind ? quoteIdent(partKind) : partData ? jsonExtract(partData, "$.type") : "NULL";
  filters.push(`COALESCE(${kindExpr}, '') NOT IN (${ignoredPartTypes.map(sqlString).join(", ")})`);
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
    ? `CASE WHEN json_extract(${quoteIdent(partData)}, '$.synthetic') IN (1, 'true') THEN 1 ELSE 0 END`
    : "0";
  const ignoredExpr = partData
    ? `CASE WHEN json_extract(${quoteIdent(partData)}, '$.ignored') IN (1, 'true') THEN 1 ELSE 0 END`
    : "0";
  const editDiffsExpr = partData
    ? `CASE
         WHEN ${quoteIdent(partData)} IS NOT NULL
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

  for (const row of sqliteJson(dbPath, sql)) {
    const key = partSession ? messageKey(String(row.session_id), String(row.message_id)) : String(row.message_id);
    const list = partsByMessage.get(key) ?? [];
    list.push(row);
    partsByMessage.set(key, list);
  }
  return partsByMessage;
}

function normalizeInlineContent(inlineContentJson, role) {
  const content = parseJson(inlineContentJson);
  if (!Array.isArray(content) || content.length === 0) return [];
  return content
    .filter((entry) => entry && typeof entry === "object")
    .flatMap((entry) => normalizePart({
      kind: entry.type ?? "text",
      text: entry.text ?? null,
      data: JSON.stringify(entry),
    }, role) ?? [])
    .filter(Boolean);
}

/** 读取 OpenCode v2 (`session_message` + `session_part`) 轮次与工具执行 Part。 */
export function readV2TurnsBySession(dbPath, v2Context, sessionIds) {
  const turnsBySession = new Map();
  if (!v2Context || !sessionIds.length) return turnsBySession;

  const msgCols = v2Context.messageColumns ?? [];
  const msgId = pick(msgCols, ["id", "message_id"]);
  const msgSession = pick(msgCols, ["session_id", "sessionID", "session"]);
  if (!msgId || !msgSession) return turnsBySession;

  const typeCol = pick(msgCols, ["type", "role", "author"]);
  const seqCol = pick(msgCols, ["seq"]);
  const createdCol = pick(msgCols, ["time_created", "created_at"]);
  const updatedCol = pick(msgCols, ["time_updated", "updated_at"]);
  const dataCol = pick(msgCols, ["data", "json", "metadata"]);
  const sessionList = sessionIds.map(sqlString).join(", ");
  const hasPartSession = Boolean(pick(v2Context.partColumns ?? [], ["session_id", "sessionID", "session"]));
  const partsByMessage = queryV2PartsByMessage(dbPath, v2Context, sessionList);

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
    ? `CASE WHEN ${roleExpr} = 'assistant' AND json_valid(${quoteIdent(dataCol)}) AND json_array_length(${quoteIdent(dataCol)}, '$.content') > 0 THEN ${jsonExtract(dataCol, "$.content")} ELSE NULL END`
    : "NULL";

  const roleFilter = typeCol ? ` AND ${quoteIdent(typeCol)} IN ('user', 'assistant')` : "";
  const orderBy = seqCol ? `ORDER BY ${quoteIdent(seqCol)} ASC, rowid ASC` : "ORDER BY rowid ASC";
  const msgSql = `SELECT ${quoteIdent(msgId)} AS id, ${quoteIdent(msgSession)} AS session_id, ${roleExpr} AS role, ${timestampExpr} AS timestamp, ${completedExpr} AS completed_at, ${userTextExpr} AS user_text, ${modelExpr} AS model_json, ${tokensExpr} AS tokens_json, ${costExpr} AS cost, ${currencyExpr} AS currency, ${inlineContentExpr} AS inline_content FROM session_message WHERE ${quoteIdent(msgSession)} IN (${sessionList})${roleFilter} ${orderBy}`;

  const currentBySession = new Map();
  for (const row of sqliteJson(dbPath, msgSql)) {
    const sessionId = String(row.session_id);
    const role = String(row.role || "").toLowerCase();
    const partKey = hasPartSession ? messageKey(sessionId, String(row.id)) : String(row.id);
    const rawParts = partsByMessage.get(partKey) ?? [];
    const wire = messageWireFromParts(rawParts);

    if (role === "user") {
      const syntheticContextParts = [];
      const effectiveRows = wire.synthetic
        ? rawParts
        : rawParts.filter((partRow) => {
          if (wireFlagTrue(partRow?.ignored) || wireFlagTrue(partRow?.data?.ignored)) return false;
          if (wireFlagTrue(partRow?.synthetic) || wireFlagTrue(partRow?.data?.synthetic)) {
            const rawText = String(partRow?.text ?? "").trim();
            if (rawText) {
              syntheticContextParts.push(buildAbsorbedProtocolPart({
                adapterPrefix: "opencode",
                tag: "synthetic",
                plane: "agent_tool",
                text: rawText,
                metadata: { synthetic: true, source: "wire" },
              }));
            }
            return false;
          }
          return true;
        });
      const parts = effectiveRows.flatMap((partRow) => normalizePart(partRow, role) ?? []).filter(Boolean);
      const partText = parts
        .filter((part) => part.role === "user" && part.kind === "text")
        .map((part) => part.text)
        .filter(Boolean)
        .join("\n\n");
      const effectiveUserText = resolvePrompt(row.user_text || partText, "User message");
      const turns = turnsForSession(turnsBySession, sessionId);
      const activeTurn = currentBySession.get(sessionId);
      const fsmState = !activeTurn ? "idle" : (turnHasAnswer(activeTurn) ? "active_answered" : "active_unanswered");
      const classification = classifyPromptText(effectiveUserText, wire, fsmState);
      if (classification.dropped) continue;
      if (shouldRouteProtocolFrame(classification, wire)) {
        if (activeTurn) {
          routeProtocolFrame({ current: activeTurn, classification, wire, text: effectiveUserText });
        } else {
          currentBySession.set(sessionId, {
            external_id: String(row.id),
            turn_index: turns.length,
            user_text: effectiveUserText,
            title: classification.title,
            started_at: normalizeTimestamp(row.timestamp),
            ended_at: null,
            model: null,
            parts: [],
            prompt_kind: "system",
            prompt_tag: classification.tag ?? (wire.synthetic ? "synthetic" : "omo_internal_initiator"),
          });
        }
        continue;
      }
      const envelope = promptEnvelopePart(classification.envelope);
      if (activeTurn) {
        markExplicitFinalAnswers(activeTurn);
        turns.push(activeTurn);
      }
      currentBySession.set(sessionId, {
        external_id: String(row.id),
        turn_index: turns.length,
        user_text: classification.prompt,
        title: classification.title,
        started_at: normalizeTimestamp(row.timestamp),
        ended_at: null,
        model: null,
        parts: [
          ...(envelope ? [envelope] : []),
          ...syntheticContextParts,
          ...parts.filter((part) => part.role !== "user"),
        ],
        ...(classification.promptKind
          ? { prompt_kind: classification.promptKind, prompt_tag: classification.promptTag }
          : {}),
      });
    } else if (role === "assistant" && currentBySession.has(sessionId)) {
      let parts = rawParts.flatMap((partRow) => normalizePart(partRow, role) ?? []).filter(Boolean);
      const current = currentBySession.get(sessionId);
      if (parts.length === 0 && row.inline_content) {
        parts = normalizeInlineContent(row.inline_content, role);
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
  }

  for (const [sessionId, current] of currentBySession) {
    markExplicitFinalAnswers(current);
    turnsForSession(turnsBySession, sessionId).push(current);
  }
  return turnsBySession;
}
