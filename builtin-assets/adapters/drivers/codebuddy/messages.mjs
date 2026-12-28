/**
 * @file Pure extractors, path helpers, turn usage, and CodeBuddy-specific protocol hooks
 * (including `teammate-message` title derivation and empty `skipRun` drop hook).
 * Zero `node:*` imports.
 */
import profile from "./protocol-profile.json" with { type: "json" };

export const ADAPTER_ID = "codebuddy";

export const HARNESS_CONFIG_TAGS = new Set([
  "system-reminder",
  "cb_summary",
  "conversation_history_summary",
  "error-recovery",
  "user-context",
  "ide_opened_file",
  "ide_selection",
]);

const ENVELOPE_TAGS = new Set((profile.envelopeTags || []).map((t) => t.toLowerCase()));
const SYSTEM_TAGS = new Set((profile.systemTags || []).map((t) => t.toLowerCase()));
const REQUEST_TAGS = new Set((profile.requestTags || []).map((t) => t.toLowerCase()));
const ACCORDION_HARNESS_TAGS = new Set([
  "cb_summary",
  "context_summary",
  "conversation_history_summary",
  "t3_code_instructions",
  "t3_code_orchestration_instructions",
]);

const INTERNAL_DIR_NAMES = new Set([
  "agent-executions",
  "agent-runs",
  "agent-runtimes",
  "smoke_workspace",
  ".system_generated",
  "test-scratch",
  "execution-scratch",
  "assetiweave-probe",
]);

export function compactObject(obj) {
  const out = {};
  for (const [key, value] of Object.entries(obj || {})) {
    if (value === undefined || value === null) continue;
    if (typeof value === "string" && !value) continue;
    out[key] = value;
  }
  return out;
}

export function collapseWhitespace(text) {
  return String(text ?? "").replace(/\s+/g, " ").trim();
}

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

const _warnedSandboxPaths = new Set();

function reportCodebuddySandboxDeny(host, filePath, err) {
  const msg = String(err?.message ?? err ?? "");
  if (!msg.includes("escapes allowed roots")) return;
  const key = `${filePath}\0${msg}`;
  if (_warnedSandboxPaths.has(key)) return;
  _warnedSandboxPaths.add(key);
  host?.warn?.(`codebuddy sandbox denied path ${filePath}: ${msg}`);
}

export function safeStat(host, filePath) {
  if (!filePath) return null;
  try {
    const st = host.fs.stat(filePath);
    return st && st.exists ? st : null;
  } catch (err) {
    reportCodebuddySandboxDeny(host, filePath, err);
    return null;
  }
}

export function safeListDir(host, dirPath) {
  if (!dirPath) return [];
  try {
    return host.fs.listDir(dirPath) || [];
  } catch (err) {
    reportCodebuddySandboxDeny(host, dirPath, err);
    return [];
  }
}

const SLUGIFIED_INTERNAL_DIR_RE =
  /(?:^|-)(?:\.assetiweave|agent-executions|agent-runs|agent-runtimes|smoke_workspace|\.system_generated|test-scratch|execution-scratch|assetiweave-probe)(?:-|$)/i;

export function isInternalExecutionDirName(name) {
  const normalized = String(name ?? "").trim().toLowerCase();
  if (!normalized) return false;
  return INTERNAL_DIR_NAMES.has(normalized) || SLUGIFIED_INTERNAL_DIR_RE.test(normalized);
}

export function isInternalExecutionPath(host, targetPath) {
  if (!targetPath || typeof targetPath !== "string") return false;
  if (host?.path?.isInternalExecutionPath?.(targetPath)) return true;
  const norm = targetPath.replace(/\\/g, "/").toLowerCase();
  return norm.includes("/.assetiweave/") || norm.endsWith("/.assetiweave");
}

export function readStableJsonlLines(host, filePath) {
  const lines = [];
  let bytes = 0;
  host.fs.forEachJsonlLine(filePath, (line) => {
    lines.push(line);
    bytes += line.length + 1;
  });
  const st = safeStat(host, filePath);
  const versionToken = host.sha256(`${filePath}\0${st?.size ?? bytes}\0${st?.mtimeMs ?? 0}`);
  return { lines, versionToken, stat: st };
}

export function fileVersionToken(host, filePath, stat = null) {
  const st = stat ?? safeStat(host, filePath);
  return host.sha256(`${filePath}\0${st?.size ?? 0}\0${st?.mtimeMs ?? 0}`);
}

