/**
 * @file Pass 03: Terminal text normalization, execution envelope stripping, legacy card upgrade,
 * and raw command snapshot capture (before Pass 04 rewrites read/search commands to file paths).
 */
import {
  cleanText,
  executionTextValue,
  isCommandPart,
  normalizeExecutionCommandText,
  normalizeExecutionResultText,
  normalizeTerminalText,
  parseMetadata,
  splitFileChangeParts,
  stripExecutionEnvelope,
} from "../shared/meta-and-diff.mjs";

export {
  executionTextValue,
  normalizeExecutionCommandText,
  normalizeExecutionResultText,
  normalizeTerminalText,
  stripExecutionEnvelope,
};

function structuredCardRenderer(card) {
  const cardType = card?.type;
  if (cardType === "file-change") return "diff";
  if (cardType === "code") return "code";
  if (cardType === "command") return "command";
  if (cardType === "result") {
    return ["markdown", "json"].includes(card?.format) ? card.format : "terminal_output";
  }
  if (["markdown", "plain", "json"].includes(card?.format)) return card.format;
  if (cardType === "answer") return "markdown";
  return "plain";
}

function compactJson(value) {
  return JSON.stringify(value);
}

export function normalizeSessionTerminalText(session, { adapterPrefix = "agent", rawCommands = null } = {}) {
  const prefix = String(adapterPrefix || session?.adapter_id || "agent").trim() || "agent";
  for (const turn of Array.isArray(session?.turns) ? session.turns : []) {
    const parts = Array.isArray(turn?.parts) ? turn.parts : [];
    for (const part of parts) {
      if (!part || typeof part !== "object") continue;
      const metadata = parseMetadata(part.metadata_json);
      if ("shell_execution_projection" in metadata) {
        delete metadata.shell_execution_projection;
      }
      const legacyCard = metadata.content_card || metadata.contentCard;
      delete metadata.content_card;
      delete metadata.contentCard;

      let cardType = legacyCard && typeof legacyCard === "object" ? legacyCard.type : null;
      if (typeof cardType !== "string") {
        const kind = part?.content_card?.kind;
        cardType = typeof kind === "string" && kind.includes(".")
          ? kind.slice(kind.lastIndexOf(".") + 1)
          : (typeof kind === "string" ? kind : null);
      }

      const semanticRole = String(part?.content_card?.semantic_role || "").toLowerCase();
      const isFileChange =
        part?.kind === "file_change" ||
        cardType === "file-change" ||
        semanticRole === "file-change" ||
        (legacyCard && typeof legacyCard === "object" && legacyCard.format === "diff") ||
        part?.content_card?.renderer === "diff";

      if (isFileChange) {
        part.kind = "file_change";
        cardType = "file-change";
      }

      if ((cardType === "result" || semanticRole === "result") && typeof part.text === "string") {
        part.text = normalizeExecutionResultText(part.text) || null;
      } else if (cardType === "command" || semanticRole === "command") {
        const field = typeof part.command === "string" ? "command" : "text";
        if (typeof part[field] === "string") {
          part[field] = normalizeExecutionCommandText(part[field]) || null;
        }
      }

      if (isFileChange) {
        part.content_card = {
          schema_version: 1,
          kind: part.content_card?.kind || `${prefix}.file-change`,
          ...(part.content_card?.semantic_role ? { semantic_role: part.content_card.semantic_role } : {}),
          ...(part.content_card?.budget_tier ? { budget_tier: part.content_card.budget_tier } : {}),
          renderer: "diff",
        };
      } else if (
        !part.content_card &&
        legacyCard &&
        typeof legacyCard === "object" &&
        typeof legacyCard.type === "string"
      ) {
        part.content_card = {
          schema_version: 1,
          kind: `${prefix}.${legacyCard.type}`,
          renderer: structuredCardRenderer(legacyCard),
        };
      }

      part.metadata_json = Object.keys(metadata).length > 0 ? compactJson(metadata) : null;
    }

    turn.parts = splitFileChangeParts(parts);

    // Capture raw commands after normalization and splitting, before Pass 04 rewrites read/search commands.
    if (rawCommands && typeof rawCommands.set === "function") {
      for (const part of turn.parts) {
        if (!part || typeof part !== "object" || !isCommandPart(part)) continue;
        const raw = cleanText(part.command) || cleanText(part.text);
        if (raw) rawCommands.set(part, raw);
      }
    }
  }
  return session;
}

export function run(sessions, ctx = {}) {
  const adapterPrefix = ctx.adapterPrefix || "agent";
  const rawCommands = ctx.rawCommands ?? new WeakMap();
  ctx.rawCommands = rawCommands;
  for (const session of sessions) {
    normalizeSessionTerminalText(session, { adapterPrefix, rawCommands });
  }
  return sessions;
}

export const terminalTextPass = Object.freeze({
  id: "terminal-text",
  after: Object.freeze(["prune-empty-turns"]),
  run,
});
