#!/usr/bin/env node
/**
 * ZCode 会话解析适配器 (ZCode Conversation Adapter).
 *
 * 负责读取、解析及转换 ZCode 本地 SQLite 数据库与 JSON 会话记录为 AssetIWeave 标准会话和内容卡片。
 */
import { createHash } from "node:crypto";
import { existsSync, readFileSync, statSync } from "node:fs";
import { homedir } from "node:os";
import path from "node:path";
import { spawnSync } from "node:child_process";
import shellProjector from "./shell-projector.cjs";
const { projectCommandParts, SHELL_PROJECTOR_VERSION } = shellProjector;

let DatabaseSync = null;
try {
  const sqliteModule = await import("node:sqlite");
  DatabaseSync = sqliteModule.DatabaseSync ?? null;
} catch {}

const INTERNAL_EXECUTION_SEGMENTS = [
  "agent-executions",
  "agent-runs",
  "agent-runtimes",
  "smoke_workspace",
  ".system_generated",
  "test-scratch",
];

function isInternalExecutionPath(targetPath) {
  if (!targetPath || typeof targetPath !== "string") return false;
  const norm = targetPath.replace(/\\/g, "/").toLowerCase();
  const padded = `${norm}/`;
  return INTERNAL_EXECUTION_SEGMENTS.some((seg) => padded.includes(`/${seg}/`));
}

const SQLITE_MAX_BUFFER_BYTES = 64 * 1024 * 1024;
const CONTENT_CARD_SCHEMA_VERSION = "zcode-content-cards-v7";

function sanitizeSessionShortTitle(text, maxLength = 36) {
  if (!text) return null;
  let cleaned = String(text).trim();
  cleaned = cleaned.replace(/<USER_REQUEST>([\s\S]*?)<\/USER_REQUEST>/i, "$1");
  cleaned = cleaned.replace(/<\/?(?:USER_REQUEST|ADDITIONAL_METADATA|system_information|context|prompt)[^>]*>/gi, " ");
  cleaned = cleaned.replace(/^#+\s+/gm, "");
  cleaned = cleaned.replace(/```[\s\S]*?```/g, " ");
  cleaned = cleaned.replace(/`([^`]+)`/g, "$1");
  cleaned = cleaned.replace(/^\s*[-*+]\s+/gm, "");
  const firstLine = cleaned.split(/\r?\n/).map((line) => line.trim()).find((line) => Boolean(line) && !line.startsWith("<!--")) ?? "";
  if (!firstLine) return null;
  if (firstLine.length <= maxLength) return firstLine;
  return `${firstLine.slice(0, maxLength - 3).trim()}...`;
}

const IGNORED_PART_TYPES = new Set([
  "compaction",
  "reasoning",
  "retry",
  "snapshot",
  "step-finish",
  "step-start",
]);

process.stdout.on("error", (err) => {
  if (err.code === "EPIPE") process.exit(0);
});

function emit(payload) {
  process.stdout.write(`${JSON.stringify(payload)}\n`);
}

function fail(error) {
  emit({
    type: "error",
    error: {
      message: error instanceof Error ? error.message : String(error),
      kind: error?.name || "Error",
    },
  });
}

function emitProgress(progress = {}) {
  emit({
    type: "progress",
    progress: {
      stage: progress.stage ?? "reading",
      operation: progress.operation ?? "scanning",
      worker: progress.worker ?? process.env.ASSETIWEAVE_WORKER_ID ?? undefined,
      path: progress.path,
      current: progress.current,
      total: progress.total,
    },
  });
}

function compactJson(value) {
  return JSON.stringify(value);
}

function expandPath(value) {
  if (!value) return value;
  if (value === "~") return homedir();
  if (value.startsWith("~/")) return path.join(homedir(), value.slice(2));
  return value;
}

function quoteIdent(name) {
  return `"${String(name).replaceAll("\"", "\"\"")}"`;
}

function sqlString(value) {
  return `'${String(value).replaceAll("'", "''")}'`;
}

function sleepSync(ms) {
  try {
    Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, ms);
  } catch {
    const end = Date.now() + ms;
    while (Date.now() < end) {}
  }
}