export function readFirstFileLines(host, filePath, maxLines = 8) {
  const out = [];
  try {
    host.fs.forEachJsonlLine(filePath, (line) => {
      if (out.length >= maxLines) return false;
      out.push(line);
    });
  } catch {}
  return out;
}

export function sanitizeSessionShortTitle(text, maxLength = 36) {
  if (!text) return null;
  let cleaned = String(text).trim();
  cleaned = cleaned.replace(/<(?:user_request|user_query)>([\s\S]*?)<\/(?:user_request|user_query)>/i, "$1");
  cleaned = cleaned.replace(/<\/?(?:user_request|user_query|ADDITIONAL_METADATA|system_information|context|prompt)[^>]*>/gi, " ");
  cleaned = cleaned.replace(/^#+\s+/gm, "");
  cleaned = cleaned.replace(/```[\s\S]*?```/g, " ");
  cleaned = cleaned.replace(/`([^`]+)`/g, "$1");
  cleaned = cleaned.replace(/^\s*[-*+]\s+/gm, "");
  const firstLine = cleaned.split(/\r?\n/).map((line) => line.trim()).find((line) => Boolean(line) && !line.startsWith("<!--")) ?? "";
  if (!firstLine) return null;
  if (firstLine.length <= maxLength) return firstLine;
  return `${firstLine.slice(0, maxLength - 3).trim()}...`;
}

export function extractToolOutputText(rawOutput) {
  if (rawOutput == null) return "";
  if (typeof rawOutput === "string") return rawOutput;
  if (Array.isArray(rawOutput)) {
    return rawOutput
      .map((item) => {
        if (!item) return "";
        if (typeof item === "string") return item;
        const text = item.text || item.content || item.output || "";
        if (typeof text === "string" && text.trim().startsWith("{")) {
          try {
            const parsed = JSON.parse(text);
            if (parsed.type === "present_files_result") {
              const expl = parsed.explanation || parsed.message || "";
              const files = Array.isArray(parsed.files) ? parsed.files.join("\n") : "";
              return [expl, files].filter(Boolean).join("\n");
            }
          } catch {}
        }
        return typeof text === "string" ? text : JSON.stringify(item);
      })
      .filter(Boolean)
      .join("\n");
  }
  if (typeof rawOutput === "object") {
    if (typeof rawOutput.text === "string") return rawOutput.text;
    if (typeof rawOutput.content === "string") return rawOutput.content;
    return JSON.stringify(rawOutput);
  }
  return String(rawOutput);
}

export function extractReasoningText(entry) {
  if (!entry) return null;
  if (Array.isArray(entry.rawContent)) {
    const texts = entry.rawContent
      .filter((c) => c && (c.type === "reasoning_text" || c.type === "thinking" || c.text))
      .map((c) => c.text || c.thinking || "")
      .filter(Boolean);
    if (texts.length) return texts.join("\n\n");
  }
  if (Array.isArray(entry.content)) {
    const texts = entry.content
      .filter((c) => c && (c.type === "reasoning" || c.type === "thinking" || c.text))
      .map((c) => c.text || c.thinking || "")
      .filter(Boolean);
    if (texts.length) return texts.join("\n\n");
  }
  if (Array.isArray(entry.summary)) {
    const texts = entry.summary
      .filter((c) => c && typeof c.text === "string" && c.text.trim())
      .map((c) => c.text.trim());
    if (texts.length) return texts.join("\n\n");
  }
  if (typeof entry.text === "string" && entry.text.trim()) return entry.text.trim();
  return null;
}

export function extractUserContentText(entry) {
  if (!entry) return "";
  if (typeof entry.content === "string") return entry.content;
  if (Array.isArray(entry.content)) {
    return entry.content
      .map((c) => (typeof c === "string" ? c : c?.text || c?.content || ""))
      .join("");
  }
  if (typeof entry.text === "string") return entry.text;
  return "";
}

export function extractUserPrompt(text) {
  if (!text || typeof text !== "string") return "";
  const queryMatch = text.match(/<user_query>([\s\S]*?)<\/user_query>/i);
  if (queryMatch) return queryMatch[1].trim();
  return text
    .replace(/<system-reminder[\s\S]*?<\/system-reminder>/gi, "")
    .replace(/<user-context[\s\S]*?<\/user-context>/gi, "")
    .replace(/<command-name>[\s\S]*?<\/command-name>/gi, "")
    .replace(/<local-command-stdout>[\s\S]*?<\/local-command-stdout>/gi, "")
    .trim();
}

export function innerTagText(text, tag) {
  const match = String(text ?? "").match(new RegExp(`<${tag}[^>]*>([\\s\\S]*?)<\\/${tag}>`, "i"));
  return match ? match[1].trim() : null;
}

function parseTagAttrs(rawAttrText) {
  const attrs = {};
  const attrRe = /([a-zA-Z_][\w-]*)\s*=\s*(?:"([^"]*)"|'([^']*)')/g;
  let match;
  while ((match = attrRe.exec(rawAttrText || ""))) {
    attrs[match[1]] = match[2] ?? match[3] ?? "";
  }
  return attrs;
}

function readOpenTagAttribute(raw, attribute) {
  const match = String(raw ?? "").match(new RegExp(`\\b${attribute}\\s*=\\s*(?:"([^"]*)"|'([^']*)')`, "i"));
  return (match?.[1] ?? match?.[2] ?? "").replace(/\s+/g, " ").trim();
}

