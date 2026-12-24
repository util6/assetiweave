import { normalizeTimestamp, parseJson, resolvePrompt } from "../lib/protocol.mjs";
import {
  jsonExtract,
  pick,
  quoteIdent,
  sqlCoalesce,
  sqliteJson,
  sqlString,
} from "../lib/sqlite.mjs";
import { attachSummaryDiff } from "../domain/summary-diff.mjs";
import { normalizePart, valueText } from "./part-parser.mjs";
import { readV2TurnsBySession } from "./session-turns-v2.mjs";
import { accumulateTurnUsage } from "./turn-usage.mjs";
import { classifyPromptText, promptEnvelopePart } from "../domain/protocol-runtime.mjs";
import { messageWireFromParts, routeProtocolFrame, shouldRouteProtocolFrame, wireFlagTrue } from "../domain/omo-routing.mjs";
import { markExplicitFinalAnswers } from "../domain/final-answer.mjs";
import { buildAbsorbedProtocolPart } from "../../protocol-frames/index.mjs";
import { turnHasAnswer } from "../../payload-policy.mjs";

export function messageKey(sessionId, messageId) {
  return `${sessionId}\u0000${messageId}`;
}

export function turnsForSession(turnsBySession, sessionId) {
  const existing = turnsBySession.get(sessionId);
  if (existing) return existing;
  const turns = [];
  turnsBySession.set(sessionId, turns);
  return turns;
}

export function readTurnsBySession(dbPath, contextOrMsgCols, partColsOrRows, maybeSessionIds) {
  if (Array.isArray(contextOrMsgCols)) {
    return readV1TurnsBySession(dbPath, contextOrMsgCols, partColsOrRows, maybeSessionIds ?? []);
  }
  const context = contextOrMsgCols;
  const rows = Array.isArray(partColsOrRows) ? partColsOrRows : [];
  if (!context || !rows.length) return new Map();

  const v1Ids = [];
  const v2Ids = [];
  for (const row of rows) {
    const id = String(row.id);
    if (row.schema_version === "v2" || !context.v1) v2Ids.push(id);
    else v1Ids.push(id);
  }

  const combined = new Map();
  if (v1Ids.length && context.v1) {
    for (const [id, turns] of readV1TurnsBySession(dbPath, context.v1.messageColumns, context.v1.partColumns, v1Ids)) {
      combined.set(id, turns);
    }
  }
  if (v2Ids.length && context.v2) {
    for (const [id, turns] of readV2TurnsBySession(dbPath, context.v2, v2Ids)) {
      combined.set(id, turns);
    }
  }
  return combined;
}