function sqliteJson(dbPath, sql, maxRetries = 3) {
  const resolved = path.resolve(expandPath(dbPath));
  let lastError = null;

  if (DatabaseSync) {
    for (let attempt = 0; attempt < maxRetries; attempt++) {
      let db = null;
      try {
        db = new DatabaseSync(resolved, { readOnly: true });
        try {
          db.exec("PRAGMA busy_timeout = 10000;");
        } catch {}
        return db.prepare(sql).all();
      } catch (err) {
        const errMsg = err instanceof Error ? err.message : String(err);
        lastError = new Error(errMsg);
        if (errMsg.includes("database is locked") || errMsg.includes("busy")) {
          sleepSync(200 * (attempt + 1));
          continue;
        }
        throw lastError;
      } finally {
        if (db) {
          try { db.close(); } catch {}
        }
      }
    }
    throw lastError;
  }

  const uri = `file:${resolved}?mode=ro`;

  for (let attempt = 0; attempt < maxRetries; attempt++) {
    let result = spawnSync("sqlite3", ["-json", "-cmd", ".timeout 10000", uri, sql], {
      encoding: "utf8",
      maxBuffer: SQLITE_MAX_BUFFER_BYTES,
    });

    if (result.status !== 0 && result.stderr && (result.stderr.includes("unable to open database") || result.stderr.includes("URI"))) {
      result = spawnSync("sqlite3", ["-json", "-cmd", ".timeout 10000", resolved, sql], {
        encoding: "utf8",
        maxBuffer: SQLITE_MAX_BUFFER_BYTES,
      });
    }

    if (!result.error && result.status === 0) {
      const text = result.stdout.trim();
      return text ? JSON.parse(text) : [];
    }

    const errMsg = (result.error ? result.error.message : result.stderr || `sqlite3 exited with ${result.status}`).trim();
    lastError = new Error(errMsg);

    if (errMsg.includes("database is locked") || errMsg.includes("busy")) {
      sleepSync(200 * (attempt + 1));
      continue;
    }
    break;
  }

  throw lastError;
}

function parseJson(text) {
  if (typeof text !== "string") return {};
  try {
    const value = JSON.parse(text);
    return value && typeof value === "object" && !Array.isArray(value) ? value : {};
  } catch {
    return {};
  }
}

function compactObject(value) {
  if (!value || typeof value !== "object") return {};
  return Object.fromEntries(
    Object.entries(value).filter(([, entry]) => entry !== null && entry !== undefined && entry !== ""),
  );
}

function contentCardMetadata(contentCard, extra = {}) {
  const metadata = { ...(extra && typeof extra === "object" ? extra : {}) };
  metadata.content_card = compactObject(contentCard);
  return compactJson(metadata);
}

function smallMetadata(data) {
  if (!data || typeof data !== "object") return {};
  return compactObject({
    source_type: data.type,
    tool: data.tool || data.tool_name || data.toolName,
    title: data.title,
  });
}

function sourceDatabase(location) {
  const expanded = expandPath(location);
  if (!expanded) return expanded;
  const resolved = path.resolve(expanded);
  if (existsSync(resolved) && statSync(resolved).isDirectory()) {
    for (const candidate of [
      path.join(resolved, "db", "db.sqlite"),
      path.join(resolved, "cli", "db", "db.sqlite"),
      path.join(resolved, "db.sqlite"),
      path.join(resolved, "zcode.db"),
    ]) {
      if (existsSync(candidate) && statSync(candidate).isFile()) {
        return candidate;
      }
    }
  }
  return resolved;
}

const tableColumnsCache = new Map();

function tableColumns(dbPath, table) {
  const key = `${dbPath}\0${table}`;
  const cached = tableColumnsCache.get(key);
  if (cached) return cached;
  const rows = sqliteJson(dbPath, `PRAGMA table_info(${quoteIdent(table)})`);
  const cols = new Set(rows.map((row) => String(row.name)));
  tableColumnsCache.set(key, cols);
  return cols;
}

function validateSchema(dbPath) {
  if (!existsSync(dbPath) || !statSync(dbPath).isFile()) {
    throw new Error(`ZCode SQLite database not found: ${dbPath}`);
  }
  const required = {
    session: ["id", "title", "time_updated"],
    message: ["id", "session_id", "time_created", "data"],
    part: ["id", "message_id", "session_id", "time_created", "data"],
  };
  for (const [table, columns] of Object.entries(required)) {
    const existing = tableColumns(dbPath, table);
    const missing = columns.filter((col) => !existing.has(col));
    if (missing.length > 0) {
      throw new Error(`ZCode table ${table} is missing required columns: ${missing.sort().join(", ")}`);
    }
  }
}

