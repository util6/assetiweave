/**
 * @file qwen-sync.cjs — 通义千问增量会话同步
 *
 * 负责 L1 纯 HTTP 分页列表、未变更会话跳过、详情 Round 拉取、归一化与
 * `web_record_sessions` 兼容的 sessions.json 落盘。风控与票据失效仅返回
 * 结构化 failure，由入口决定是上报 need_interactive 还是交互续跑。
 */
"use strict";

const fs = require("node:fs");
const path = require("node:path");
const crypto = require("node:crypto");
const { normalizeRound } = require("./scripts/qwen-normalize.cjs");
const protocol = require("./qwen-protocol.cjs");

const PAGE_SIZE = 100;
const MAX_PAGES = 100;
const SESSIONS_FILE = path.join("output", "normalized", "sessions.json").replace(/\\/g, "/");

function sessionsPath(workDir) {
  return path.join(workDir, SESSIONS_FILE);
}

function loadCachedSessions(workDir) {
  const map = new Map();
  const file = sessionsPath(workDir);
  if (!fs.existsSync(file)) return map;
  try {
    const payload = JSON.parse(fs.readFileSync(file, "utf8"));
    const sessions = Array.isArray(payload && payload.sessions) ? payload.sessions : [];
    for (const session of sessions) {
      const id = protocol.stringValue(session && session.external_id) || protocol.sessionIdOf(session);
      if (id) map.set(id, session);
    }
  } catch {
    // A corrupt cache must never block a fresh sync.
  }
  return map;
}

function writeSessions(workDir, sessions) {
  const file = sessionsPath(workDir);
  fs.mkdirSync(path.dirname(file), { recursive: true, mode: 0o700 });
  fs.writeFileSync(file, `${JSON.stringify({ sessions }, null, 2)}\n`, { mode: 0o600 });
  return file;
}

async function fetchSessionList(sdk, context) {
  const v2 = await fetchSessionListV2(sdk, context);
  if (!v2.fallback) return v2;
  return fetchSessionListV1(sdk, context);
}

async function fetchSessionListV2(sdk, context) {
  const items = [];
  const seen = new Set();
  let cursor = null;
  for (let page = 1; page <= MAX_PAGES; page += 1) {
    const params = protocol.buildCommonParams(context);
    const body = { pageSize: PAGE_SIZE, pageNum: page };
    if (cursor) body.cursor = cursor;
    const response = await protocol.request(sdk, context, {
      method: "POST",
      url: `${context.config.apiBase}/api/v2/session/page/list?${params.toString()}`,
      body,
    });
    const failure = protocol.classifyAuthFailure(response, context.config);
    if (failure) return { failure };
    if ([404, 405, 501].includes(response.status) || !response.json) {
      return { fallback: true };
    }
    if (response.status < 200 || response.status >= 300) {
      return { fallback: true };
    }
    const pageItems = protocol.listContainer(response.json);
    if (pageItems === null) {
      return { fallback: true };
    }
    appendListItems(items, seen, pageItems);
    cursor = protocol.nextCursor(response.json);
    if (pageItems.length < PAGE_SIZE && !cursor) break;
    if (!cursor && !protocol.hasMore(response.json)) break;
  }
  return { items };
}

async function fetchSessionListV1(sdk, context) {
  const items = [];
  const seen = new Set();
  for (let page = 1; page <= MAX_PAGES; page += 1) {
    const params = protocol.buildCommonParams(context, {
      page,
      page_size: PAGE_SIZE,
      return_response_messages: "false",
    });
    const response = await protocol.request(sdk, context, {
      method: "GET",
      url: `${context.config.apiBase}/api/v1/session/list?${params.toString()}`,
    });
    const failure = protocol.classifyAuthFailure(response, context.config);
    if (failure) return { failure };
    if (response.status < 200 || response.status >= 300 || !response.json) {
      return {
        failure: {
          reason: "transient",
          message: `Qwen 会话列表请求失败 (HTTP ${response.status})`,
          target_url: context.config.siteUrl,
        },
      };
    }
    const pageItems = protocol.listContainer(response.json) || [];
    appendListItems(items, seen, pageItems);
    if (pageItems.length < PAGE_SIZE) break;
  }
  return { items };
}

function appendListItems(items, seen, pageItems) {
  for (const item of pageItems) {
    const id = protocol.sessionIdOf(item);
    if (!id || seen.has(id)) continue;
    seen.add(id);
    items.push(item);
  }
}

