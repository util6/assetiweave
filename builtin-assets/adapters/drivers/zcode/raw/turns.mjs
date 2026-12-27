import { messageTimestamp, parseJson, sanitizeSessionShortTitle } from "./payload-fields.mjs";
import { accumulateTurnUsage } from "./turn-usage.mjs";
import { loadPartsByMessage, normalizeAssistantPart, userText, userWireFlags } from "./parts.mjs";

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
      if (wire.ignored || wire.synthetic) continue;
      const prompt = userText(messageParts);
      if (!prompt) continue;
      if (current !== null) {
        turns.push(current);
      }
      current = {
        external_id: messageId,
        turn_index: turns.length,
        user_text: prompt,
        title: sanitizeSessionShortTitle(prompt) || null,
        started_at: createdAt,
        ended_at: null,
        model: null,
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
