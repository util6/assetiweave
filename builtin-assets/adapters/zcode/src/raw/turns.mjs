import { parseJson } from "../lib/protocol.mjs";
import { sqliteJson, sqlString } from "../lib/sqlite.mjs";
import { removePersistedShellProjection } from "../domain/content-cards.mjs";
import { classifyPromptText, hasSubstantiveTurnOutput, promptEnvelopePart } from "../domain/protocol-runtime.mjs";
import { buildAbsorbedProtocolPart } from "../../protocol-frames/index.mjs";
import { turnHasAnswer } from "../../payload-policy.mjs";
import { messageTimestamp } from "./payload-fields.mjs";
import { accumulateTurnUsage } from "./turn-usage.mjs";
import { loadPartsByMessage, normalizeAssistantPart, userSyntheticTexts, userText, userWireFlags } from "./parts.mjs";

export function displayTurns(turns) {
  // 合并前保留全部非空人类轮次（含 0 输出中断轮），由 mergeInterruptedTurns
  // 折叠后再通过 pruneEmptyTurns 统一清理未被合并的空轮与空系统轮。
  return turns
    .filter((turn) => hasSubstantiveTurnOutput(turn)
      || (turn?.prompt_kind !== "system" && Boolean(String(turn?.user_text ?? turn?.prompt ?? "").trim())))
    .map((turn, index) => ({
      ...turn,
      turn_index: index,
    }));
}

export function loadTurns(dbPath, sessionId) {
  const partsByMessage = loadPartsByMessage(dbPath, sessionId);
  const turns = [];
  let current = null;
  const fsmStateOf = (turn) => (!turn ? "idle" : (turnHasAnswer(turn) ? "active_answered" : "active_unanswered"));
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
      const wire = userWireFlags(messageParts);
      const prompt = userText(messageParts, { includeSynthetic: wire.synthetic });
      if (!prompt) continue;
      const classification = classifyPromptText(prompt, wire, fsmStateOf(current));
      if (classification.dropped) continue;
      if (wire.synthetic) {
        // Wire 信号：synthetic 帧走协议平面吸收，绝不误开新人类轮次。
        if (current) {
          current.parts.push(buildAbsorbedProtocolPart({
            adapterPrefix: "zcode",
            tag: classification.tag ?? "synthetic",
            plane: classification.plane ?? "agent_tool",
            text: classification.prompt || prompt,
            metadata: { synthetic: true, source: "wire" },
          }));
          current.ended_at = createdAt ?? current.ended_at;
        }
        continue;
      }
      if (current !== null) {
        turns.push(current);
      }
      const envelope = promptEnvelopePart(classification.envelope);
      const syntheticParts = userSyntheticTexts(messageParts).map((syntheticText) => buildAbsorbedProtocolPart({
        adapterPrefix: "zcode",
        tag: "synthetic",
        plane: "agent_tool",
        text: syntheticText,
        metadata: { synthetic: true, source: "wire" },
      }));
      current = {
        external_id: messageId,
        turn_index: turns.length,
        user_text: classification.prompt,
        title: classification.title,
        started_at: createdAt,
        ended_at: null,
        model: null,
        parts: [...(envelope ? [envelope] : []), ...syntheticParts],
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
