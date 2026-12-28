/**
 * @file Standalone AionUI ADE overlay wrapper (`kind: "wrapper"`, `wraps: ["antigravity"]`).
 * Enriches native Antigravity CLI sessions in-place with zero duplicates, filters temp pseudo-workspaces,
 * strips Team Governance prefixes, and strictly preserves `adapter_id = "antigravity"`.
 */
import {
  isAionUiTempWorkspace,
  loadAionUiMetadataIndex,
  resolveAionUiDatabasePath,
} from "./aionui-db.mjs";

const GENERIC_AIONUI_TITLES = new Set(["antigravity", "new chat", "untitled", "untitled session"]);
const SYNTHETIC_WORK_ORDER_PATTERNS = [
  /Consolidate the successful Session Memory/i,
  /\bASSETIWEAVE_ACP_OK\b/,
  /You are an expert cognitive memory extraction agent/i,
  /^You are an expert prompt editor\b/i,
  /^You are translating a technical/i,
  /^Reply with OK only\b/i,
  /^Simple Compliance Test\b/i,
  /^say hello$/i,
  /<user_text>/i,
];

function isSyntheticTitle(text) {
  if (!text || typeof text !== "string") return false;
  const trimmed = text.trim();
  return SYNTHETIC_WORK_ORDER_PATTERNS.some((re) => re.test(trimmed));
}

function shouldPreferAionUiTitle(meta) {
  const title = meta?.title?.trim();
  if (!title) return false;
  if (isSyntheticTitle(title)) return false;
  if (meta.nameSource === "user") return true;
  return !GENERIC_AIONUI_TITLES.has(title.toLowerCase());
}

