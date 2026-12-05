/**
 * @file sync.cjs — Gemini Web 增量会话同步与 sessions.json 落盘（HTTP / CDP 共用）。
 */
"use strict";

const fs = require("node:fs");
const path = require("node:path");
const crypto = require("node:crypto");
const { parseDetailBody } = require("../scripts/gemini-normalize.cjs");
const { originOf, resolveUserAgent } = require("./site.cjs");

const SESSIONS_REL_PATH = path.join("output", "normalized", "sessions.json");

function sessionsFilePath(workDir) {
  return path.join(workDir, SESSIONS_REL_PATH);
}

function loadCachedSessions(workDir) {
  const map = new Map();
  const file = sessionsFilePath(workDir);
  if (!fs.existsSync(file)) return map;
  try {
    const data = JSON.parse(fs.readFileSync(file, "utf8"));
    const list = Array.isArray(data && data.sessions) ? data.sessions : [];
    for (const session of list) {
      if (session && typeof session.external_id === "string" && session.external_id) {
        map.set(session.external_id, session);
      }
    }
  } catch {
    // Corrupted cache must not block fresh sync.
  }
  return map;
}

function writeSessions(workDir, sessions) {
  const file = sessionsFilePath(workDir);
  fs.mkdirSync(path.dirname(file), { recursive: true, mode: 0o700 });
  fs.writeFileSync(file, `${JSON.stringify({ sessions }, null, 2)}\n`, { mode: 0o600 });
  return SESSIONS_REL_PATH.replace(/\\/g, "/");
}

function canReuseCachedSession(existing, updatedAt) {
  if (!existing || !updatedAt) return false;
  if (String(existing.updated_at || "") !== String(updatedAt)) return false;
  return Array.isArray(existing.turns) && existing.turns.length > 0;
}

function buildNormalizedSession(item, detailBody, baseUrl) {
  const turns = parseDetailBody(item.cid, detailBody);
  if (!Array.isArray(turns) || turns.length === 0) return null;
  const origin = originOf(baseUrl);
  return {
    external_id: item.cid,
    title: item.title || null,
    project_path: null,
    started_at: null,
    updated_at: item.updatedAt || null,
    source_locator: `${origin}/app/${encodeURIComponent(item.cid)}`,
    source_fingerprint: crypto
      .createHash("sha256")
      .update(
        JSON.stringify({
          cid: item.cid,
          updatedAt: item.updatedAt || null,
          turns,
        })
      )
      .digest("hex"),
    turns,
  };
}

function maxUpdatedAt(sessions) {
  let latest = null;
  for (const session of sessions) {
    if (session && typeof session.updated_at === "string" && session.updated_at) {
      if (!latest || session.updated_at > latest) {
        latest = session.updated_at;
      }
    }
  }
  return latest;
}

async function runSyncFlow({
  sdk,
  workDir,
  baseUrl,
  credentials,
  auth,
  listConversations,
  fetchConversation,
  collectCredentials,
}) {
  if (auth && auth.identity) {
    sdk.emitIdentity(auth.identity);
  }

  sdk.emitProgress({ stage: "harvest", message: "listing Gemini conversations" });
  const listed = await listConversations();
  const items = Array.isArray(listed && listed.items) ? listed.items : [];
  sdk.emitProgress({
    stage: "harvest",
    message: `listed ${items.length} Gemini conversations`,
    current: 0,
    total: items.length,
  });

  const cachedById = loadCachedSessions(workDir);
  const sessions = [];
  let changedCount = 0;
  let detailFailures = 0;

  for (let index = 0; index < items.length; index += 1) {
    const item = items[index];
    const existing = cachedById.get(item.cid);
    if (canReuseCachedSession(existing, item.updatedAt)) {
      sessions.push(existing);
      sdk.emitProgress({
        stage: "harvest",
        message: `skipped unchanged ${item.cid}`,
        current: index + 1,
        total: items.length,
      });
      continue;
    }

    try {
      const detailBody = await fetchConversation(item.cid);
      const session = detailBody ? buildNormalizedSession(item, detailBody, baseUrl) : null;
      if (session) {
        sessions.push(session);
        changedCount += 1;
      } else {
        detailFailures += 1;
      }
    } catch (error) {
      if (error && error.code === "auth_required") {
        throw error;
      }
      detailFailures += 1;
    }

    sdk.emitProgress({
      stage: "harvest",
      message: `synced ${item.cid}`,
      current: index + 1,
      total: items.length,
    });
  }

  const sessionsFile = writeSessions(workDir, sessions);

  let cookies = (auth && Array.isArray(auth.cookies) ? auth.cookies : []) || [];
  if (typeof collectCredentials === "function") {
    const fresh = await collectCredentials();
    if (Array.isArray(fresh) && fresh.length > 0) {
      cookies = fresh;
    }
  }
  sdk.emitCredentialsUpdated({
    cookies,
    user_agent: resolveUserAgent(credentials),
  });

  return {
    sessions_file: sessionsFile,
    cursor: {
      version: 1,
      updated_at: maxUpdatedAt(sessions),
      listed_sessions: items.length,
      changed_sessions: changedCount,
      detail_failures: detailFailures,
    },
  };
}

module.exports = {
  SESSIONS_REL_PATH,
  loadCachedSessions,
  writeSessions,
  canReuseCachedSession,
  buildNormalizedSession,
  runSyncFlow,
};