async function fetchSessionRounds(sdk, context, sessionId) {
  const rounds = [];
  const seen = new Set();
  for (let page = 1; page <= MAX_PAGES; page += 1) {
    const params = protocol.buildCommonParams(context, {
      session_id: sessionId,
      page,
      page_size: PAGE_SIZE,
      return_response_messages: "true",
      event_filter: "all",
    });
    const response = await protocol.request(sdk, context, {
      method: "GET",
      url: `${context.config.apiBase}/api/v1/session/msg/list?${params.toString()}`,
    });
    const failure = protocol.classifyAuthFailure(response, context.config);
    if (failure) return { failure };
    if (response.status < 200 || response.status >= 300 || !response.json) {
      return {
        failure: {
          reason: "transient",
          message: `Qwen 会话详情请求失败 (HTTP ${response.status})`,
          target_url: context.config.siteUrl,
        },
      };
    }
    const pageItems = protocol.listContainer(response.json) || [];
    for (const round of pageItems) {
      const key =
        protocol.sessionIdOf({ id: round && round.req_id }) ||
        crypto.createHash("sha256").update(JSON.stringify(round)).digest("hex");
      if (seen.has(key)) continue;
      seen.add(key);
      rounds.push(round);
    }
    if (pageItems.length < PAGE_SIZE) break;
  }
  return { rounds };
}

async function syncSessions(sdk, context, options) {
  const cached = options.full ? new Map() : loadCachedSessions(options.workDir);
  const diagnostics = [];
  const list = await fetchSessionList(sdk, context);
  if (list.failure) return { failure: list.failure };

  const items = list.items || [];
  const total = items.length;
  const sessions = [];
  for (let index = 0; index < items.length; index += 1) {
    const item = items[index];
    const sessionId = protocol.sessionIdOf(item);
    if (!sessionId) continue;
    const updatedAt = protocol.sessionUpdatedAtOf(item);
    const existing = cached.get(sessionId);
    if (!options.full && canReuseSession(existing, updatedAt)) {
      sessions.push(existing);
      options.progress?.({ stage: "sync", current: index + 1, total, message: "跳过未变更会话" });
      continue;
    }

    let detail;
    try {
      detail = await fetchSessionRounds(sdk, context, sessionId);
    } catch (error) {
      diagnostics.push(`session ${sessionId}: ${error.message}`);
      options.progress?.({ stage: "sync", current: index + 1, total, message: "会话详情失败，已跳过" });
      continue;
    }
    if (detail.failure) {
      if (detail.failure.reason === "transient") {
        diagnostics.push(`session ${sessionId}: ${detail.failure.message}`);
        options.progress?.({ stage: "sync", current: index + 1, total, message: "会话详情失败，已跳过" });
        continue;
      }
      return { failure: detail.failure };
    }

    const turns = [];
    for (const round of (detail.rounds || []).slice().reverse()) {
      const turn = normalizeRound(round, turns.length);
      if (turn) turns.push(turn);
    }
    if (turns.length === 0) {
      options.progress?.({ stage: "sync", current: index + 1, total, message: "空会话已跳过" });
      continue;
    }
    const fingerprint = crypto
      .createHash("sha256")
      .update(
        JSON.stringify({
          sessionId,
          updatedAt: updatedAt || null,
          turns,
        })
      )
      .digest("hex");
    sessions.push({
      external_id: sessionId,
      title: protocol.sessionTitleOf(item) || null,
      project_path: null,
      started_at: protocol.sessionStartedAtOf(item) || null,
      updated_at: updatedAt || null,
      source_locator: context.config.siteUrl,
      source_fingerprint: fingerprint,
      turns,
    });
    options.progress?.({ stage: "sync", current: index + 1, total, message: "已拉取会话" });
  }

  // A run where every changed session failed transiently must not wipe the
  // previously persisted cache with an empty file.
  const persisted =
    sessions.length === 0 && diagnostics.length > 0 && cached.size > 0
      ? Array.from(cached.values())
      : sessions;
  const file = writeSessions(options.workDir, persisted);
  const turnCount = persisted.reduce((sum, session) => sum + (session.turns || []).length, 0);
  return {
    sessions: persisted,
    sessionsFile: file,
    diagnostics,
    cursor: {
      synced_at: new Date().toISOString(),
      session_count: persisted.length,
      turn_count: turnCount,
    },
  };
}

function canReuseSession(session, updatedAt) {
  if (!session || !updatedAt) return false;
  if (String(session.updated_at || "") !== String(updatedAt)) return false;
  return Array.isArray(session.turns) && session.turns.length > 0;
}

module.exports = {
  SESSIONS_FILE,
  loadCachedSessions,
  writeSessions,
  fetchSessionList,
  fetchSessionRounds,
  syncSessions,
};
