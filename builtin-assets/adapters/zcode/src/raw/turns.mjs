import { parseJson } from "../lib/protocol.mjs";
import { sqliteJson, sqlString } from "../lib/sqlite.mjs";
import { removePersistedShellProjection } from "../domain/content-cards.mjs";
import { messageTimestamp } from "./payload-fields.mjs";
import { accumulateTurnUsage } from "./turn-usage.mjs";
import { loadPartsByMessage, normalizeAssistantPart, userText } from "./parts.mjs";
import { classifyPromptText, promptEnvelopePart } from "../domain/prompt-classification.mjs";

export function displayTurns(turns) {
  const visible = turns.filter(
    (turn) => (Array.isArray(turn.parts) && turn.parts.length > 0) || turn.prompt_kind === "system",
  );
  return visible.map((turn, index) => ({
    ...turn,
    turn_index: index,
  }));
}

export function loadTurns(dbPath, sessionId) {
  const partsByMessage = loadPartsByMessage(dbPath, sessionId);
  const turns = [];
  let current = null;
  const sql = `
    SELECT id, time_created, data
    FROM message
    WHERE session_id = ${sqlString(sessionId)}
    ORDER BY time_created ASC, id ASC
  `;
  for (const row of sqliteJson(dbPath, sql)) {
    const messageId = String(row.id);
    const data = parseJson(row.data);
    const role = String(data.role || "");
    const createdAt = messageTimestamp(row, data);
    const messageParts = partsByMessage.get(messageId) || [];
    if (role === "user") {
      const prompt = userText(messageParts);
      if (!prompt) continue;
      if (current !== null) {
        turns.push(current);
      }
      const classification = classifyPromptText(prompt);
      const envelope = promptEnvelopePart(classification.envelope);
      current = {
        external_id: messageId,
        turn_index: turns.length,
        user_text: classification.prompt,
        title: classification.title,
        started_at: createdAt,
        ended_at: null,
        model: null,
        parts: envelope ? [envelope] : [],
        ...(classification.promptKind
          ? { prompt_kind: classification.promptKind, prompt_tag: classification.promptTag }
          : {}),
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
  return displayTurns(turns).map((turn) => ({
    ...turn,
    parts: turn.parts.map((part) => removePersistedShellProjection(part)),
  }));
}
