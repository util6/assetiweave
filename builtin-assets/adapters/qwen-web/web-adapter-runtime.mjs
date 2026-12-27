import { existsSync, readFileSync } from "node:fs";
import path from "node:path";
import {
  appendPolicyFingerprint,
  applyTextBudgets,
  extractSessionSkillMentions,
} from "./payload-policy.mjs";
import { splitFileChangeParts } from "./payload-policy/diff-and-meta.mjs";
import {
  findRawSessionInJsonFile,
  forEachRawSession,
  forEachRawSessionInJsonFile,
} from "./web-session-stream.mjs";

export { findRawSessionInJsonFile, forEachRawSessionInJsonFile };
export const CONTENT_CARD_SCHEMA = "web-content-cards-v8";

function emit(value) {
  process.stdout.write(`${JSON.stringify(value)}\n`);
}

function emitProgress(progress = {}) {
  emit({
    type: "progress",
    progress: {
      stage: progress.stage || "reading",
      operation: progress.operation || "scanning",
      worker: progress.worker || process.env.ASSETIWEAVE_WORKER_ID || undefined,
      path: progress.path,
      current: progress.current,
      total: progress.total,
    },
  });
}

export function resolveSessionsPath(location) {
  const candidates = [
    path.join(location, "sessions.json"),
    path.join(location, "normalized", "sessions.json"),
    path.join(location, "output", "normalized", "sessions.json"),
  ];
  if (/[\\/]normalized$/i.test(location) && !/[\\/]output[\\/]normalized$/i.test(location)) {
    candidates.push(path.join(path.dirname(location), "output", "normalized", "sessions.json"));
  }
  if (/[\\/]output[\\/]normalized$/i.test(location)) {
    candidates.push(path.join(path.dirname(path.dirname(location)), "normalized", "sessions.json"));
  }
  for (const candidate of candidates) {
    if (existsSync(candidate)) {
      return candidate;
    }
  }
  return candidates[0];
}

