/**
 * @file Pure-source helper utilities for Codex raw parsing (zero `node:*` imports).
 */

export const CONTENT_CARD_SCHEMA_VERSION = "codex-content-cards-v20";

export function joinPath(...parts) {
  const cleaned = [];
  for (const raw of parts) {
    const text = String(raw ?? "").replace(/\\/g, "/");
    if (!text) continue;
    if (cleaned.length === 0) {
      cleaned.push(text.replace(/\/+$/, "") || (text.startsWith("/") ? "/" : ""));
    } else {
      const trimmed = text.replace(/^\/+|\/+$/g, "");
      if (trimmed) cleaned.push(trimmed);
    }
  }
  return cleaned.join("/").replace(/\/{2,}/g, "/");
}

export function dirnameOf(filePath) {
  const unified = String(filePath ?? "").replace(/\\/g, "/").replace(/\/+$/, "");
  if (!unified || unified === "/") return unified || ".";
  const idx = unified.lastIndexOf("/");
  if (idx < 0) return ".";
  if (idx === 0) return "/";
  return unified.slice(0, idx);
}

export function basenameOf(filePath, suffix = "") {
  const unified = String(filePath ?? "").replace(/\\/g, "/").replace(/\/+$/, "");
  const idx = unified.lastIndexOf("/");
  const base = idx >= 0 ? unified.slice(idx + 1) : unified;
  if (suffix && base.endsWith(suffix)) {
    return base.slice(0, -suffix.length);
  }
  return base;
}

export function isAbsolutePath(filePath) {
  const text = String(filePath ?? "").trim();
  return text.startsWith("/") || /^[A-Za-z]:[\\/]/.test(text);
}

export function relativePath(fromDir, targetPath) {
  const fromParts = String(fromDir ?? "").replace(/\\/g, "/").replace(/\/+$/, "").split("/").filter(Boolean);
  const toParts = String(targetPath ?? "").replace(/\\/g, "/").replace(/\/+$/, "").split("/").filter(Boolean);
  let common = 0;
  while (common < fromParts.length && common < toParts.length && fromParts[common] === toParts[common]) {
    common += 1;
  }
  const ups = Array(fromParts.length - common).fill("..");
  const rest = toParts.slice(common);
  return [...ups, ...rest].join("/");
}

export function expandPath(host, rawPath) {
  if (rawPath == null) return null;
  const trimmed = String(rawPath).trim();
  if (!trimmed) return null;
  const expanded = host.path.expandHome(trimmed);
  return expanded ? host.path.normalize(expanded) : null;
}

export function safeStat(host, filePath) {
  if (!filePath) return null;
  try {
    return host.fs.stat(filePath);
  } catch {
    return null;
  }
}

export function collapseWhitespace(text) {
  return String(text ?? "").replace(/\s+/g, " ").trim();
}

export function compactObject(value) {
  const out = {};
  for (const [key, entry] of Object.entries(value || {})) {
    if (entry === null || entry === undefined || entry === "") continue;
    out[key] = entry;
  }
  return out;
}

export function metadata(contentCard, extra = {}) {
  return JSON.stringify({
    ...(extra && typeof extra === "object" && !Array.isArray(extra) ? extra : {}),
    content_card: contentCard,
  });
}

export function smallMetadata(value) {
  if (!value || typeof value !== "object") return {};
  return compactObject({
    source_type: value.type,
    name: value.name,
    tool: value.tool ?? value.tool_name ?? value.toolName,
    call_id: value.call_id ?? value.callID,
  });
}

export function sourceExecutionId(value) {
  if (!value || typeof value !== "object") return null;
  const candidate = value.call_id ?? value.callID ?? value.tool_use_id ?? value.toolUseID;
  return typeof candidate === "string" && candidate.trim() ? candidate.trim() : null;
}

