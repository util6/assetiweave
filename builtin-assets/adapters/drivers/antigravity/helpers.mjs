/**
 * @file Pure driver-local helpers for Antigravity (zero node:* imports).
 */

export const CONTENT_CARD_SCHEMA_VERSION = "antigravity-content-cards-v10";

export const INTERNAL_RUNTIME_DIR_SEGMENTS = [
  "/agent-executions/",
  "/agent-runs/",
  "/agent-runtimes/",
  "/smoke_workspace/",
  "/.system_generated/",
  "/test-scratch/",
  "/execution-scratch/",
  "/assetiweave-probe/",
];

const APP_DATA_DIR_SEGMENTS = [
  "/.assetiweave/",
  "/library/application support/assetiweave/",
  "/.gemini/",
  "/.codebuddy/",
  "/.claude/",
  "/.codex/",
];

export function joinPath(dir, name) {
  const clean = String(dir ?? "").replace(/[\\/]+$/, "");
  return clean ? `${clean}/${name}` : String(name ?? "");
}

export function dirnameOf(filePath) {
  const unified = String(filePath ?? "").replace(/\\/g, "/").replace(/\/+$/, "");
  const idx = unified.lastIndexOf("/");
  if (idx < 0) return ".";
  return idx === 0 ? "/" : unified.slice(0, idx);
}

export function basenameOf(filePath) {
  const unified = String(filePath ?? "").replace(/\\/g, "/").replace(/\/+$/, "");
  const idx = unified.lastIndexOf("/");
  return idx >= 0 ? unified.slice(idx + 1) : unified;
}

export function extnameOf(filePath) {
  const base = basenameOf(filePath);
  const dot = base.lastIndexOf(".");
  return dot > 0 ? base.slice(dot) : "";
}

const _warnedSandboxPaths = new Set();

function reportAntigravitySandboxDeny(host, filePath, err) {
  const msg = String(err?.message ?? err ?? "");
  if (!msg.includes("escapes allowed roots")) return;
  const key = `${filePath}\0${msg}`;
  if (_warnedSandboxPaths.has(key)) return;
  _warnedSandboxPaths.add(key);
  host?.warn?.(`antigravity sandbox denied path ${filePath}: ${msg}`);
}

export function safeStat(host, filePath) {
  if (!filePath || typeof filePath !== "string") return null;
  try {
    return host.fs.stat(filePath);
  } catch (err) {
    reportAntigravitySandboxDeny(host, filePath, err);
    return null;
  }
}

export function safeExists(host, filePath) {
  if (!filePath || typeof filePath !== "string") return false;
  try {
    return Boolean(host.fs.exists(filePath));
  } catch (err) {
    reportAntigravitySandboxDeny(host, filePath, err);
    return false;
  }
}

export function safeListDir(host, dirPath) {
  if (!dirPath || typeof dirPath !== "string") return [];
  try {
    return host.fs.listDir(dirPath) || [];
  } catch (err) {
    reportAntigravitySandboxDeny(host, dirPath, err);
    return [];
  }
}

export function safeReadText(host, filePath) {
  if (!filePath || typeof filePath !== "string") return null;
  try {
    return host.fs.readText(filePath);
  } catch (err) {
    reportAntigravitySandboxDeny(host, filePath, err);
    return null;
  }
}

export function normalizeAbsPath(host, rawPath) {
  if (!rawPath || typeof rawPath !== "string" || !rawPath.trim()) return null;
  return host.path.normalize(host.path.expandHome(rawPath.trim()));
}

export function isUuidDir(name) {
  return /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i.test(String(name ?? ""));
}

export function hasProbeChildSegment(padded) {
  const index = padded.indexOf("/probe/");
  return index >= 0 && index + "/probe/".length < padded.length;
}

export function isInternalExecutionPath(host, cwd) {
  if (!cwd || typeof cwd !== "string") return false;
  if (host?.path?.isInternalExecutionPath?.(cwd)) return true;
  const norm = cwd.replace(/\\/g, "/").toLowerCase();
  const padded = `${norm}/`;
  return (
    INTERNAL_RUNTIME_DIR_SEGMENTS.some((segment) => padded.includes(segment))
    || hasProbeChildSegment(padded)
    || norm.includes("/mock_")
  );
}

export function isAppDataPath(candidate) {
  if (!candidate || typeof candidate !== "string") return false;
  const norm = candidate.replace(/\\/g, "/").toLowerCase();
  const trimmed = norm.replace(/\/+$/, "");
  return (
    APP_DATA_DIR_SEGMENTS.some((segment) => norm.includes(segment))
    || trimmed.endsWith("/.assetiweave")
  );
}

