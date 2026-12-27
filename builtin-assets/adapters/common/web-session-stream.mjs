import { closeSync, openSync, readFileSync, readSync } from "node:fs";
import { StringDecoder } from "node:string_decoder";

const DEFAULT_SCAN_CHUNK_BYTES = 256 * 1024;

function isWhitespace(ch) {
  return ch === " " || ch === "\n" || ch === "\r" || ch === "\t";
}

function createJsonCharReader(filePath, chunkBytes = DEFAULT_SCAN_CHUNK_BYTES) {
  const fd = openSync(filePath, "r");
  const rawBuf = Buffer.allocUnsafe(chunkBytes);
  const decoder = new StringDecoder("utf8");
  let text = "";
  let offset = 0;
  let eof = false;

  const refill = () => {
    if (eof) return false;
    const bytesRead = readSync(fd, rawBuf, 0, chunkBytes, null);
    if (bytesRead <= 0) {
      eof = true;
      const tail = decoder.end();
      if (tail) {
        text = text.slice(offset) + tail;
        offset = 0;
        return text.length > 0;
      }
      return false;
    }
    const decoded = decoder.write(bytesRead === chunkBytes ? rawBuf : rawBuf.subarray(0, bytesRead));
    text = text.slice(offset) + decoded;
    offset = 0;
    return text.length > 0;
  };

  return {
    nextChar() {
      while (offset >= text.length) {
        if (!refill()) return null;
      }
      const ch = text[offset];
      offset += 1;
      return ch;
    },
    close() {
      try { closeSync(fd); } catch {}
    },
  };
}

function readJsonString(reader) {
  let raw = "\"";
  let escaped = false;
  while (true) {
    const ch = reader.nextChar();
    if (ch === null) return null;
    raw += ch;
    if (escaped) {
      escaped = false;
      continue;
    }
    if (ch === "\\") {
      escaped = true;
      continue;
    }
    if (ch === "\"") {
      return raw;
    }
  }
}

function skipBalancedValue(reader, opener) {
  const stack = [opener];
  let inString = false;
  let escaped = false;
  while (stack.length > 0) {
    const ch = reader.nextChar();
    if (ch === null) return false;
    if (inString) {
      if (escaped) escaped = false;
      else if (ch === "\\") escaped = true;
      else if (ch === "\"") inString = false;
      continue;
    }
    if (ch === "\"") inString = true;
    else if (ch === "{" || ch === "[") stack.push(ch);
    else if (ch === "}" || ch === "]") stack.pop();
  }
  return true;
}

/**
 * Stream each top-level object inside the root `"sessions": [...]` array
 * without parsing the entire snapshot into memory at once.
 * Returns `false` if the JSON layout does not match so callers can fall back.
 * @param {string} sessionsPath
 * @param {(rawObjectJson: string) => (boolean|void)} visitor
 * @returns {boolean}
 */
export function forEachRawSessionInJsonFile(sessionsPath, visitor) {
  const reader = createJsonCharReader(sessionsPath);
  try {
    let ch = reader.nextChar();
    while (ch !== null && isWhitespace(ch)) ch = reader.nextChar();
    if (ch !== "{") return false;

    let foundSessionsArray = false;
    while (true) {
      ch = reader.nextChar();
      while (ch !== null && (isWhitespace(ch) || ch === ",")) ch = reader.nextChar();
      if (ch === null || ch === "}") break;
      if (ch !== "\"") return false;

      const keyLiteral = readJsonString(reader);
      if (keyLiteral === null) return false;
      let key;
      try {
        key = JSON.parse(keyLiteral);
      } catch {
        return false;
      }

      ch = reader.nextChar();
      while (ch !== null && isWhitespace(ch)) ch = reader.nextChar();
      if (ch !== ":") return false;

      ch = reader.nextChar();
      while (ch !== null && isWhitespace(ch)) ch = reader.nextChar();
      if (ch === null) return false;

      if (key === "sessions") {
        if (ch !== "[") return false;
        foundSessionsArray = true;
        while (true) {
          ch = reader.nextChar();
          while (ch !== null && (isWhitespace(ch) || ch === ",")) ch = reader.nextChar();
          if (ch === null) return false;
          if (ch === "]") break;
          if (ch !== "{") return false;

          let obj = "{";
          let depth = 1;
          let inString = false;
          let escaped = false;
          while (depth > 0) {
            const c = reader.nextChar();
            if (c === null) return false;
            obj += c;
            if (inString) {
              if (escaped) escaped = false;
              else if (c === "\\") escaped = true;
              else if (c === "\"") inString = false;
              continue;
            }
            if (c === "\"") inString = true;
            else if (c === "{") depth += 1;
            else if (c === "}") depth -= 1;
          }
          if (visitor(obj) === false) return true;
        }
        return true;
      }

      if (ch === "{") {
        if (!skipBalancedValue(reader, "{")) return false;
      } else if (ch === "[") {
        if (!skipBalancedValue(reader, "[")) return false;
      } else if (ch === "\"") {
        if (readJsonString(reader) === null) return false;
      } else {
        while (ch !== null && ch !== "," && ch !== "}" && !isWhitespace(ch)) {
          ch = reader.nextChar();
        }
        if (ch === "}") break;
      }
    }
    return foundSessionsArray;
  } finally {
    reader.close();
  }
}

function loadRawSessionsFallback(sessionsPath) {
  const payload = JSON.parse(readFileSync(sessionsPath, "utf8"));
  return Array.isArray(payload?.sessions) ? payload.sessions : [];
}

/**
 * Find a single raw session object by `external_id` using chunked scanning,
 * only invoking `JSON.parse` when the object text mentions the target ID.
 * @param {string} sessionsPath
 * @param {string|number} requestedSessionID
 * @returns {object|null}
 */
export function findRawSessionInJsonFile(sessionsPath, requestedSessionID) {
  const targetStr = String(requestedSessionID);
  const encodedStr = JSON.stringify(targetStr);
  const numericLike = /^-?\d+$/.test(targetStr) ? targetStr : null;
  let matched = null;
  const scanned = forEachRawSessionInJsonFile(sessionsPath, (rawObj) => {
    if (!rawObj.includes(encodedStr) && !(numericLike && rawObj.includes(numericLike))) {
      return;
    }
    try {
      const parsed = JSON.parse(rawObj);
      if (parsed && String(parsed.external_id) === targetStr) {
        matched = parsed;
        return false;
      }
    } catch {}
  });
  if (scanned) return matched;
  return loadRawSessionsFallback(sessionsPath).find((s) => String(s?.external_id) === targetStr) ?? null;
}

export function forEachRawSession(sessionsPath, visitor) {
  const scanned = forEachRawSessionInJsonFile(sessionsPath, (rawObj) => {
    let parsed;
    try {
      parsed = JSON.parse(rawObj);
    } catch {
      return;
    }
    return visitor(parsed);
  });
  if (scanned) return;
  for (const session of loadRawSessionsFallback(sessionsPath)) {
    if (visitor(session) === false) break;
  }
}
