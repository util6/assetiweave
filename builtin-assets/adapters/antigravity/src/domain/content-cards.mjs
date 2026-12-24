import {
  captureRawCommands,
  compactAmbientActions,
  mergeInterruptedTurns,
  normalizeSessionPayload,
} from "../../payload-policy.mjs";
import { pruneEmptyTurns } from "../../protocol-frames/index.mjs";
import { convergePlanChecklistParts } from "./plan-and-question.mjs";

const EDIT_INVOCATION_TOOLS = new Set([
  "edit_file",
  "replace_file_content",
  "multi_replace_file_content",
  "write_to_file",
  "write_file",
  "apply_patch",
]);

export function executionTextValue(value, depth = 0) {
  if (value == null || depth > 6) return "";
  if (typeof value === "string") {
    const source = value.trim();
    if (/^[\[{\"]/.test(source)) {
      try {
        return executionTextValue(JSON.parse(source), depth + 1);
      } catch {
        // A normal terminal line may begin with a bracket; preserve it verbatim.
      }
    }
    return value;
  }
  if (typeof value === "number" || typeof value === "boolean") return String(value);
  if (Array.isArray(value)) {
    const structuredFragments = value.length > 0 && value.every((entry) => (
      entry && typeof entry === "object" && !Array.isArray(entry)
      && ["stdout", "stderr", "output", "result", "content", "text", "message"].some((key) => key in entry)
    ));
    if (!structuredFragments) return JSON.stringify(value, null, 2);
    return value.map((entry) => executionTextValue(entry, depth + 1)).filter(Boolean).reduce(
      (text, fragment) => !text || text.endsWith("\n") || fragment.startsWith("\n")
        ? text + fragment
        : `${text}\n${fragment}`,
      "",
    );
  }
  if (typeof value === "object") {
    const streams = [value.stdout, value.stderr]
      .map((entry) => executionTextValue(entry, depth + 1))
      .filter((entry) => entry.trim());
    if (streams.length) return streams.join("\n");
    for (const key of ["output", "result", "content", "text", "message"]) {
      if (value[key] != null) return executionTextValue(value[key], depth + 1);
    }
    return JSON.stringify(value, null, 2);
  }
  return String(value);
}

export function normalizeTerminalText(value) {
  return String(value ?? "")
    .replace(/\r\n/g, "\n")
    .replace(/\u001B\][^\u0007]*(?:\u0007|\u001B\\)/g, "")
    .replace(/\u001B\[[0-?]*[ -/]*[@-~]/g, "")
    .replace(/[\u0000\u0008\u000B\u000C\u000E-\u001F\u007F]/g, "")
    .split("\n")
    .map((line) => (line.includes("\r") ? line.slice(line.lastIndexOf("\r") + 1) : line).trimEnd())
    .join("\n")
    .trim()
    .replace(/\n{3,}/g, "\n\n");
}

export function stripExecutionEnvelope(value) {
  const lines = String(value ?? "").split("\n");
  const header = /^(?:Created At:.*|Completed At:.*|Script completed(?: successfully)?(?: in .*)?|Script running with cell ID\b.*|Wall time\b.*|Chunk ID:.*|Process exited with code\b.*|Original token count:.*|The command completed successfully\.?|(?:Final |Original |Command )?Output:)$/i;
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
  if (/^[{\"]/.test(source)) {
    try {
      const parsed = JSON.parse(source);
      if (typeof parsed === "string") return normalizeTerminalText(parsed);
      if (parsed && typeof parsed === "object") {
        const command = parsed.command ?? parsed.cmd ?? parsed.shell_command;
        if (typeof command === "string") return normalizeTerminalText(command);
      }
    } catch {
      // Preserve command syntax that only resembles JSON.
    }
  }
  return normalizeTerminalText(value);
}

function structuredCardType(part, legacyCard) {
  if (typeof legacyCard?.type === "string") return legacyCard.type;
  const kind = part?.content_card?.kind;
  return typeof kind === "string" ? kind.slice(kind.lastIndexOf(".") + 1) : null;
}

function parseStructuredMetadata(value) {
  if (!value) return {};
  if (typeof value === "object" && !Array.isArray(value)) return { ...value };
  try {
    const parsed = JSON.parse(value);
    return parsed && typeof parsed === "object" && !Array.isArray(parsed) ? { ...parsed } : {};
  } catch {
    return {};
  }
}

function structuredCardRenderer(card) {
  if (card.type === "code") return "code";
  if (card.type === "command") return "command";
  if (card.type === "result") {
    return ["markdown", "json"].includes(card.format) ? card.format : "terminal_output";
  }
  if (["markdown", "plain", "json"].includes(card.format)) return card.format;
  if (card.type === "answer") return "markdown";
  if (card.type === "skill-content") return "markdown";
  if (card.type === "plan") return "markdown";
  return "plain";
}

function partExecutionId(part) {
  if (typeof part?.source_execution_id === "string" && part.source_execution_id.trim()) {
    return part.source_execution_id.trim();
  }
  const meta = parseStructuredMetadata(part?.metadata_json);
  const legacyCard = meta.content_card ?? meta.contentCard;
  const candidate = meta.source_execution_id ?? legacyCard?.source_execution_id;
  return typeof candidate === "string" && candidate.trim() ? candidate.trim() : null;
}

function isFileChangePart(part) {
  if (!part || typeof part !== "object") return false;
  return part.kind === "file_change"
    || part.content_card?.kind === "antigravity.file-change"
    || part.content_card?.semantic_role === "file-change";
}

function isResultPart(part) {
  if (!part || typeof part !== "object") return false;
  if (part.content_card?.kind === "antigravity.result" || part.content_card?.semantic_role === "result") return true;
  const meta = parseStructuredMetadata(part.metadata_json);
  const legacyCard = meta.content_card ?? meta.contentCard;
  return legacyCard?.type === "result";
}

function isEditInvocationPart(part) {
  if (!part || typeof part !== "object" || part.kind !== "tool" || isFileChangePart(part) || isResultPart(part)) {
    return false;
  }
  const meta = parseStructuredMetadata(part.metadata_json);
  const legacyCard = meta.content_card ?? meta.contentCard;
  const toolName = String(meta.tool_name ?? meta.name ?? legacyCard?.tool_name ?? "").trim().toLowerCase();
  if (EDIT_INVOCATION_TOOLS.has(toolName)) return true;
  const text = String(part.text ?? "").trimStart();
  const match = text.match(/^Tool:\s*([^\s\n]+)/i);
  return Boolean(match && EDIT_INVOCATION_TOOLS.has(match[1].toLowerCase()));
}

function deduplicateEditPartsWithFileChange(turn) {
  if (!Array.isArray(turn?.parts) || turn.parts.length === 0) return;
  const fileChangeExecIds = new Set();
  for (const part of turn.parts) {
    const execId = partExecutionId(part);
    if (execId && isFileChangePart(part)) {
      fileChangeExecIds.add(execId);
    }
  }
  if (fileChangeExecIds.size === 0) return;

  turn.parts = turn.parts.filter((part) => {
    const execId = partExecutionId(part);
    return !(execId && fileChangeExecIds.has(execId) && isEditInvocationPart(part));
  });
}

export function finalizeStructuredContentCards(session) {
  mergeInterruptedTurns(session, { adapterPrefix: "antigravity" });
  pruneEmptyTurns(session);
  for (const turn of Array.isArray(session?.turns) ? session.turns : []) {
    deduplicateEditPartsWithFileChange(turn);
    for (const part of Array.isArray(turn?.parts) ? turn.parts : []) {
      const metadataValue = parseStructuredMetadata(part.metadata_json);
      const legacyCard = metadataValue.content_card ?? metadataValue.contentCard;
      const cardType = structuredCardType(part, legacyCard);
      if (cardType === "result" && typeof part.text === "string") {
        part.text = normalizeExecutionResultText(part.text) || null;
      } else if (cardType === "command") {
        const field = typeof part.command === "string" ? "command" : typeof part.text === "string" ? "text" : null;
        if (field) part[field] = normalizeExecutionCommandText(part[field]) || null;
      }
      if (!part.content_card && legacyCard && typeof legacyCard === "object" && typeof legacyCard.type === "string") {
        part.content_card = {
          schema_version: 1,
          kind: `antigravity.${legacyCard.type}`,
          renderer: structuredCardRenderer(legacyCard),
        };
      }
      delete metadataValue.content_card;
      delete metadataValue.contentCard;
      part.metadata_json = Object.keys(metadataValue).length > 0 ? JSON.stringify(metadataValue) : null;
    }
  }
  convergePlanChecklistParts(session);
  const rawCommands = captureRawCommands(session);
  const normalized = normalizeSessionPayload(session);
  return compactAmbientActions(normalized, { adapterPrefix: "antigravity", rawCommands });
}