function readV1TurnsBySession(dbPath, messageColumns, partColumns, sessionIds) {
  const turnsBySession = new Map();
  if (!sessionIds.length) return turnsBySession;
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
  const sessionList = sessionIds.map(sqlString).join(", ");
  const ignoredPartTypes = ["reasoning", "step-start", "step-finish", "step_finish", "compaction", "retry", "snapshot"];
  const partFilters = [];
  if (partSession) partFilters.push(`${quoteIdent(partSession)} IN (${sessionList})`);
  const partTypeExpr = partKind ? quoteIdent(partKind) : partData ? jsonExtract(partData, "$.type") : null;
  if (partTypeExpr) partFilters.push(`COALESCE(${partTypeExpr}, '') NOT IN (${ignoredPartTypes.map(sqlString).join(", ")})`);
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
  // 子代理派发步的稳定标识：child session id / 角色 / 委派 Prompt。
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
    ? `CASE WHEN json_extract(${quoteIdent(partData)}, '$.synthetic') IN (1, 'true') THEN 1 ELSE 0 END`
    : "0";
  const partIgnoredExpr = partData
    ? `CASE WHEN json_extract(${quoteIdent(partData)}, '$.ignored') IN (1, 'true') THEN 1 ELSE 0 END`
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
  const partSql = partMessage
    ? `SELECT ${partSession ? quoteIdent(partSession) : "NULL"} AS session_id, ${quoteIdent(partMessage)} AS message_id, ${partKindExpr} AS kind, ${partTextExpr} AS text, NULL AS data, ${partCommandExpr} AS command, ${partCwdExpr} AS cwd, ${partStatusExpr} AS status, ${partExitExpr} AS exit_code, ${partToolExpr} AS tool, ${partToolInputExpr} AS tool_input, ${partTitleExpr} AS title, ${partDescriptionExpr} AS description, ${partChildSessionExpr} AS child_session_id, ${partSubagentTypeExpr} AS subagent_type, ${partSubagentPromptExpr} AS subagent_prompt, ${sourceExecutionExpr} AS source_execution_id, ${partSyntheticExpr} AS synthetic, ${partIgnoredExpr} AS ignored FROM part ${partWhere} ORDER BY rowid ASC`
    : "";
  const partsByMessage = new Map();
  if (partSql) {
    for (const row of sqliteJson(dbPath, partSql)) {
      const key = partSession
        ? messageKey(String(row.session_id), String(row.message_id))
        : String(row.message_id);
      const list = partsByMessage.get(key) ?? [];
      list.push(row);
      partsByMessage.set(key, list);
    }
  }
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
  const summaryDiffsExpr = dataCol
    ? `CASE
         WHEN ${quoteIdent(dataCol)} IS NOT NULL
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
  const msgSql = `SELECT ${quoteIdent(msgId)} AS id, ${quoteIdent(msgSession)} AS session_id, ${roleExpr} AS role, ${timestampExpr} AS timestamp, ${dataCol ? quoteIdent(dataCol) : "NULL"} AS data, ${summaryDiffsExpr} AS summary_diffs FROM message WHERE ${quoteIdent(msgSession)} IN (${sessionList}) ORDER BY rowid ASC`;
  const currentBySession = new Map();
  const summaryDiffsBySession = new Map();
  for (const message of sqliteJson(dbPath, msgSql)) {
    const sessionId = String(message.session_id);
    const data = parseJson(message.data);
    const role = message.role ?? valueText(data, ["role", "author"]) ?? "";
    const timestamp = message.timestamp ?? valueText(data, ["time", "created_at"]);
    const model = valueText(data, ["modelID", "model_id"])
      ?? (typeof data?.model === "string" ? data.model : data?.model?.id || data?.model?.modelID)
      ?? null;
    const partKey = partSession
      ? messageKey(sessionId, String(message.id))
      : String(message.id);
    const rawPartRows = partsByMessage.get(partKey) ?? [];
    const wire = messageWireFromParts(rawPartRows);
    if (String(role).toLowerCase() === "user") {
      const summaryDiffs = parseJson(message.summary_diffs);
      if (Array.isArray(summaryDiffs) && summaryDiffs.length > 0) {
        summaryDiffsBySession.set(sessionId, summaryDiffs);
      }
      const syntheticContextParts = [];
      const effectiveRows = wire.synthetic
        ? rawPartRows
        : rawPartRows.filter((row) => {
          if (wireFlagTrue(row?.ignored) || wireFlagTrue(row?.data?.ignored)) return false;
          if (wireFlagTrue(row?.synthetic) || wireFlagTrue(row?.data?.synthetic)) {
            const rawText = String(row?.text ?? "").trim();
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
      const parts = effectiveRows
        .flatMap((row) => normalizePart(row, role) ?? [])
        .filter(Boolean);
      const userText = parts
        .filter((part) => part.role === "user" && part.kind === "text")
        .map((part) => part.text)
        .filter(Boolean)
        .join("\n\n");
      const effectiveUserText = resolvePrompt(userText, "User message");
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
            external_id: String(message.id),
            turn_index: turns.length,
            user_text: effectiveUserText,
            title: classification.title,
            started_at: normalizeTimestamp(timestamp),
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
        external_id: String(message.id),
        turn_index: turns.length,
        user_text: classification.prompt,
        title: classification.title,
        started_at: normalizeTimestamp(timestamp),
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
    } else if (currentBySession.has(sessionId)) {
      const parts = rawPartRows
        .flatMap((row) => normalizePart(row, role) ?? [])
        .filter(Boolean);
      const current = currentBySession.get(sessionId);
      accumulateTurnUsage(current, data);
      if (model && !current.model) {
        current.model = model;
      }
      if (attachSummaryDiff(parts, summaryDiffsBySession.get(sessionId))) {
        summaryDiffsBySession.delete(sessionId);
      }
      current.parts.push(...parts);
      current.ended_at = normalizeTimestamp(timestamp) ?? current.ended_at;
    }
  }
  for (const [sessionId, current] of currentBySession) {
    markExplicitFinalAnswers(current);
    turnsForSession(turnsBySession, sessionId).push(current);
  }
  return turnsBySession;
}
