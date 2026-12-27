/**
 * @file Unified Web companion wrapper (`kind: "wrapper"`).
 * Uses `host.fs.streamJsonArrayItems` for safe root `"sessions"` streaming and delegates
 * ALL terminal cleanup, diff splitting, skill mentions, text budgets, and policy
 * fingerprinting to the single shared `cleaning/` core pipeline.
 */

export const CONTENT_CARD_SCHEMA = "web-content-cards-v8";

function joinPath(dir, name) {
  const clean = String(dir || "").replace(/[\\/]+$/, "");
  return clean ? `${clean}/${name}` : name;
}

function dirnameOf(filePath) {
  const unified = String(filePath || "").replace(/\\/g, "/").replace(/\/+$/, "");
  const idx = unified.lastIndexOf("/");
  return idx >= 0 ? unified.slice(0, idx) || "/" : ".";
}

function fileExists(host, filePath) {
  try {
    const st = host.fs.stat(filePath);
    return Boolean(st && st.isFile);
  } catch {
    return false;
  }
}

export function resolveSessionsPath(host, location) {
  const raw = String(location || ".").trim();
  const base = host.path.normalize(host.path.expandHome(raw));
  if (fileExists(host, base) && /\.json$/i.test(base)) {
    return base;
  }
  const candidates = [
    joinPath(base, "sessions.json"),
    joinPath(base, "normalized/sessions.json"),
    joinPath(base, "output/normalized/sessions.json"),
  ];
  if (/\/normalized$/i.test(base) && !/\/output\/normalized$/i.test(base)) {
    candidates.push(joinPath(dirnameOf(base), "output/normalized/sessions.json"));
  }
  if (/\/output\/normalized$/i.test(base)) {
    candidates.push(joinPath(dirnameOf(dirnameOf(base)), "normalized/sessions.json"));
  }
  for (const candidate of candidates) {
    if (fileExists(host, candidate)) return candidate;
  }
  return candidates[0];
}

function trimmed(value) {
  return typeof value === "string" ? value.trim() : "";
}

function parseMetaObject(raw) {
  if (!raw || typeof raw !== "string" || !raw.trim()) return {};
  try {
    const parsed = JSON.parse(raw);
    return parsed && typeof parsed === "object" && !Array.isArray(parsed) ? parsed : {};
  } catch {
    return {};
  }
}

function inferContentCard(part) {
  const kind = trimmed(part?.kind || "text");
  const role = trimmed(part?.role || "assistant");
  const language = trimmed(part?.language);
  if (kind === "code_block") return language ? { type: "code", language } : { type: "code" };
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
  if (card.type === "result") {
    return ["markdown", "json"].includes(card.format) ? card.format : "terminal_output";
  }
  if (["markdown", "plain", "json"].includes(card.format)) return card.format;
  if (card.type === "answer") return "markdown";
  return "plain";
}

function ensureRawCardStub(part, adapterId) {
  if (!part || typeof part !== "object") return;
  const metadata = parseMetaObject(part.metadata_json);
  const legacyCard = metadata.content_card || metadata.contentCard;
  const isFileChange = trimmed(part.kind) === "file_change" ||
    legacyCard?.type === "file-change" ||
    legacyCard?.format === "diff" ||
    part.content_card?.renderer === "diff";
  if (isFileChange) {
    part.kind = "file_change";
    part.content_card = {
      schema_version: 1,
      kind: `${adapterId}.file-change`,
      renderer: "diff",
    };
    return;
  }
  if (part.content_card) return;
  const card = legacyCard && typeof legacyCard === "object" && typeof legacyCard.type === "string"
    ? legacyCard
    : inferContentCard(part);
  if (card) {
    part.content_card = {
      schema_version: 1,
      kind: `${adapterId}.${card.type}`,
      renderer: structuredCardRenderer(card),
    };
  }
}

export function baseSessionVersionToken(session, rawFingerprint) {
  return [
    CONTENT_CARD_SCHEMA,
    session.external_id || "",
    session.updated_at || "",
    rawFingerprint || "",
  ].join(":");
}

