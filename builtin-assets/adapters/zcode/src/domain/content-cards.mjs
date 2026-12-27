import { compactJson, parseJson } from "../lib/protocol.mjs";
import { splitFileChangeParts } from "./file-diff.mjs";
import {
  applyTextBudgets,
  captureRawCommands,
  compactAmbientActions,
  mergeInterruptedTurns,
  normalizeSessionPayload,
} from "../../payload-policy.mjs";
import { pruneEmptyTurns } from "../../protocol-frames/index.mjs";

export function removePersistedShellProjection(part) {
  if (!part || typeof part !== "object") return part;
  const metadata = parseJson(part.metadata_json);
  if (!("shell_execution_projection" in metadata)) return part;
  delete metadata.shell_execution_projection;
  part.metadata_json = Object.keys(metadata).length > 0 ? compactJson(metadata) : null;
  return part;
}

export function executionTextValue(value, depth = 0) {
  if (value == null || depth > 6) return "";
  if (typeof value === "string") {
    const source = value.trim();
    if (source.startsWith("[") || source.startsWith("{") || source.startsWith('"')) {
      try {
        return executionTextValue(JSON.parse(source), depth + 1);
      } catch {
        // Not valid JSON, keep as is
      }
    }
    return value;
  }
  if (typeof value === "boolean") return value ? "true" : "false";
  if (typeof value === "number") return String(value);
  if (Array.isArray(value)) {
    const fragmentKeys = new Set(["stdout", "stderr", "output", "result", "content", "text", "message"]);
    const structuredFragments = value.length > 0 && value.every(
      (entry) => entry && typeof entry === "object" && Object.keys(entry).some((k) => fragmentKeys.has(k)),
    );
    if (!structuredFragments) return JSON.stringify(value, null, 2);
    let result = "";
    for (const entry of value) {
      const fragment = executionTextValue(entry, depth + 1);
      if (!fragment) continue;
      const separator = !result || result.endsWith("\n") || fragment.startsWith("\n") ? "" : "\n";
      result += separator + fragment;
    }
    return result;
  }
  if (typeof value === "object") {
    const streams = ["stdout", "stderr"]
      .map((k) => executionTextValue(value[k], depth + 1))
      .filter((entry) => entry.trim());
    if (streams.length > 0) return streams.join("\n");
    for (const key of ["output", "result", "content", "text", "message"]) {
      if (value[key] != null) return executionTextValue(value[key], depth + 1);
    }
    return JSON.stringify(value, null, 2);
  }
  return String(value);
}

export function normalizeTerminalText(value) {
  const text = String(value ?? "")
    .replace(/\r\n/g, "\n")
    .replace(/\x1b\][^\x07]*(?:\x07|\x1b\\)/g, "")
    .replace(/\x1b\[[0-?]*[ -/]*[@-~]/g, "")
    .replace(/[\x00\x08\x0b\x0c\x0e-\x1f\x7f]/g, "");
  const lines = text.split("\n").map((line) => {
    if (line.includes("\r")) {
      line = line.slice(line.lastIndexOf("\r") + 1);
    }
    return line.trimEnd();
  });
  return lines.join("\n").trim().replace(/\n{3,}/g, "\n\n");
}

export function stripExecutionEnvelope(value) {
  const header = /^(?:Created At:.*|Completed At:.*|Script completed(?: successfully)?(?: in .*)?|Wall time\b.*|Chunk ID:.*|Process exited with code\b.*|Original token count:.*|The command completed successfully\.?|(?:Final |Original |Command )?Output:)$/i;
  const lines = String(value ?? "").split("\n");
  let cursor = 0;
  let matched = false;
  while (cursor < lines.length) {
    const line = lines[cursor].trim();
    if (header.test(line)) {
      matched = true;
      cursor += 1;
    } else if (matched && !line) {
      cursor += 1;
    } else {
      break;
    }
  }
  return matched ? normalizeTerminalText(lines.slice(cursor).join("\n")) : value;
}

export function normalizeExecutionResultText(value) {
  const withoutEnvelope = stripExecutionEnvelope(normalizeTerminalText(executionTextValue(value)));
  return normalizeTerminalText(executionTextValue(withoutEnvelope));
}

export function normalizeExecutionCommandText(value) {
  const source = String(value ?? "").trim();
  if (source.startsWith("{") || source.startsWith('"')) {
    try {
      const parsed = JSON.parse(source);
      if (typeof parsed === "string") return normalizeTerminalText(parsed);
      if (parsed && typeof parsed === "object") {
        const command = parsed.command || parsed.cmd || parsed.shell_command;
        if (typeof command === "string") return normalizeTerminalText(command);
      }
    } catch {
      // Keep source
    }
  }
  return normalizeTerminalText(value);
}

export function structuredCardRenderer(card) {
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

export function finalizeStructuredContentCards(session) {
  mergeInterruptedTurns(session, { adapterPrefix: "zcode" });
  pruneEmptyTurns(session);
  for (const turn of Array.isArray(session?.turns) ? session.turns : []) {
    const parts = Array.isArray(turn?.parts) ? turn.parts : [];
    for (const part of parts) {
      let metadata = {};
      const rawMetadata = part?.metadata_json;
      if (typeof rawMetadata === "string" && rawMetadata.trim()) {
        try {
          const parsed = JSON.parse(rawMetadata);
          if (parsed && typeof parsed === "object" && !Array.isArray(parsed)) {
            metadata = { ...parsed };
          }
        } catch {
          metadata = {};
        }
      }
      const legacyCard = metadata.content_card || metadata.contentCard;
      delete metadata.content_card;
      delete metadata.contentCard;
      let cardType = legacyCard && typeof legacyCard === "object" ? legacyCard.type : null;
      if (typeof cardType !== "string") {
        const kind = part?.content_card?.kind;
        cardType = typeof kind === "string" ? kind.slice(kind.lastIndexOf(".") + 1) : null;
      }
      const isFileChange = (
        part?.kind === "file_change"
        || cardType === "file-change"
        || (legacyCard && typeof legacyCard === "object" && legacyCard.format === "diff")
        || part?.content_card?.renderer === "diff"
      );
      if (isFileChange) {
        part.kind = "file_change";
        cardType = "file-change";
      }
      if (cardType === "result" && typeof part.text === "string") {
        part.text = normalizeExecutionResultText(part.text) || null;
      } else if (cardType === "command") {
        const field = typeof part.command === "string" ? "command" : "text";
        if (typeof part[field] === "string") {
          part[field] = normalizeExecutionCommandText(part[field]) || null;
        }
      }
      if (isFileChange) {
        part.content_card = {
          schema_version: 1,
          kind: "zcode.file-change",
          renderer: "diff",
        };
      } else if (!part.content_card && legacyCard && typeof legacyCard === "object" && typeof legacyCard.type === "string") {
        part.content_card = {
          schema_version: 1,
          kind: `zcode.${legacyCard.type}`,
          renderer: structuredCardRenderer(legacyCard),
        };
      }
      part.metadata_json = Object.keys(metadata).length > 0 ? compactJson(metadata) : null;
    }
    turn.parts = splitFileChangeParts(parts);
  }
  const rawCommands = captureRawCommands(session);
  const normalized = normalizeSessionPayload(session);
  return applyTextBudgets(compactAmbientActions(normalized, { adapterPrefix: "zcode", rawCommands }));
}