export function filesVersionToken(host, filePaths, updatedAt = null) {
  const parts = [CONTENT_CARD_SCHEMA_VERSION, updatedAt ?? ""];
  for (const filePath of filePaths || []) {
    const st = safeStat(host, filePath);
    if (st && st.exists) {
      parts.push(filePath, String(st.size ?? 0), String(st.mtimeMs ?? 0));
    }
  }
  return host.sha256(parts.join("\0"));
}

export function contentText(content) {
  if (typeof content === "string") return content;
  if (!Array.isArray(content)) return "";
  return content
    .map((item) => {
      if (typeof item === "string") return item;
      return item?.text ?? item?.content ?? "";
    })
    .filter(Boolean)
    .join("\n\n");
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

export function valueAsString(value) {
  if (typeof value === "string") return value;
  if (typeof value === "number" || typeof value === "boolean") return String(value);
  return null;
}

export function valueAsDisplayString(value) {
  if (typeof value === "string") return value;
  if (typeof value === "number" || typeof value === "boolean") return String(value);
  if (value && typeof value === "object") return JSON.stringify(value);
  return null;
}

export function decodeJsStringAt(source, quoteIndex) {
  const quote = source[quoteIndex];
  if (quote !== "\"" && quote !== "'" && quote !== "`") return null;
  let i = quoteIndex + 1;
  let segStart = i;
  const chunks = [];
  while (i < source.length) {
    const ch = source[i];
    if (ch === "\\") {
      if (i > segStart) chunks.push(source.slice(segStart, i));
      const next = source[i + 1];
      if (next === undefined) break;
      if (next === "n") chunks.push("\n");
      else if (next === "r") chunks.push("\r");
      else if (next === "t") chunks.push("\t");
      else if (next === "0") chunks.push("\0");
      else chunks.push(next);
      i += 2;
      segStart = i;
      continue;
    }
    if (quote === "`" && ch === "$" && source[i + 1] === "{") {
      return null;
    }
    if (ch === quote) {
      if (i > segStart) chunks.push(source.slice(segStart, i));
      return { value: chunks.join(""), endIndex: i + 1 };
    }
    i += 1;
  }
  return null;
}

const _jsFieldRegexCache = new Map();

function jsFieldRegexFor(name) {
  let regex = _jsFieldRegexCache.get(name);
  if (!regex) {
    const escapedName = name.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
    const propertyName = `(?:${escapedName}|"${escapedName}"|'${escapedName}')`;
    regex = new RegExp(`(?:^|[,{\\s])${propertyName}\\s*:\\s*(?=["'\`])`, "g");
    _jsFieldRegexCache.set(name, regex);
  }
  regex.lastIndex = 0;
  return regex;
}

export function collectJavascriptStringFields(value, names) {
  const source = String(value ?? "");
  const results = [];
  for (const name of names) {
    if (!source.includes(name)) continue;
    const regex = jsFieldRegexFor(name);
    let match;
    while ((match = regex.exec(source)) !== null) {
      const startIndex = match.index + match[0].length;
      const decoded = decodeJsStringAt(source, startIndex);
      if (decoded && decoded.value.trim()) {
        results.push(decoded.value);
      }
      regex.lastIndex = decoded ? decoded.endIndex : startIndex + 1;
    }
  }
  return results;
}

export function javascriptStringField(value, names) {
  const matches = collectJavascriptStringFields(value, names);
  return matches.length > 0 ? matches[0] : null;
}

export function decodeXmlText(value) {
  return String(value ?? "")
    .replaceAll("&lt;", "<")
    .replaceAll("&gt;", ">")
    .replaceAll("&quot;", '"')
    .replaceAll("&#39;", "'")
    .replaceAll("&amp;", "&");
}

export function xmlTagValue(value, tag) {
  const match = String(value ?? "").match(new RegExp(`<${tag}>([\\s\\S]*?)<\\/${tag}>`, "i"));
  return match ? decodeXmlText(match[1]).trim() || null : null;
}

/**
 * Decode UTF-8 `Uint8Array` directly into newline-delimited strings without
 * allocating a single giant intermediate JS string. Handles multi-byte UTF-8
 * and astral-plane surrogate pairs safely.
 */
export function bytesToUtf8Lines(bytes) {
  const view = bytes instanceof Uint8Array ? bytes : new Uint8Array(bytes || 0);
  const lines = [];
  let lineChunks = [];
  let charBuf = [];
  const flushChars = () => {
    if (charBuf.length > 0) {
      lineChunks.push(String.fromCharCode(...charBuf));
      charBuf = [];
    }
  };
  const pushLine = () => {
    flushChars();
    let line = lineChunks.length === 1 ? lineChunks[0] : lineChunks.join("");
    lineChunks = [];
    if (line.endsWith("\r")) line = line.slice(0, -1);
    lines.push(line);
  };

  let i = 0;
  const len = view.length;
  while (i < len) {
    const b0 = view[i];
    if (b0 === 0x0a) {
      i += 1;
      pushLine();
      continue;
    }
    let codePoint;
    if (b0 < 0x80) {
      codePoint = b0;
      i += 1;
    } else if ((b0 & 0xe0) === 0xc0 && i + 1 < len) {
      codePoint = ((b0 & 0x1f) << 6) | (view[i + 1] & 0x3f);
      i += 2;
    } else if ((b0 & 0xf0) === 0xe0 && i + 2 < len) {
      codePoint = ((b0 & 0x0f) << 12) | ((view[i + 1] & 0x3f) << 6) | (view[i + 2] & 0x3f);
      i += 3;
    } else if ((b0 & 0xf8) === 0xf0 && i + 3 < len) {
      codePoint = ((b0 & 0x07) << 18) | ((view[i + 1] & 0x3f) << 12) | ((view[i + 2] & 0x3f) << 6) | (view[i + 3] & 0x3f);
      i += 4;
    } else {
      codePoint = 0xfffd;
      i += 1;
    }
    if (codePoint <= 0xffff) {
      charBuf.push(codePoint);
    } else {
      const cp = codePoint - 0x10000;
      charBuf.push(0xd800 + (cp >> 10), 0xdc00 + (cp & 0x3ff));
    }
    if (charBuf.length >= 4096) {
      flushChars();
    }
  }
  if (charBuf.length > 0 || lineChunks.length > 0) {
    pushLine();
  }
  return lines;
}

export function sanitizeSessionShortTitle(text, maxLength = 36) {
  if (!text) return null;
  let cleaned = String(text);
  // Slice before running cleanup regexes so multi-megabyte titles never OOM or backtrack.
  const scanLimit = Math.max(maxLength * 8, 1024);
  if (cleaned.length > scanLimit) {
    cleaned = cleaned.slice(0, scanLimit);
  }
  cleaned = cleaned.trim();
  cleaned = cleaned.replace(/<USER_REQUEST>([\s\S]*?)<\/USER_REQUEST>/i, "$1");
  cleaned = cleaned.replace(/<\/?(?:USER_REQUEST|ADDITIONAL_METADATA|system_information|context|prompt)[^>]*>/gi, " ");
  cleaned = cleaned.replace(/^#+\s+/gm, "");
  cleaned = cleaned.replace(/```[\s\S]*?```/g, " ");
  cleaned = cleaned.replace(/`([^`]+)`/g, "$1");
  cleaned = cleaned.replace(/^\s*[-*+]\s+/gm, "");
  const firstLine = cleaned
    .split(/\r?\n/)
    .map((line) => line.trim())
    .find((line) => Boolean(line) && !line.startsWith("<!--")) ?? "";
  if (!firstLine) return null;
  if (firstLine.length <= maxLength) return firstLine;
  return `${firstLine.slice(0, maxLength - 3).trim()}...`;
}

export function resolvePrompt(...candidates) {
  for (const c of candidates) {
    if (typeof c === "string" && c.trim().length > 0) return c.trim();
  }
  return "Subagent execution";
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
    ...(role === "assistant"
      ? {
          content_card: {
            schema_version: 1,
            kind: "codex.answer",
            semantic_role: "answer",
            renderer: "markdown",
          },
          metadata_json: null,
        }
      : { metadata_json: null }),
  };
}