function truncateTitle(text, fallback) {
  const cleaned = String(text ?? "").replace(/\s+/g, " ").trim();
  if (!cleaned) return fallback;
  return cleaned.length <= 80 ? cleaned : `${cleaned.slice(0, 77).trim()}...`;
}

/** CodeBuddy-specific `teammate-message` title derivation hook (ADR-0030: lives in driver). */
export function teammateMessageTitle(raw, attrs, fallback = null) {
  const summary = String(attrs?.summary ?? readOpenTagAttribute(raw, "summary") ?? "").trim();
  const teammateId = String(attrs?.teammate_id ?? readOpenTagAttribute(raw, "teammate_id") ?? "").trim();
  if (summary) {
    const combined = teammateId && teammateId !== "system" ? `${teammateId}: ${summary}` : summary;
    return truncateTitle(combined, fallback);
  }
  return fallback;
}

function matchWireRule(wire) {
  for (const rule of profile.wireRules || []) {
    const entries = Object.entries(rule.match || {});
    if (entries.every(([k, v]) => wire?.[k] === v)) return rule;
  }
  return null;
}

function dispositionFor(rule, fsmState) {
  if (!rule) return null;
  if (fsmState === "idle") return rule.whenIdle ?? null;
  if (fsmState === "active_unanswered") return rule.whenUnanswered ?? null;
  return rule.whenAnswered ?? null;
}

function stripTagsBySet(raw, tagSet) {
  const kept = [];
  const extracted = [];
  const lowerRaw = raw.toLowerCase();
  let cursor = 0;
  const openRe = /<([a-zA-Z][\w-]*)(\s[^>]*)?>/g;
  while (cursor < raw.length) {
    openRe.lastIndex = cursor;
    const match = openRe.exec(raw);
    if (!match) {
      kept.push(raw.slice(cursor));
      break;
    }
    const tag = match[1].toLowerCase();
    const closeToken = `</${tag}>`;
    const closeIdx = lowerRaw.indexOf(closeToken, openRe.lastIndex);
    if (closeIdx < 0) {
      kept.push(raw.slice(cursor, openRe.lastIndex));
      cursor = openRe.lastIndex;
      continue;
    }
    const endIdx = closeIdx + closeToken.length;
    if (tagSet.has(tag)) {
      kept.push(raw.slice(cursor, match.index));
      extracted.push({
        tag,
        attrs: parseTagAttrs(match[2]),
        raw: raw.slice(match.index, endIdx),
        inner: raw.slice(openRe.lastIndex, closeIdx).trim(),
      });
      cursor = endIdx;
    } else {
      kept.push(raw.slice(cursor, openRe.lastIndex));
      cursor = openRe.lastIndex;
    }
  }
  return { remainder: kept.join("").trim(), extracted };
}

/**
 * Classify a CodeBuddy user message through the driver's declarative `protocol-profile.json`
 * plus its two driver-owned hooks: empty `skipRun` drop and `teammate-message` title derivation.
 */