function sessionVersionToken(row) {
  const hash = createHash("sha256");
  hash.update(CONTENT_CARD_SCHEMA_VERSION);
  hash.update("\0");
  for (const key of ["id", "time_updated", "message_marker", "part_marker"]) {
    hash.update(String(row[key] ?? ""));
    hash.update("\0");
  }
  return hash.digest("hex");
}

function timestamp(value) {
  if (value == null || typeof value === "boolean") return null;
  if (typeof value === "number") return String(Math.floor(value));
  const text = String(value).trim();
  return text || null;
}

function messageTimestamp(row, data) {
  const direct = timestamp(row.time_created);
  if (direct) return direct;
  const timeValue = data?.time;
  if (timeValue && typeof timeValue === "object") {
    return timestamp(timeValue.created);
  }
  return timestamp(timeValue);
}

function collectStrings(value, output) {
  if (typeof value === "string") {
    if (value.trim()) output.push(value);
    return;
  }
  if (Array.isArray(value)) {
    for (const item of value) collectStrings(item, output);
    return;
  }
  if (!value || typeof value !== "object") return;
  if (value.ignored === true || value.synthetic === true || value.isSynthetic === true || value.isMeta === true) {
    return;
  }
  if (IGNORED_PART_TYPES.has(value.type)) return;
  for (const key of [
    "text",
    "content",
    "output",
    "result",
    "summary",
    "stdout",
    "stderr",
    "preview",
    "message",
    "title",
    "patch",
    "diff",
    "error",
  ]) {
    if (key in value) collectStrings(value[key], output);
  }
}

function toolText(data) {
  const values = [];
  for (const key of ["output", "result", "content", "error"]) {
    if (key in data) collectStrings(data[key], values);
  }
  const state = data?.state;
  if (state && typeof state === "object") {
    for (const key of ["output", "error", "message"]) {
      if (key in state) collectStrings(state[key], values);
    }
  }
  if (values.length === 0) {
    for (const source of [data, state && typeof state === "object" ? state : {}]) {
      for (const key of ["summary", "message", "title"]) {
        if (key in source) collectStrings(source[key], values);
      }
    }
  }
  const unique = [...new Set(values)];
  const text = unique.join("\n").trim();
  return text || null;
}

function nestedString(value, names, depth = 0) {
  if (depth > 8 || !value || typeof value !== "object") return null;
  for (const name of names) {
    const candidate = value[name];
    if (typeof candidate === "string" && candidate.trim()) return candidate;
  }
  for (const key of [
    "state",
    "input",
    "tool_input",
    "toolInput",
    "action",
    "request",
    "params",
    "parameters",
  ]) {
    const candidate = nestedString(value[key], names, depth + 1);
    if (candidate) return candidate;
  }
  for (const key of ["arguments", "args"]) {
    let child = value[key];
    if (typeof child === "string" && (child.trimStart().startsWith("{") || child.trimStart().startsWith("["))) {
      try {
        child = JSON.parse(child);
      } catch {
        continue;
      }
    }
    const candidate = nestedString(child, names, depth + 1);
    if (candidate) return candidate;
  }
  return null;
}

function nestedInt(value, names, depth = 0) {
  if (depth > 8 || !value || typeof value !== "object") return null;
  for (const name of names) {
    const candidate = value[name];
    if (Number.isInteger(candidate) && typeof candidate !== "boolean") return candidate;
  }
  for (const key of ["state", "input", "result", "metadata"]) {
    const candidate = nestedInt(value[key], names, depth + 1);
    if (candidate !== null) return candidate;
  }
  return null;
}

function normalizedPart({
  role,
  kind,
  text = null,
  language = null,
  command = null,
  cwd = null,
  status = null,
  exit_code = null,
  command_label = null,
  source_execution_id = null,
  metadata_json = null,
}) {
  return {
    role,
    kind,
    text,
    language,
    command,
    cwd,
    status,
    exit_code,
    command_label,
    source_execution_id,
    metadata_json,
  };
}


