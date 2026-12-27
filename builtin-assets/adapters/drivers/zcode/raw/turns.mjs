import { messageTimestamp, parseJson, sanitizeSessionShortTitle } from "./payload-fields.mjs";
import { accumulateTurnUsage } from "./turn-usage.mjs";
import { loadPartsByMessage, normalizeAssistantPart, userSyntheticTexts, userText, userWireFlags } from "./parts.mjs";

export function displayTurns(turns) {
  return turns
    .filter((turn) => Boolean(String(turn?.user_text ?? "").trim()))
    .map((turn, index) => ({
      ...turn,
      turn_index: index,
    }));
}

export function loadTurns(host, dbPath, sessionId) {
  const partsByMessage = loadPartsByMessage(host, dbPath, sessionId);
  const turns = [];
  let current = null;
  const sql = `
    SELECT id, time_created, data
    FROM message
    WHERE session_id = ?
    ORDER BY time_created ASC, id ASC
  `;
  for (const row of host.sqlite.query(dbPath, sql, [sessionId])) {
    const messageId = String(row.id);
    const data = parseJson(row.data);
    const role = String(data.role || "");
    const createdAt = messageTimestamp(row, data);
    const messageParts = partsByMessage.get(messageId) || [];

    if (role === "user") {
      const wire = userWireFlags(messageParts);
      if (wire.ignored) continue;
      const prompt = userText(messageParts, { includeSynthetic: wire.synthetic });
      if (!prompt) continue;
      if (wire.synthetic) {
        if (current !== null) {
          current.parts.push({
            role: "system",
            kind: "text",
            text: prompt,
            language: null,
            command: null,
            cwd: null,
            status: null,
            exit_code: null,
            command_label: null,
            source_execution_id: null,
            metadata_json: JSON.stringify({ synthetic: true, source: "wire" }),
          });
          current.ended_at = createdAt ?? current.ended_at;
        } else {
          turns.push({
            external_id: messageId,
            turn_index: turns.length,
            user_text: prompt,
            title: null,
            started_at: createdAt,
            ended_at: createdAt,
            model: null,
            wire,
            parts: [],
          });
        }
        continue;
      }
      if (current !== null) {
        turns.push(current);
      }
      const syntheticTexts = userSyntheticTexts(messageParts);
      current = {
        external_id: messageId,
        turn_index: turns.length,
        user_text: prompt,
        title: sanitizeSessionShortTitle(prompt) || null,
        started_at: createdAt,
        ended_at: null,
        model: null,
        wire,
        ...(syntheticTexts.length > 0 ? { synthetic_texts: syntheticTexts } : {}),
        parts: [],
      };
    } else if (current !== null) {
      accumulateTurnUsage(current, data);
      if (!current.model) {
        current.model = data.modelID || data.model || null;
      }
      for (const part of messageParts) {
        current.parts.push(...normalizeAssistantPart(part.data, part.sourceExecutionId));
      }
      current.ended_at = createdAt;
    }
  }
  if (current !== null) {
    turns.push(current);
  }
  return displayTurns(turns);
}