export function classifyPromptText(rawText, wire = {}, fsmState = "idle") {
  const raw = typeof rawText === "string" ? rawText : "";
  const safeWire = wire && typeof wire === "object" ? wire : {};
  const trimmed = raw.trim();
  const base = {
    prompt: raw,
    promptKind: null,
    promptTag: null,
    envelope: null,
    title: null,
    disposition: "StripAndOpenHumanTurn",
    plane: "human",
    source: "text",
    tag: null,
    attrs: {},
    dropped: false,
  };

  // CodeBuddy-owned empty `skipRun` / `ignored` drop hook.
  if (!trimmed) {
    if (safeWire.skipRun === true || safeWire.ignored === true) {
      return { ...base, dropped: true, disposition: "Drop", plane: "harness", source: "wire" };
    }
    return base;
  }

  const wireRule = matchWireRule(safeWire);
  if (wireRule) {
    const disposition = dispositionFor(wireRule, fsmState) || "AbsorbIntoActiveTurn";
    return {
      ...base,
      prompt: trimmed,
      disposition,
      plane: wireRule.plane || "harness",
      source: "wire",
      dropped: disposition === "Drop",
    };
  }

  for (const reqTag of REQUEST_TAGS) {
    const match = trimmed.match(new RegExp(`<${reqTag}(?:\\s[^>]*)?>([\\s\\S]*?)<\\/${reqTag}>`, "i"));
    if (match?.[1]?.trim()) {
      const env = stripTagsBySet(trimmed, ENVELOPE_TAGS);
      const envelopeText = env.extracted.map((e) => e.raw).join("\n\n").trim() || null;
      return {
        ...base,
        prompt: match[1].trim(),
        envelope: envelopeText,
        source: "profile",
      };
    }
  }

  const allKnownTags = new Set([...ENVELOPE_TAGS, ...SYSTEM_TAGS]);
  const parsed = stripTagsBySet(trimmed, allKnownTags);
  const primaryTag = parsed.extracted.find((item) => !ENVELOPE_TAGS.has(item.tag)) ?? parsed.extracted[0] ?? null;

  if (!parsed.remainder && primaryTag) {
    const tag = primaryTag.tag;
    const envelopeText = !ENVELOPE_TAGS.has(tag)
      ? (parsed.extracted
        .filter((e) => e !== primaryTag && ENVELOPE_TAGS.has(e.tag))
        .map((e) => e.raw)
        .join("\n\n")
        .trim() || null)
      : null;
    const effectiveRaw = !ENVELOPE_TAGS.has(tag) ? primaryTag.raw : trimmed;
    const tagRule = profile.tagDispositions?.[tag];
    if (tagRule) {
      const disposition = dispositionFor(tagRule, fsmState) || "AbsorbIntoActiveTurn";
      const isHarnessAbsorb = tagRule.plane === "harness"
        && (disposition === "AttachToSession" || disposition === "AbsorbIntoActiveTurn");
      const derivedTitle = tag === "teammate-message"
        ? teammateMessageTitle(effectiveRaw, primaryTag.attrs, null)
        : null;
      return {
        ...base,
        prompt: effectiveRaw,
        envelope: envelopeText,
        disposition,
        plane: tagRule.plane || "harness",
        source: "profile",
        tag,
        attrs: primaryTag.attrs,
        dropped: disposition === "Drop",
        promptKind: (disposition === "OpenSystemTurn" || isHarnessAbsorb) ? "system" : null,
        promptTag: tag,
        title: derivedTitle,
      };
    }
    if (ENVELOPE_TAGS.has(tag)) {
      const disposition = fsmState === "idle" ? "AttachToSession" : "AbsorbIntoActiveTurn";
      return {
        ...base,
        prompt: trimmed,
        disposition,
        plane: "harness",
        source: "profile",
        tag,
        attrs: primaryTag.attrs,
        promptKind: "system",
        promptTag: tag,
      };
    }
    if (SYSTEM_TAGS.has(tag)) {
      return {
        ...base,
        prompt: effectiveRaw,
        envelope: envelopeText,
        disposition: "OpenSystemTurn",
        plane: "harness",
        source: "profile",
        tag,
        attrs: primaryTag.attrs,
        promptKind: "system",
        promptTag: tag,
        title: tag === "teammate-message" ? teammateMessageTitle(effectiveRaw, primaryTag.attrs, null) : sanitizeSessionShortTitle(primaryTag.inner || primaryTag.raw),
      };
    }
  }

  if (parsed.extracted.length > 0 && parsed.remainder) {
    const envelopeText = parsed.extracted
      .filter((e) => ENVELOPE_TAGS.has(e.tag))
      .map((e) => e.raw)
      .join("\n\n")
      .trim() || null;
    return {
      ...base,
      prompt: parsed.remainder,
      envelope: envelopeText,
      source: "profile",
    };
  }

  return { ...base, prompt: trimmed };
}