function normalizeAssistantPart(data, sourceExecutionId = null) {
  const kind = String(data?.type || "text");
  if (IGNORED_PART_TYPES.has(kind)) return [];
  if (kind === "text") {
    const text = data?.text;
    if (typeof text !== "string" || !text.trim()) return [];
    return [
      normalizedPart({
        role: "assistant",
        kind: "text",
        text: text.trim(),
        metadata_json: contentCardMetadata({ type: "answer", format: "markdown" }),
      }),
    ];
  }
  if (kind === "tool" || kind === "tool-call" || kind === "tool-result") {
    const command = nestedString(data, ["command", "cmd", "shell_command"]);
    const text = toolText(data);
    const cwd = nestedString(data, ["cwd", "workdir", "working_directory", "workingDirectory"]);
    const status = nestedString(data, ["status"]);
    const exitCode = nestedInt(data, ["exit_code", "exitCode", "code"]);
    const rawLabel = nestedString(data, ["title", "label", "tool", "tool_name", "toolName"]);
    const commandLabel = rawLabel?.trim() || null;
    const parts = [];
    if (command) {
      parts.push(
        normalizedPart({
          role: "tool",
          kind: "command",
          command,
          cwd,
          command_label: commandLabel,
          source_execution_id: sourceExecutionId,
          metadata_json: contentCardMetadata(
            { type: "command", cwd, command_label: commandLabel },
            smallMetadata(data),
          ),
        }),
      );
      if (text) {
        parts.push(
          normalizedPart({
            role: "tool",
            kind: "tool",
            text,
            status,
            exit_code: exitCode,
            command_label: commandLabel,
            source_execution_id: sourceExecutionId,
            metadata_json: contentCardMetadata(
              {
                type: "result",
                format: "plain",
                status,
                exit_code: exitCode,
                command_label: commandLabel,
              },
              smallMetadata(data),
            ),
          }),
        );
      }
      return parts;
    }
    if (text) {
      return [
        normalizedPart({
          role: "tool",
          kind: "tool",
          text,
          status,
          exit_code: exitCode,
          command_label: commandLabel,
          source_execution_id: sourceExecutionId,
          metadata_json: contentCardMetadata(
            {
              type: "result",
              format: "plain",
              status,
              exit_code: exitCode,
              command_label: commandLabel,
            },
            smallMetadata(data),
          ),
        }),
      ];
    }
    return [
      normalizedPart({
        role: "tool",
        kind: "tool",
        text: String(data?.tool || data?.tool_name || data?.type || "tool"),
        command_label: commandLabel,
        metadata_json: contentCardMetadata(
          { type: "tool", format: "plain", command_label: commandLabel },
          smallMetadata(data),
        ),
      }),
    ];
  }
  if (kind === "file" || kind === "patch") {
    const textFields = kind === "patch"
      ? ["patch", "diff", "text", "summary", "path", "filename", "name", "url"]
      : ["path", "filename", "name", "text", "summary", "url"];
    const text = nestedString(data, textFields);
    return [
      normalizedPart({
        role: "assistant",
        kind: "file_change",
        text,
        metadata_json: contentCardMetadata(
          { type: "file-change", format: "diff" },
          smallMetadata(data),
        ),
      }),
    ];
  }
  const textValues = [];
  collectStrings(data, textValues);
  const text = textValues.join("\n").trim();
  return text
    ? [
        normalizedPart({
          role: "assistant",
          kind: "text",
          text,
          metadata_json: contentCardMetadata({ type: "answer", format: "markdown" }),
        }),
      ]
    : [];
}

function loadPartsByMessage(dbPath, sessionId) {
  const grouped = new Map();
  const sql = `
    SELECT id, message_id, data
    FROM part
    WHERE session_id = ${sqlString(sessionId)}
    ORDER BY time_created ASC, id ASC
  `;
  for (const row of sqliteJson(dbPath, sql)) {
    const msgId = String(row.message_id);
    const list = grouped.get(msgId) ?? [];
    const data = parseJson(row.data);
    const sourceExecutionId = nestedString(data, [
      "source_execution_id",
      "sourceExecutionId",
      "call_id",
      "callId",
      "callID",
      "execution_id",
      "executionId",
    ]) || (nestedString(data, ["command", "cmd", "shell_command"]) ? String(row.id) : null);
    list.push({ data, sourceExecutionId });
    grouped.set(msgId, list);
  }
  return grouped;
}