export function fileUriToProjectPath(uri) {
  if (!uri || typeof uri !== "string") return null;
  const trimmed = uri.trim();
  if (!trimmed.startsWith("file://")) {
    if (trimmed.startsWith("/") || /^[A-Za-z]:[\\/]/.test(trimmed)) return trimmed;
    return null;
  }
  let rest = trimmed.slice("file://".length);
  if (/^localhost\//i.test(rest)) {
    rest = rest.slice("localhost".length);
  } else if (!rest.startsWith("/")) {
    const slash = rest.indexOf("/");
    rest = slash >= 0 ? rest.slice(slash) : `/${rest}`;
  }
  let decoded = rest;
  try {
    decoded = decodeURIComponent(rest);
  } catch {}
  if (/^\/[A-Za-z]:[\\/]/.test(decoded)) {
    return decoded.slice(1);
  }
  return decoded;
}

export function toPortableProjectPath(host, p) {
  if (!p || typeof p !== "string") return null;
  const trimmed = p.trim();
  if (!trimmed) return null;
  if (trimmed.startsWith("~/") || trimmed.startsWith("@")) return trimmed;
  try {
    return host.path.toPortable(trimmed);
  } catch {
    return trimmed.replace(/\\/g, "/");
  }
}

export function findGitRoot(host, startDir) {
  if (!startDir || typeof startDir !== "string") return null;
  if (typeof host?.path?.findGitRoot === "function") {
    return host.path.findGitRoot(startDir);
  }
  let current = normalizeAbsPath(host, startDir);
  let guard = 0;
  while (current && guard < 64) {
    guard += 1;
    if (safeExists(host, joinPath(current, ".git"))) {
      return current;
    }
    const parent = dirnameOf(current);
    if (!parent || parent === current) break;
    current = parent;
  }
  return null;
}

export function isDefaultNativeScope(host, source) {
  if (source?.kind && source.kind !== "live") return false;
  const rawLocation = typeof source?.location === "string" ? source.location.trim() : "";
  if (!rawLocation) return true;
  let resolved = normalizeAbsPath(host, rawLocation);
  if (!resolved) return false;
  const base = basenameOf(resolved);
  if (base === "brain" || base === "conversations") {
    resolved = dirnameOf(resolved);
  }
  const geminiRoot = normalizeAbsPath(host, "~/.gemini");
  return (
    resolved === geminiRoot
    || resolved === joinPath(geminiRoot, "antigravity")
    || resolved === joinPath(geminiRoot, "antigravity-cli")
    || resolved === joinPath(geminiRoot, "antigravity-ide")
    || resolved === joinPath(geminiRoot, "antigravity-acp")
  );
}

export function parseJsonValue(value) {
  if (typeof value !== "string") return null;
  const text = value.trim();
  if (!text.startsWith("{") && !text.startsWith("[")) return null;
  try {
    return JSON.parse(text);
  } catch {
    return null;
  }
}

export function metadata(contentCard, extra = {}) {
  return JSON.stringify({
    ...(extra && typeof extra === "object" && !Array.isArray(extra) ? extra : {}),
    content_card: contentCard,
  });
}

export function compactObject(value) {
  return Object.fromEntries(
    Object.entries(value).filter(([, entry]) => entry !== null && entry !== undefined && entry !== ""),
  );
}

export function firstString(...values) {
  return values.find((value) => typeof value === "string") ?? null;
}

export function firstNonEmptyString(...values) {
  for (const value of values) {
    if (typeof value === "string" && value.trim()) return value.trim();
  }
  return null;
}

export function collapseWhitespace(text) {
  return String(text ?? "").replace(/\s+/g, " ").trim();
}

export function extractUserRequestText(content) {
  if (!content) return null;
  const openTag = "<USER_REQUEST>";
  const closeTag = "</USER_REQUEST>";
  const startIndex = content.indexOf(openTag);
  if (startIndex >= 0) {
    const textStart = startIndex + openTag.length;
    const endIndex = content.indexOf(closeTag, textStart);
    const text = endIndex < 0 ? content.slice(textStart) : content.slice(textStart, endIndex);
    return text.trim() || null;
  }
  return String(content).trim() || null;
}

export function textPart(role, text) {
  const trimmed = String(text ?? "").trim();
  if (!trimmed) return null;
  return {
    role,
    kind: "text",
    text: trimmed,
    language: null,
    command: null,
    cwd: null,
    status: null,
    exit_code: null,
    metadata_json: role === "assistant" ? metadata({ type: "answer", format: "markdown" }) : null,
  };
}

export function reasoningPart(text) {
  const trimmed = String(text ?? "").trim();
  if (!trimmed) return null;
  return {
    role: "assistant",
    kind: "text",
    text: trimmed,
    language: null,
    command: null,
    cwd: null,
    status: null,
    exit_code: null,
    source_execution_id: null,
    metadata_json: metadata({ type: "reasoning", format: "markdown" }, { source_type: "thinking" }),
    content_card: {
      schema_version: 1,
      kind: "antigravity.reasoning",
      semantic_role: "reasoning",
      renderer: "markdown",
    },
  };
}