function sanitizeShortTitle(text, maxLength = 36) {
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

function basenameOf(filePath) {
  const unified = String(filePath ?? "").replace(/\\/g, "/").replace(/\/+$/, "");
  const idx = unified.lastIndexOf("/");
  return idx >= 0 ? unified.slice(idx + 1) : unified;
}

function dirnameOf(filePath) {
  const unified = String(filePath ?? "").replace(/\\/g, "/").replace(/\/+$/, "");
  const idx = unified.lastIndexOf("/");
  return idx >= 0 ? unified.slice(0, idx) || "/" : ".";
}

function joinPath(dir, name) {
  const clean = String(dir ?? "").replace(/[\\/]+$/, "");
  return clean ? `${clean}/${name}` : String(name ?? "");
}

function isDefaultNativeScope(host, source) {
  if (source?.kind && source.kind !== "live") return false;
  const rawLocation = typeof source?.location === "string" ? source.location.trim() : "";
  if (!rawLocation) return true;
  if (typeof source?.config?.aionui_home === "string" && source.config.aionui_home.trim()) {
    return true;
  }
  let resolved = host.path.normalize(host.path.expandHome(rawLocation));
  const base = basenameOf(resolved);
  if (base === "brain" || base === "conversations") {
    resolved = dirnameOf(resolved);
  }
  const geminiRoot = host.path.normalize(host.path.expandHome("~/.gemini"));
  return (
    resolved === geminiRoot
    || resolved === joinPath(geminiRoot, "antigravity")
    || resolved === joinPath(geminiRoot, "antigravity-cli")
    || resolved === joinPath(geminiRoot, "antigravity-ide")
    || resolved === joinPath(geminiRoot, "antigravity-acp")
  );
}

export function stripTeamGovernancePrefix(text) {
  if (!text || typeof text !== "string") return text;
  const trimmed = text.trim();
  if (!/^##\s*Team Governance\b/i.test(trimmed) && !/#\s*You are a Team Member\b/i.test(trimmed)) {
    return text;
  }

  const newMessagesMatch = trimmed.match(/##\s*New Messages\s*\r?\n+([\s\S]*?)(?:\r?\n+##\s*Current Task Board Summary|\r?\n+You are \*\*[^*]+\*\* \(role:\s*teammate\)|$)/i);
  const proceedTailMatch = trimmed.match(/You are \*\*[^*]+\*\* \(role:\s*teammate\)\.\s*Proceed with your work\.\s*([\s\S]*)$/i);
  const parts = [];
  if (newMessagesMatch?.[1]?.trim()) {
    parts.push(newMessagesMatch[1].trim());
  }
  if (proceedTailMatch?.[1]?.trim()) {
    parts.push(proceedTailMatch[1].trim());
  }
  if (parts.length > 0) {
    return parts.join("\n\n").trim();
  }

  const fallbackMatch = trimmed.match(/Proceed with your work\.\s*([\s\S]*)$/i);
  if (fallbackMatch?.[1]?.trim()) {
    return fallbackMatch[1].trim();
  }

  return "Team teammate session";
}

function executionOriginFor(meta) {
  return meta.isTeamTeammate ? "antigravity-aionui-team" : "antigravity-aionui";
}

function mixVersionToken(host, baseToken, meta) {
  return host.sha256([
    baseToken ?? "",
    "aionui",
    String(meta.updatedAt ?? ""),
    meta.title ?? "",
    meta.realProjectPath ?? "",
    executionOriginFor(meta),
  ].join("\0"));
}

function enhanceSessionInPlace(host, session, meta, targetDriverId) {
  session.adapter_id = targetDriverId;
  session.execution_origin = executionOriginFor(meta);

  if (meta.isTeamTeammate && Array.isArray(session.turns) && session.turns.length > 0) {
    const firstTurn = session.turns[0];
    if (typeof firstTurn?.user_text === "string") {
      firstTurn.user_text = stripTeamGovernancePrefix(firstTurn.user_text);
    }
  }

  if (shouldPreferAionUiTitle(meta)) {
    session.title = meta.title;
  } else if (meta.isTeamTeammate && Array.isArray(session.turns) && session.turns[0]?.user_text) {
    session.title = sanitizeShortTitle(session.turns[0].user_text);
  }

  if (meta.realProjectPath) {
    session.project_path = host.path.toPortable(meta.realProjectPath);
  } else if (session.project_path) {
    const expanded = host.path.expandHome(session.project_path);
    if (isAionUiTempWorkspace(expanded) || isAionUiTempWorkspace(session.project_path)) {
      session.project_path = null;
    }
  }

  session.source_fingerprint = mixVersionToken(host, session.source_fingerprint, meta);
  return session;
}

function normalizeDelegatedBundle(raw) {
  if (!raw) return { root: null, children: [] };
  if (Array.isArray(raw.sessions)) {
    const [first, ...rest] = raw.sessions;
    return { root: first || null, children: rest };
  }
  if (raw.root && typeof raw.root === "object") {
    return {
      root: raw.root,
      children: Array.isArray(raw.children) ? raw.children : [],
    };
  }
  return { root: raw, children: [] };
}

const _activeIndexCache = new Map();

function loadActiveIndex(host, targetDriverId, source) {
  if (targetDriverId !== "antigravity") return new Map();
  if (!isDefaultNativeScope(host, source)) return new Map();
  const dbPath = resolveAionUiDatabasePath(host, source);
  if (!dbPath) return new Map();
  let cacheKey = null;
  try {
    const st = host.fs.stat(dbPath);
    if (st?.isFile) cacheKey = `${dbPath}\0${st.size ?? 0}\0${st.mtimeMs ?? 0}`;
  } catch {}
  if (cacheKey && _activeIndexCache.has(cacheKey)) {
    return _activeIndexCache.get(cacheKey);
  }
  const index = loadAionUiMetadataIndex(host, dbPath);
  if (cacheKey) _activeIndexCache.set(cacheKey, index);
  return index;
}

function otherClaimedSet(context) {
  const list = Array.isArray(context?.other_claimed_native_ids)
    ? context.other_claimed_native_ids
    : [];
  return new Set(list.map((id) => String(id).trim().toLowerCase()).filter(Boolean));
}

export function probe(_host, _context) {
  return { ok: true };
}

export function collectClaimedNativeIds(host, targetDriverId, source) {
  const index = loadActiveIndex(host, targetDriverId, source);
  return [...index.keys()];
}

export function listSessions(host, source, delegate, context) {
  const targetDriverId = context?.target_driver_id || context?.adapter_id || "antigravity";
  const index = loadActiveIndex(host, targetDriverId, source);
  if (index.size === 0) return { descriptors: [], snapshot_complete: false };

  const claimedByOthers = otherClaimedSet(context);
  const descriptors = [];
  for (const [nativeId, meta] of index.entries()) {
    if (claimedByOthers.has(nativeId)) continue;
    if (typeof delegate?.readNativeDescriptor !== "function") continue;
    const baseDesc = delegate.readNativeDescriptor(nativeId, { allowOverlayLookup: true });
    if (!baseDesc || !baseDesc.external_id) continue;
    const updated = { ...baseDesc };
    if (shouldPreferAionUiTitle(meta)) {
      updated.title = meta.title;
    }
    updated.version_token = mixVersionToken(host, baseDesc.version_token, meta);
    descriptors.push(updated);
  }
  return {
    descriptors,
    snapshot_complete: true,
    append_policy_fingerprint: true,
  };
}

export function readSession(host, source, params, delegate, context) {
  const targetDriverId = context?.target_driver_id || context?.adapter_id || "antigravity";
  const index = loadActiveIndex(host, targetDriverId, source);
  if (index.size === 0) return { sessions: [], skipped_sessions: [] };

  const claimedByOthers = otherClaimedSet(context);
  const requestedId = typeof params?.session_id === "string" ? params.session_id.trim() : null;
  if (requestedId) {
    if (requestedId.startsWith("t3code:")) {
      return { sessions: [], skipped_sessions: [] };
    }
    const key = requestedId.toLowerCase();
    const meta = index.get(key);
    if (!meta || claimedByOthers.has(key)) {
      return { sessions: [], skipped_sessions: [] };
    }
    const raw = delegate.readNativeSession(requestedId, {
      sourceLocator: params?.source_locator ?? null,
    });
    const { root, children } = normalizeDelegatedBundle(raw);
    if (!root) {
      return { sessions: [], skipped_sessions: [] };
    }
    enhanceSessionInPlace(host, root, meta, targetDriverId);
    for (const child of children) {
      child.adapter_id = targetDriverId;
    }
    return {
      sessions: [root, ...children],
      skipped_sessions: [],
      append_policy_fingerprint: true,
    };
  }

  const sessions = [];
  const seen = new Set();
  for (const [nativeId, meta] of index.entries()) {
    if (claimedByOthers.has(nativeId)) continue;
    const raw = delegate.readNativeSession(nativeId, {});
    const { root, children } = normalizeDelegatedBundle(raw);
    if (!root) continue;
    enhanceSessionInPlace(host, root, meta, targetDriverId);
    if (!seen.has(root.external_id)) {
      seen.add(root.external_id);
      sessions.push(root);
    }
    for (const child of children) {
      child.adapter_id = targetDriverId;
      if (!seen.has(child.external_id)) {
        seen.add(child.external_id);
        sessions.push(child);
      }
    }
  }
  return {
    sessions,
    skipped_sessions: [],
    append_policy_fingerprint: true,
  };
}