function executionTextValue(value, depth = 0) {
  if (value == null || depth > 6) return "";
  if (typeof value === "string") {
    const source = value.trim();
    if (/^[\[{\"]/.test(source)) {
      try {
        return executionTextValue(JSON.parse(source), depth + 1);
      } catch {}
    }
    return value;
  }
  if (typeof value === "number" || typeof value === "boolean") return String(value);
  if (Array.isArray(value)) {
    const structured = value.length > 0 && value.every((entry) => (
      entry && typeof entry === "object" && !Array.isArray(entry)
      && ["stdout", "stderr", "output", "result", "content", "text", "message"].some((key) => key in entry)
    ));
    if (!structured) return JSON.stringify(value, null, 2);
    return value.map((entry) => executionTextValue(entry, depth + 1)).filter(Boolean).reduce(
      (acc, fragment) => (!acc || acc.endsWith("\n") || fragment.startsWith("\n") ? acc + fragment : `${acc}\n${fragment}`),
      "",
    );
  }
  if (typeof value === "object") {
    const streams = [value.stdout, value.stderr].map((entry) => executionTextValue(entry, depth + 1)).filter((e) => e.trim());
    if (streams.length) return streams.join("\n");
    for (const key of ["output", "result", "content", "text", "message"]) {
      if (value[key] != null) return executionTextValue(value[key], depth + 1);
    }
    return JSON.stringify(value, null, 2);
  }
  return String(value);
}

function normalizeTerminalText(value) {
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

function stripExecutionEnvelope(value) {
  const lines = String(value ?? "").split("\n");
  const header = /^(?:Created At:.*|Completed At:.*|Script completed(?: successfully)?(?: in .*)?|Wall time\b.*|Chunk ID:.*|Process exited with code\b.*|Original token count:.*|The command completed successfully\.?|(?:Final |Original |Command )?Output:)$/i;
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

function normalizeExecutionResultText(value) {
  return normalizeTerminalText(executionTextValue(stripExecutionEnvelope(normalizeTerminalText(executionTextValue(value)))));
}

function normalizeExecutionCommandText(value) {
  const source = String(value ?? "").trim();
  if (/^[{\"]/.test(source)) {
    try {
      const parsed = JSON.parse(source);
      if (typeof parsed === "string") return normalizeTerminalText(parsed);
      if (parsed && typeof parsed === "object") {
        const command = parsed.command ?? parsed.cmd ?? parsed.shell_command;
        if (typeof command === "string") return normalizeTerminalText(command);
      }
    } catch {}
  }
  return normalizeTerminalText(value);
}

function metadataObject(value) {
  if (!value || typeof value !== "string" || !value.trim()) return {};
  try {
    const parsed = JSON.parse(value);
    return parsed && typeof parsed === "object" && !Array.isArray(parsed) ? parsed : {};
  } catch {
    return {};
  }
}

function trimmed(value) {
  return typeof value === "string" ? value.trim() : "";
}

function compactObject(value) {
  return Object.fromEntries(
    Object.entries(value).filter(([, entry]) => entry !== null && entry !== undefined && entry !== ""),
  );
}

function inferContentCard(part) {
  const kind = trimmed(part.kind || "text");
  const role = trimmed(part.role || "assistant");
  const language = trimmed(part.language);
  if (kind === "code_block") return compactObject({ type: "code", language });
  if (kind === "command") return { type: "command" };
  if (kind === "file_change") return { type: "file-change", format: "diff" };
  if (kind === "tool" || kind === "subagent") return { type: "result", format: "markdown" };
  if (kind === "metadata") return { type: "tool", format: "markdown" };
  if (role === "tool") return { type: "result", format: "markdown" };
  if (role === "assistant") return { type: "answer", format: "markdown" };
  return null;
}

function structuredCardRenderer(card) {
  if (card.type === "file-change") return "diff";
  if (card.type === "code") return "code";
  if (card.type === "command") return "command";
  if (card.type === "result") return ["markdown", "json"].includes(card.format) ? card.format : "terminal_output";
  if (["markdown", "plain", "json"].includes(card.format)) return card.format;
  if (card.type === "answer") return "markdown";
  return "plain";
}

function ensurePartContentCard(part, adapterId) {
  if (!part || typeof part !== "object") return;
  const metadata = metadataObject(part.metadata_json);
  const legacyCard = metadata.content_card || metadata.contentCard;
  const contentCard = legacyCard && typeof legacyCard === "object" && typeof legacyCard.type === "string"
    ? legacyCard
    : inferContentCard(part);
  const isFileChange = trimmed(part.kind) === "file_change"
    || contentCard?.type === "file-change"
    || contentCard?.format === "diff"
    || part.content_card?.renderer === "diff";
  const resolved = isFileChange ? { ...contentCard, type: "file-change", format: "diff" } : contentCard;
  if (isFileChange) part.kind = "file_change";
  if (resolved?.type === "result" && typeof part.text === "string") {
    part.text = normalizeExecutionResultText(part.text) || null;
  }
  if (resolved?.type === "command") {
    const field = typeof part.command === "string" ? "command" : typeof part.text === "string" ? "text" : null;
    if (field) part[field] = normalizeExecutionCommandText(part[field]) || null;
  }
  if (resolved && (isFileChange || !part.content_card)) {
    part.content_card = {
      schema_version: 1,
      kind: `${adapterId}.${resolved.type}`,
      renderer: structuredCardRenderer(resolved),
    };
  }
  delete metadata.content_card;
  delete metadata.contentCard;
  delete metadata.shell_execution_projection;
  part.metadata_json = Object.keys(metadata).length > 0 ? JSON.stringify(metadata) : null;
}

function baseSessionVersionToken(session, rawFingerprint) {
  return [CONTENT_CARD_SCHEMA, session.external_id || "", session.updated_at || "", rawFingerprint || ""].join(":");
}

export function normalizeWebSession(session, adapterId) {
  if (!session || typeof session !== "object") return null;
  const rawFingerprint = typeof session.source_fingerprint === "string" ? session.source_fingerprint : "";
  const turns = Array.isArray(session.turns) ? session.turns : [];
  const visibleTurns = turns
    .filter((turn) => Array.isArray(turn && turn.parts) && turn.parts.length > 0)
    .map((turn, index) => ({ ...turn, turn_index: index }));
  if (visibleTurns.length === 0) return null;
  session.turns = visibleTurns;
  for (const turn of visibleTurns) {
    const parts = Array.isArray(turn.parts) ? turn.parts : [];
    for (const part of parts) ensurePartContentCard(part, adapterId);
    turn.parts = splitFileChangeParts(parts);
  }
  extractSessionSkillMentions(session);
  applyTextBudgets(session);
  session.source_fingerprint = appendPolicyFingerprint(baseSessionVersionToken(session, rawFingerprint));
  return session;
}

export function runWebAdapter({ adapterId, projectCommandParts, shellProjectorVersion }) {
  let request = {};
  try {
    const input = readFileSync(0, "utf8").trim();
    request = input ? JSON.parse(input) : {};
  } catch (error) {
    emit({ type: "error", message: `failed to read adapter request: ${error.message}` });
    return;
  }

  if (request.method === "probe") {
    emit({ type: "complete", item: { ok: true } });
    return;
  }

  if (request.method === "project_command_parts") {
    try {
      const projections = projectCommandParts(request.params && (request.params.parts ?? request.params.command_parts));
      for (const projection of projections) emit({ type: "item", item: { kind: "command_projection", ...projection } });
      emit({ type: "complete", item: { projection_count: projections.length, projector_version: shellProjectorVersion } });
    } catch (error) {
      emit({ type: "error", message: error.message });
      emit({ type: "complete", item: {} });
    }
    return;
  }

  const location = request.source && request.source.location ? request.source.location : ".";
  const sessionsPath = resolveSessionsPath(location);
  if (!existsSync(sessionsPath)) {
    emit({ type: "error", message: `failed to read normalized sessions: ${sessionsPath}: file not found` });
    return;
  }

  if (request.method === "list_sessions") {
    emitProgress({ stage: "reading", operation: "list_sessions" });
    let count = 0;
    try {
      forEachRawSession(sessionsPath, (raw) => {
        const session = normalizeWebSession(raw, adapterId);
        if (!session) return;
        count += 1;
        if (count === 1 || count % 10 === 0) {
          emitProgress({ stage: "reading", operation: "list_sessions", current: count, path: session.external_id });
        }
        emit({
          type: "item",
          item: {
            kind: "session_descriptor",
            external_id: session.external_id,
            updated_at: session.updated_at || null,
            source_locator: session.source_locator || null,
            version_token: session.source_fingerprint,
          },
        });
      });
    } catch (error) {
      emit({ type: "error", message: `failed to read normalized sessions: ${sessionsPath}: ${error.message}` });
      return;
    }
    emit({ type: "complete", item: { session_count: count, snapshot_complete: true } });
    return;
  }

  if (request.method !== "read_session") {
    emit({ type: "error", message: `unsupported adapter method: ${request.method}` });
    return;
  }

  const requestedSessionID = request.params && request.params.session_id;
  emitProgress({ stage: "reading", operation: "read_session" });
  let emitted = 0;
  try {
    if (requestedSessionID) {
      const raw = findRawSessionInJsonFile(sessionsPath, requestedSessionID);
      const session = raw ? normalizeWebSession(raw, adapterId) : null;
      if (session) {
        emitted = 1;
        emitProgress({ stage: "reading", operation: "read_session", current: 1, total: 1, path: session.external_id });
        emit({ type: "item", item: { kind: "session", session } });
      }
    } else {
      forEachRawSession(sessionsPath, (raw) => {
        const session = normalizeWebSession(raw, adapterId);
        if (!session) return;
        emitted += 1;
        emitProgress({ stage: "reading", operation: "read_session", current: emitted, path: session.external_id });
        emit({ type: "item", item: { kind: "session", session } });
      });
    }
  } catch (error) {
    emit({ type: "error", message: `failed to read normalized sessions: ${sessionsPath}: ${error.message}` });
    return;
  }
  emit({ type: "complete", item: { session_count: emitted } });
}