export function sanitizeSessionShortTitle(text, maxLength = 36) {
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

export function titleFromUserText(userText) {
  return sanitizeSessionShortTitle(userText, 36);
}

export function formatStatVersionToken(host, size, mtimeMs) {
  return host.sha256(`${CONTENT_CARD_SCHEMA_VERSION}\0${size}:${mtimeMs}`);
}

export function sessionVersionToken(host, locator, fallbackKey = null) {
  const st = safeStat(host, locator);
  if (st && st.isFile) {
    return formatStatVersionToken(host, st.size, st.mtimeMs);
  }
  return host.sha256(`${CONTENT_CARD_SCHEMA_VERSION}\0summary-${fallbackKey ?? "none"}`);
}

export function queryAll(host, dbPath, sql, params = []) {
  const st = safeStat(host, dbPath);
  if (!st || !st.isFile) return [];
  try {
    return host.sqlite.query(dbPath, sql, params) || [];
  } catch (err) {
    reportAntigravitySandboxDeny(host, dbPath, err);
    return [];
  }
}

export function tableColumns(host, dbPath, tableName) {
  if (!/^[A-Za-z0-9_]+$/.test(String(tableName ?? ""))) return new Set();
  return new Set(
    queryAll(host, dbPath, `PRAGMA table_info(${tableName});`)
      .map((row) => row?.name)
      .filter((name) => typeof name === "string"),
  );
}

export function hasValidConversationSteps(host, dbPath) {
  const st = safeStat(host, dbPath);
  if (!st || !st.isFile) return false;
  const cols = tableColumns(host, dbPath, "steps");
  if (!cols.has("step_type") || !cols.has("step_payload")) return false;
  const rows = queryAll(host, dbPath, "SELECT 1 AS ok FROM steps LIMIT 1;");
  return rows.length > 0;
}

/**
 * Pure-JS UTF-8 decoder for Uint8Array bytes returned by `host.proto.decode` / `host.sqlite`.
 */
export function decodeUtf8Bytes(bytes) {
  if (!bytes || typeof bytes.length !== "number" || bytes.length === 0) return "";
  const chunks = [];
  const charBuf = [];
  const flush = () => {
    if (charBuf.length > 0) {
      chunks.push(String.fromCharCode(...charBuf));
      charBuf.length = 0;
    }
  };
  let i = 0;
  const len = bytes.length;
  while (i < len) {
    const b0 = bytes[i++];
    if (b0 < 0x80) {
      charBuf.push(b0);
    } else if ((b0 & 0xe0) === 0xc0 && i < len) {
      const b1 = bytes[i++];
      charBuf.push(((b0 & 0x1f) << 6) | (b1 & 0x3f));
    } else if ((b0 & 0xf0) === 0xe0 && i + 1 < len) {
      const b1 = bytes[i++];
      const b2 = bytes[i++];
      charBuf.push(((b0 & 0x0f) << 12) | ((b1 & 0x3f) << 6) | (b2 & 0x3f));
    } else if ((b0 & 0xf8) === 0xf0 && i + 2 < len) {
      const b1 = bytes[i++];
      const b2 = bytes[i++];
      const b3 = bytes[i++];
      const cp = ((b0 & 0x07) << 18) | ((b1 & 0x3f) << 12) | ((b2 & 0x3f) << 6) | (b3 & 0x3f);
      if (cp <= 0xffff) {
        charBuf.push(cp);
      } else {
        const adj = cp - 0x10000;
        charBuf.push(0xd800 + (adj >> 10), 0xdc00 + (adj & 0x3ff));
      }
    } else {
      charBuf.push(0xfffd);
    }
    if (charBuf.length >= 4096) flush();
  }
  flush();
  return chunks.length === 1 ? chunks[0] : chunks.join("");
}

/**
 * Convert a varint value from `host.proto.decode` (number or decimal string above 2^53-1)
 * losslessly to BigInt.
 */
export function protoVarintToBigInt(value) {
  if (value == null) return null;
  if (typeof value === "bigint") return value;
  if (typeof value === "string") {
    const trimmed = value.trim();
    if (!/^-?\d+$/.test(trimmed)) return null;
    try {
      return BigInt(trimmed);
    } catch {
      return null;
    }
  }
  if (typeof value === "number" && Number.isFinite(value)) {
    return BigInt(Math.trunc(value));
  }
  return null;
}

export function turnHasSubstantiveOutput(turn) {
  if (!turn || !Array.isArray(turn.parts)) return false;
  return turn.parts.some((part) => {
    if (!part) return false;
    if (part.role === "assistant" && (part.kind === "text" || part.kind === "code" || part.kind === "subagent")) {
      return Boolean(String(part.text ?? "").trim());
    }
    if (part.kind === "command" || part.kind === "file_change" || part.kind === "tool") {
      return true;
    }
    return false;
  });
}

export function displayTurns(turns) {
  return turns
    .filter((turn) => turnHasSubstantiveOutput(turn)
      || (turn?.prompt_kind !== "system" && Boolean(String(turn?.user_text ?? turn?.prompt ?? "").trim())))
    .map((turn, index) => ({
      ...turn,
      turn_index: index,
    }));
}