function userText(parts) {
  const texts = parts
    .map((part) => part.data)
    .filter((part) => part.type === "text" && typeof part.text === "string" && part.text.trim())
    .map((part) => String(part.text).trim());
  return texts.join("\n\n");
}

function loadTurns(dbPath, sessionId) {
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
      current = {
        external_id: messageId,
        turn_index: turns.length,
        user_text: prompt,
        title: null,
        started_at: createdAt,
        ended_at: null,
        model: null,
        parts: [],
      };
    } else if (current !== null) {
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

function removePersistedShellProjection(part) {
  if (!part || typeof part !== "object") return part;
  const metadata = parseJson(part.metadata_json);
  if (!("shell_execution_projection" in metadata)) return part;
  delete metadata.shell_execution_projection;
  part.metadata_json = Object.keys(metadata).length > 0 ? compactJson(metadata) : null;
  return part;
}

function displayTurns(turns) {
  const visible = turns.filter((turn) => Array.isArray(turn.parts) && turn.parts.length > 0);
  return visible.map((turn, index) => ({
    ...turn,
    turn_index: index,
  }));
}

function sessionRows(dbPath, sessionId, maxSessions) {
  const columns = tableColumns(dbPath, "session");
  const projectExpression = columns.has("path") && columns.has("directory")
    ? "COALESCE(NULLIF(path, ''), NULLIF(directory, ''))"
    : columns.has("path")
      ? "path"
      : columns.has("directory")
        ? "directory"
        : "NULL";
  const filters = [];
  if (sessionId) {
    filters.push(`id = ${sqlString(sessionId)}`);
  }
  if (projectExpression !== "NULL") {
    const normalizedExpr = `LOWER(REPLACE(COALESCE(${projectExpression}, ''), '\\', '/')) || '/'`;
    const segmentClauses = INTERNAL_EXECUTION_SEGMENTS.map(
      (seg) => `${normalizedExpr} LIKE '%/${seg}/%'`,
    );
    filters.push(`NOT (${segmentClauses.join(" OR ")})`);
  }
  let query = `
    SELECT id, title, ${projectExpression} AS project_path, time_updated,
           COALESCE((SELECT MAX(CAST(time_created AS TEXT) || ':' || id)
                     FROM message WHERE session_id = session.id), '') AS message_marker,
           COALESCE((SELECT MAX(CAST(time_created AS TEXT) || ':' || id)
                     FROM part WHERE session_id = session.id), '') AS part_marker
    FROM session
  `;
  if (filters.length > 0) {
    query += ` WHERE ${filters.join(" AND ")}`;
  }
  query += ` ORDER BY time_updated DESC, id DESC LIMIT ${maxSessions}`;
  return sqliteJson(dbPath, query).filter((row) => !isInternalExecutionPath(row.project_path));
}

function configuredLimit(config) {
  if (!config || typeof config !== "object") return 500;
  const value = config.max_sessions ?? 500;
  if (!Number.isInteger(value) || typeof value === "boolean") {
    throw new Error("source.config.max_sessions must be an integer");
  }
  return Math.min(Math.max(value, 1), 5000);
}

function executionTextValue(value, depth = 0) {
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

function normalizeTerminalText(value) {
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

function stripExecutionEnvelope(value) {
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

function normalizeExecutionResultText(value) {
  const withoutEnvelope = stripExecutionEnvelope(normalizeTerminalText(executionTextValue(value)));
  return normalizeTerminalText(executionTextValue(withoutEnvelope));
}

function normalizeExecutionCommandText(value) {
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

function decodeDiffPath(value) {
  let candidate = String(value ?? "").split("\t", 1)[0].trim();
  if (!candidate) return null;
  if (candidate.startsWith('"') && candidate.endsWith('"')) {
    try {
      const decoded = JSON.parse(candidate);
      if (typeof decoded === "string") candidate = decoded;
    } catch {
      candidate = candidate.slice(1, -1);
    }
  }
  return candidate.replace(/^[ab]\//, "") || null;
}

function diffFilePath(value) {
  const lines = String(value ?? "").split("\n");
  const renamed = lines.find((line) => line.startsWith("rename to "))?.slice("rename to ".length);
  const newPath = lines.find((line) => line.startsWith("+++ "))?.slice(4);
  const oldPath = lines.find((line) => line.startsWith("--- "))?.slice(4);
  for (const candidate of [renamed, newPath, oldPath]) {
    const decoded = decodeDiffPath(candidate);
    if (decoded && decoded !== "/dev/null") return decoded;
  }
  const gitHeader = lines.find((line) => line.startsWith("diff --git "));
  const match = gitHeader?.match(/^diff --git a\/(\S+) b\/(\S+)$/);
  return decodeDiffPath(match?.[2]);
}

function isUnifiedFileHeaderPair(oldLine, newLine) {
  if (!oldLine?.startsWith("--- ") || !newLine?.startsWith("+++ ")) return false;
  const oldPath = oldLine.slice(4).split("\t", 1)[0].trim();
  const newPath = newLine.slice(4).split("\t", 1)[0].trim();
  if (oldPath === "/dev/null" || newPath === "/dev/null") return true;
  const decodedOld = decodeDiffPath(oldPath);
  const decodedNew = decodeDiffPath(newPath);
  return decodedOld === decodedNew || (oldPath.startsWith("a/") && newPath.startsWith("b/"));
}

function splitUnifiedDiffFiles(value) {
  const text = String(value ?? "").trimEnd();
  if (!text) return [];
  const lines = text.split("\n");
  let starts = lines.flatMap((line, index) => line.startsWith("diff --git ") ? [index] : []);
  if (starts.length < 2) {
    starts = lines.flatMap((line, index) => (
      index < lines.length - 1 && isUnifiedFileHeaderPair(line, lines[index + 1]) ? [index] : []
    ));
  }
  if (starts.length < 2) return [[diffFilePath(text), text]];
  if (starts[0] > 0) starts[0] = 0;

  const files = [];
  for (let index = 0; index < starts.length; index += 1) {
    const start = starts[index];
    const end = index + 1 < starts.length ? starts[index + 1] : lines.length;
    const diffText = lines.slice(start, end).join("\n").trimEnd();
    files.push([diffFilePath(diffText), diffText]);
  }
  return files;
}

function splitFileChangeParts(parts) {
  const expanded = [];
  for (const part of parts) {
    if (part?.kind !== "file_change" || typeof part.text !== "string") {
      expanded.push(part);
      continue;
    }
    const files = splitUnifiedDiffFiles(part.text);
    if (files.length < 2) {
      expanded.push(part);
      continue;
    }
    let metadata = {};
    if (typeof part.metadata_json === "string") {
      try {
        const parsed = JSON.parse(part.metadata_json);
        if (parsed && typeof parsed === "object") metadata = parsed;
      } catch {
        // Keep empty metadata
      }
    }
    for (let index = 0; index < files.length; index += 1) {
      const [filePath, diffText] = files[index];
      const filePart = { ...part, text: diffText };
      if (part.content_card && typeof part.content_card === "object") {
        filePart.content_card = { ...part.content_card };
      }
      filePart.metadata_json = compactJson({
        ...metadata,
        ...(filePath ? { file_path: filePath } : {}),
        file_change_index: index + 1,
        file_change_count: files.length,
      });
      expanded.push(filePart);
    }
  }
  return expanded;
}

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

function finalizeStructuredContentCards(session) {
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
  return session;
}

/**
 * 【Token 用量提取入口】：供 Rust 侧 `read_usage` IPC 方法调用。
 * 查询 ZCode 本地 SQLite (zcode.db) 中的 message 表，提取 message.data 内记录的 Token 用量与模型消耗。
 */
function readUsage(dbPath, params) {
  if (!existsSync(dbPath)) {
    emit({
      type: "complete",
      item: { snapshot_complete: true, usage_event_count: 0, next_cursor: null, decoder_profile: "zcode-sqlite-v1", diagnostics: [] },
    });
    return;
  }

  const cursorRaw = params?.cursor;
  let cursor = null;
  if (cursorRaw) {
    try {
      cursor = typeof cursorRaw === "string" ? JSON.parse(cursorRaw) : cursorRaw;
    } catch {}
  }
  const lastTime = cursor?.last_time_created ? Number(cursor.last_time_created) : 0;

  const messageCols = tableColumns(dbPath, "message");
  const hasTimeCreated = messageCols.has("time_created");
  const timeExpr = hasTimeCreated ? "time_created" : "NULL AS time_created";

  const whereClause = (hasTimeCreated && lastTime > 0)
    ? `WHERE time_created > ${lastTime} AND data LIKE '%"tokens"%'`
    : `WHERE data LIKE '%"tokens"%'`;
  const orderClause = hasTimeCreated ? "ORDER BY time_created ASC, id ASC" : "ORDER BY rowid ASC";

  const sql = `SELECT id, session_id, ${timeExpr}, data FROM message ${whereClause} ${orderClause} LIMIT 10000;`;
  let rows = [];
  try {
    rows = sqliteJson(dbPath, sql);
  } catch (err) {
    fail(err);
    return;
  }

  let maxTime = lastTime;
  let eventCount = 0;

  for (const row of rows) {
    let timeCreated = Number(row.time_created || 0);

    const data = parseJson(row.data);
    if (!data || typeof data !== "object") continue;

    if (!timeCreated || isNaN(timeCreated) || timeCreated <= 0) {
      const candidate = data.time?.created ?? data.time?.created_at ?? data.created_at;
      if (typeof candidate === "number" && !isNaN(candidate) && candidate > 0) {
        timeCreated = candidate;
      } else if (typeof candidate === "string") {
        const parsed = Date.parse(candidate);
        if (!isNaN(parsed) && parsed > 0) {
          timeCreated = parsed;
        }
      }
    }

    if (timeCreated > maxTime) {
      maxTime = timeCreated;
    }

    if (!hasTimeCreated && lastTime > 0 && timeCreated > 0 && timeCreated <= lastTime) {
      continue;
    }

    const tokens = data.tokens;
    if (!tokens || typeof tokens !== "object") continue;

    const inputTokens = Number(tokens.input || 0);
    const outputTokens = Number(tokens.output || 0);
    const reasoningTokens = Number(tokens.reasoning || 0);
    const cacheReadTokens = Number(tokens.cache?.read || 0);
    const cacheWriteTokens = Number(tokens.cache?.write || 0);
    const totalTokens = Number(tokens.total || (inputTokens + outputTokens + reasoningTokens + cacheReadTokens + cacheWriteTokens));

    if (totalTokens <= 0) continue;

    const sessionId = String(row.session_id);
    const rawId = String(row.id);
    const turnId = rawId.startsWith("msg-") ? rawId : `msg-${rawId}`;
    const eventId = `${sessionId}-${turnId}`;
    let ts;
    if (timeCreated > 0) {
      ts = new Date(timeCreated).toISOString();
    } else {
      const candidate = data.time?.created ?? data.time?.created_at ?? data.created_at;
      if (typeof candidate === "string" && !isNaN(Date.parse(candidate))) {
        ts = new Date(candidate).toISOString();
      } else {
        ts = new Date().toISOString();
      }
    }
    const modelStr = String(data.modelID || data.model || "unknown");
    const providerStr = String(data.providerID || data.provider || "zcode");
    const cost = typeof data.cost === "number" ? data.cost : null;

    const event = {
      external_event_id: eventId,
      session_id: sessionId,
      turn_id: turnId,
      logical_request_id: eventId,
      attempt_index: 0,
      timestamp: ts,
      provider: providerStr,
      model: modelStr,
      input_tokens: inputTokens,
      output_tokens: outputTokens,
      cache_read_tokens: cacheReadTokens,
      cache_write_tokens: cacheWriteTokens,
      reasoning_tokens: reasoningTokens,
      total_tokens: totalTokens,
      status: "success",
      currency: null,
      cost,
      metadata: {
        mode: data.mode,
        agent: data.agent,
      },
    };
    emit({
      type: "usage_event",
      usage_event: event,
    });
    eventCount++;
  }

  emit({
    type: "complete",
    item: {
      snapshot_complete: rows.length < 10000,
      usage_event_count: eventCount,
      next_cursor: JSON.stringify({
        last_time_created: maxTime,
      }),
      decoder_profile: "zcode-sqlite-v1",
      diagnostics: [],
    },
  });
}

function run(request) {
  if (request.protocol_version !== 1) {
    throw new Error("unsupported protocol_version");
  }
  const method = String(request.method || "");
  if (!["probe", "list_sessions", "read_session", "read_usage"].includes(method)) {
    throw new Error(`unsupported method: ${method}`);
  }
  if (method === "probe") {
    emit({ type: "complete", item: { session_count: 0, turn_count: 0 } });
    return;
  }
  const source = request.source;
  if (!source || typeof source !== "object" || typeof source.location !== "string") {
    throw new Error("source.location is required");
  }
  const params = request.params && typeof request.params === "object" ? request.params : {};
  const sessionId = params.session_id ?? null;
  if (sessionId !== null && typeof sessionId !== "string") {
    throw new Error("params.session_id must be a string or null");
  }
  const dbPath = sourceDatabase(source.location);
  const maxSessions = configuredLimit(source.config);

  if (method === "read_usage") {
    emitProgress({ stage: "reading", operation: "read_usage" });
    readUsage(dbPath, params);
    return;
  }

  validateSchema(dbPath);
  const rows = sessionRows(dbPath, sessionId, maxSessions);

  if (method === "list_sessions") {
    emitProgress({ stage: "reading", operation: "list_sessions" });
    for (let i = 0; i < rows.length; i += 1) {
      const row = rows[i];
      if (i === 0 || i === rows.length - 1 || (i + 1) % 10 === 0) {
        emitProgress({
          stage: "reading",
          operation: "list_sessions",
          current: i + 1,
          total: rows.length,
          path: String(row.id),
        });
      }
      emit({
        type: "item",
        item: {
          kind: "session_descriptor",
          external_id: String(row.id),
          updated_at: timestamp(row.time_updated),
          source_locator: dbPath,
          version_token: sessionVersionToken(row),
        },
      });
    }
    emit({
      type: "complete",
      item: {
        session_count: rows.length,
        turn_count: 0,
        snapshot_complete: true,
      },
    });
    return;
  }

  // read_session
  emitProgress({ stage: "reading", operation: "read_session" });
  const sessions = [];
  for (const row of rows) {
    const turns = loadTurns(dbPath, String(row.id));
    if (!turns.length) continue;
    sessions.push({
      external_id: String(row.id),
      title: (row.title != null && String(row.title).trim())
        ? String(row.title).trim()
        : (sanitizeSessionShortTitle(turns[0]?.user_text) || null),
      project_path: row.project_path != null ? String(row.project_path) : null,
      started_at: turns[0]?.started_at ?? null,
      updated_at: turns.at(-1)?.ended_at ?? turns.at(-1)?.started_at ?? timestamp(row.time_updated),
      source_locator: dbPath,
      source_fingerprint: sessionVersionToken(row),
      turns,
    });
  }

  if (sessionId && rows.length > 0) {
    const beforeToken = sessionVersionToken(rows[0]);
    const returnedToken = sessions.length > 0 ? sessions[0].source_fingerprint : null;
    if (returnedToken && beforeToken !== returnedToken) {
      throw new Error(`ZCode session changed while it was being read: ${sessionId}`);
    }
  }

  let turnCount = 0;
  for (let i = 0; i < sessions.length; i += 1) {
    const session = sessions[i];
    emitProgress({
      stage: "reading",
      operation: "read_session",
      current: i + 1,
      total: sessions.length,
      path: session.external_id,
    });
    turnCount += session.turns.length;
    emit({
      type: "item",
      item: {
        kind: "session",
        session: finalizeStructuredContentCards(session),
      },
    });
  }

  emit({
    type: "complete",
    item: {
      session_count: sessions.length,
      turn_count: turnCount,
      snapshot_complete: null,
    },
  });
}

function main() {
  try {
    const raw = readFileSync(0, "utf8").trim();
    if (!raw) {
      throw new Error("adapter request must be a JSON object");
    }
    const request = JSON.parse(raw);
    if (!request || typeof request !== "object" || Array.isArray(request)) {
      throw new Error("adapter request must be a JSON object");
    }
    if (request.method === "project_command_parts") {
      const projections = projectCommandParts(request.params?.parts ?? request.params?.command_parts);
      for (const projection of projections) emit({ type: "item", item: { kind: "command_projection", ...projection } });
      emit({ type: "complete", item: { projection_count: projections.length, projector_version: SHELL_PROJECTOR_VERSION } });
    } else {
      run(request);
    }
  } catch (error) {
    fail(error);
  }
}

main();