export function buildPromptEnvelopePart(text) {
  if (!text || !String(text).trim()) return null;
  return {
    role: "system",
    kind: "metadata",
    text: String(text).trim(),
    language: null,
    command: null,
    cwd: null,
    status: null,
    exit_code: null,
    command_label: "宿主上下文",
    metadata_json: null,
    content_card: {
      schema_version: 1,
      kind: "prompt_envelope",
      semantic_role: "ambient",
      renderer: "accordion",
    },
  };
}

export function buildAbsorbedProtocolPart({ tag, plane, text, metadata }) {
  const lowered = String(tag ?? "").toLowerCase();
  const body = String(text ?? "").trim();
  const useAccordion = plane === "harness" && (
    ACCORDION_HARNESS_TAGS.has(lowered) || body.length > 240 || body.includes("\n")
  );
  const commandLabel = useAccordion
    ? (ACCORDION_HARNESS_TAGS.has(lowered)
      ? (lowered.includes("summary") ? "上下文摘要" : "宿主上下文")
      : tag)
    : null;
  return {
    role: "system",
    kind: "metadata",
    text: body,
    language: null,
    command: null,
    cwd: null,
    status: null,
    exit_code: null,
    command_label: commandLabel,
    metadata_json: JSON.stringify(compactObject({
      ...metadata,
      type: "protocol_frame",
      tag: tag || "protocol",
      plane: plane || "harness",
    })),
    content_card: {
      schema_version: 1,
      kind: `${ADAPTER_ID}.ambient`,
      semantic_role: "ambient",
      renderer: useAccordion ? "accordion" : "compact_action",
    },
  };
}

export function buildUserTurn({ entry, prompt, turnIndex, promptKind = null, promptTag = null, title = null, envelope = null }) {
  return {
    external_id: entry.id || `turn-${turnIndex}`,
    turn_index: turnIndex,
    user_text: prompt,
    title,
    started_at: entry.timestamp ? new Date(entry.timestamp).toISOString() : null,
    ended_at: null,
    model: null,
    parts: [
      ...(envelope ? [envelope] : []),
      {
        role: "user",
        kind: "text",
        text: prompt,
        language: null,
        command: null,
        cwd: entry.cwd || null,
        status: null,
        exit_code: null,
        source_execution_id: null,
        metadata_json: null,
      },
    ],
    _protocol_classified: true,
    ...(promptKind ? { prompt_kind: promptKind, prompt_tag: promptTag } : {}),
  };
}

export function buildReasoningPart({ text, cwd, sourceType = "reasoning" }) {
  return {
    role: "assistant",
    kind: "text",
    text,
    language: null,
    command: null,
    cwd: cwd || null,
    status: null,
    exit_code: null,
    source_execution_id: null,
    metadata_json: JSON.stringify({ source_type: sourceType }),
    content_card: {
      schema_version: 1,
      kind: `${ADAPTER_ID}.reasoning`,
      semantic_role: "reasoning",
      renderer: "markdown",
    },
  };
}

export function buildAnswerPart({ text, cwd }) {
  return {
    role: "assistant",
    kind: "text",
    text,
    language: null,
    command: null,
    cwd: cwd || null,
    status: null,
    exit_code: null,
    source_execution_id: null,
    metadata_json: null,
    content_card: {
      schema_version: 1,
      kind: `${ADAPTER_ID}.answer`,
      semantic_role: "answer",
      renderer: "markdown",
    },
  };
}

export function extractAssistantMessageParts(entry) {
  const items = Array.isArray(entry.content)
    ? entry.content
    : (typeof entry.content === "string" && entry.content.trim()
        ? [{ type: "output_text", text: entry.content }]
        : (typeof entry.text === "string" && entry.text.trim()
            ? [{ type: "output_text", text: entry.text }]
            : []));

  const parts = [];
  for (const c of items) {
    if (!c) continue;
    if (typeof c === "string") {
      if (c.trim()) parts.push(buildAnswerPart({ text: c.trim(), cwd: entry.cwd }));
      continue;
    }
    if (c.type === "reasoning" || c.type === "thinking") {
      const reasoningText = c.text || c.thinking || "";
      if (reasoningText.trim()) {
        parts.push(buildReasoningPart({ text: reasoningText.trim(), cwd: entry.cwd, sourceType: c.type }));
      }
    } else if (c.type === "text" || c.type === "output_text" || !c.type) {
      const answerText = typeof c.text === "string" ? c.text : (typeof c.content === "string" ? c.content : "");
      if (answerText.trim()) parts.push(buildAnswerPart({ text: answerText, cwd: entry.cwd }));
    }
  }
  return parts;
}