function prepareRawWebSession(raw, adapterId) {
  if (!raw || typeof raw !== "object") return null;
  const rawFingerprint = typeof raw.source_fingerprint === "string" ? raw.source_fingerprint : "";
  const turns = Array.isArray(raw.turns) ? raw.turns : [];
  const visibleTurns = turns
    .filter((turn) => Array.isArray(turn?.parts) && turn.parts.length > 0)
    .map((turn, index) => ({ ...turn, turn_index: index }));
  if (visibleTurns.length === 0) return null;

  for (const turn of visibleTurns) {
    for (const part of turn.parts) {
      ensureRawCardStub(part, adapterId);
    }
  }
  return {
    ...raw,
    turns: visibleTurns,
    source_fingerprint: baseSessionVersionToken(raw, rawFingerprint),
  };
}

function forEachRawSession(host, sessionsPath, visitor) {
  host.fs.streamJsonArrayItems(sessionsPath, (item) => visitor(item), "sessions");
}

function readTargetAdapterId(fallback, context) {
  return context?.target_driver_id || context?.adapter_id || fallback;
}

export function probe(_host, _context) {
  return { ok: true };
}

export function collectClaimedNativeIds() {
  return [];
}

export function listSessions(host, source, _delegate, context) {
  const adapterId = readTargetAdapterId("web", context);
  const location = source?.location || ".";
  const sessionsPath = resolveSessionsPath(host, location);
  if (!fileExists(host, sessionsPath)) {
    throw new Error(`failed to read normalized sessions: ${sessionsPath}: file not found`);
  }
  host.progress({ stage: "reading", operation: "list_sessions" });

  const descriptors = [];
  let count = 0;
  forEachRawSession(host, sessionsPath, (raw) => {
    const session = prepareRawWebSession(raw, adapterId);
    if (!session) return;
    count += 1;
    if (count === 1 || count % 10 === 0) {
      host.progress({
        stage: "reading",
        operation: "list_sessions",
        current: count,
        path: session.external_id,
      });
    }
    descriptors.push({
      external_id: String(session.external_id),
      updated_at: session.updated_at || null,
      source_locator: session.source_locator || null,
      version_token: session.source_fingerprint,
    });
  });

  return {
    descriptors,
    snapshot_complete: true,
    append_policy_fingerprint: true,
  };
}

export function readSession(host, source, params, _delegate, context) {
  const adapterId = readTargetAdapterId("web", context);
  const location = source?.location || ".";
  const sessionsPath = resolveSessionsPath(host, location);
  if (!fileExists(host, sessionsPath)) {
    throw new Error(`failed to read normalized sessions: ${sessionsPath}: file not found`);
  }
  const requestedId = params?.session_id != null ? String(params.session_id) : null;
  host.progress({ stage: "reading", operation: "read_session" });

  const sessions = [];
  let count = 0;
  forEachRawSession(host, sessionsPath, (raw) => {
    if (requestedId !== null && String(raw?.external_id) !== requestedId) {
      return;
    }
    const session = prepareRawWebSession(raw, adapterId);
    if (!session) return requestedId === null ? undefined : false;
    count += 1;
    host.progress({
      stage: "reading",
      operation: "read_session",
      current: count,
      total: requestedId !== null ? 1 : undefined,
      path: session.external_id,
    });
    sessions.push(session);
    if (requestedId !== null) return false;
  });

  return {
    sessions,
    append_policy_fingerprint: true,
  };
}

/**
 * Bind the shared Web wrapper into a thin declarative driver export surface.
 */
export function createWebDriver({ adapterId }) {
  return {
    probe: (host, context) => probe(host, { ...context, adapter_id: adapterId }),
    listSessions: (host, source, context) =>
      listSessions(host, source, null, { ...context, adapter_id: adapterId, target_driver_id: adapterId }),
    readSession: (host, source, params, context) =>
      readSession(host, source, params, null, { ...context, adapter_id: adapterId, target_driver_id: adapterId }),
  };
}
