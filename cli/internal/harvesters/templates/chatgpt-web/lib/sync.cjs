/**
 * @file sync.cjs — HTTP / CDP 共用的增量同步主流程。
 *
 * 输入的是「已认证的抓取能力」回调，因此 L1/L2/L3 只在取数与凭据回写方式上不同。
 */
"use strict";

const { buildSession } = require("./normalize.cjs");
const {
  loadCachedSessions,
  indexById,
  selectIncremental,
  mergeSessions,
  maxUpdatedAt,
  writeSessions,
} = require("./cache.cjs");
const { resolveUserAgent } = require("./site.cjs");

function emitProgress(sdk, stage, message, current, total) {
  sdk.emitProgress({ stage, message, current, total });
}

async function runSyncFlow({ sdk, workDir, baseUrl, credentials, auth, cursor, listConversations, fetchConversation, collectCredentials }) {
  if (auth.identity) sdk.emitIdentity(auth.identity);

  emitProgress(sdk, "harvest", "listing conversations");
  const listed = await listConversations(auth.accessToken);
  const items = Array.isArray(listed.items) ? listed.items : [];
  emitProgress(sdk, "harvest", `listed ${items.length} conversations`, 0, items.length);

  const cached = loadCachedSessions(workDir);
  const cachedById = indexById(cached);
  const watermark =
    cursor && typeof cursor.updated_at === "string" ? cursor.updated_at : null;
  const { pending, unchanged } = selectIncremental(items, cachedById, watermark);
  emitProgress(
    sdk,
    "harvest",
    `fetching ${pending.length} changed conversations (${unchanged.size} unchanged)`,
    0,
    pending.length
  );

  const refreshedById = new Map();
  let failures = 0;
  for (let index = 0; index < pending.length; index += 1) {
    const entry = pending[index];
    try {
      const snapshot = await fetchConversation(entry.id, auth.accessToken);
      const session = buildSession(entry.item, snapshot, baseUrl);
      if (session) refreshedById.set(entry.id, session);
      else failures += 1;
    } catch (error) {
      if (error && error.code === "auth_required") throw error;
      failures += 1;
    }
    emitProgress(
      sdk,
      "harvest",
      `synced ${entry.id}`,
      index + 1,
      pending.length
    );
  }

  const sessions = mergeSessions(items, cachedById, refreshedById);
  const sessionsFile = writeSessions(workDir, sessions);

  let cookies = auth.cookies || [];
  if (typeof collectCredentials === "function") {
    try {
      const fresh = await collectCredentials();
      if (Array.isArray(fresh) && fresh.length > 0) cookies = fresh;
    } catch {
      // Falling back to the snapshot cookies is safer than failing a completed sync.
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
      changed_sessions: refreshedById.size,
      detail_failures: failures,
    },
    sessionCount: sessions.length,
    changedCount: refreshedById.size,
    failures,
  };
}

module.exports = { runSyncFlow };
