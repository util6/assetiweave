/**
 * @file cache.cjs — 增量水位缓存（work_dir/sessions.json）与 Session 合并。
 *
 * `sessions.json` 同时是 v1 适配器的读取契约与 v2 增量缓存，避免重复抓取未变更会话。
 */
"use strict";

const fs = require("node:fs");
const path = require("node:path");
const { timestamp } = require("./normalize.cjs");

const SESSIONS_FILE = "sessions.json";

function cachePath(workDir) {
  return path.join(workDir, SESSIONS_FILE);
}

function loadCachedSessions(workDir) {
  try {
    const raw = fs.readFileSync(cachePath(workDir), "utf8");
    const parsed = JSON.parse(raw);
    if (parsed && Array.isArray(parsed.sessions)) return parsed.sessions;
    if (Array.isArray(parsed)) return parsed;
  } catch {
    // Missing or partially written cache simply means a full first pass.
  }
  return [];
}

function indexById(sessions) {
  const map = new Map();
  for (const session of Array.isArray(sessions) ? sessions : []) {
    const id = session && typeof session.external_id === "string" ? session.external_id.trim() : "";
    if (id) map.set(id, session);
  }
  return map;
}

function itemUpdatedAt(item) {
  return timestamp(item && item.update_time);
}

/**
 * 对比列表中每条会话的更新时间与缓存水位，未变更会话不再拉取详情。
 */
function selectIncremental(items, cachedById, watermark) {
  const pending = [];
  const unchanged = new Set();
  const seen = new Set();
  for (const item of Array.isArray(items) ? items : []) {
    const id = item && typeof item.id === "string" ? item.id.trim() : "";
    if (!id || seen.has(id)) continue;
    seen.add(id);
    const cached = cachedById.get(id);
    const updatedAt = itemUpdatedAt(item);
    if (cached && cached.updated_at && updatedAt && cached.updated_at === updatedAt) {
      unchanged.add(id);
      continue;
    }
    if (!cached && watermark && updatedAt && updatedAt <= watermark) {
      unchanged.add(id);
      continue;
    }
    pending.push({ item, id, updatedAt });
  }
  return { pending, unchanged };
}

/**
 * 按列表顺序合并「本次新抓取」与「缓存未变更」的会话，保持既有输出顺序与完整度。
 */
function mergeSessions(items, cachedById, refreshedById) {
  const sessions = [];
  const seen = new Set();
  for (const item of Array.isArray(items) ? items : []) {
    const id = item && typeof item.id === "string" ? item.id.trim() : "";
    if (!id || seen.has(id)) continue;
    seen.add(id);
    const refreshed = refreshedById.get(id);
    if (refreshed) {
      sessions.push(refreshed);
      continue;
    }
    const cached = cachedById.get(id);
    if (cached) sessions.push(cached);
  }
  return sessions;
}

function maxUpdatedAt(sessions) {
  let max = null;
  for (const session of Array.isArray(sessions) ? sessions : []) {
    const value = session && typeof session.updated_at === "string" ? session.updated_at : null;
    if (!value) continue;
    if (!max || value > max) max = value;
  }
  return max;
}

function writeSessions(workDir, sessions) {
  fs.mkdirSync(workDir, { recursive: true, mode: 0o700 });
  const payload = { sessions: Array.isArray(sessions) ? sessions : [] };
  fs.writeFileSync(cachePath(workDir), `${JSON.stringify(payload, null, 2)}\n`, { mode: 0o600 });
  return SESSIONS_FILE;
}

module.exports = {
  SESSIONS_FILE,
  loadCachedSessions,
  indexById,
  selectIncremental,
  mergeSessions,
  maxUpdatedAt,
  writeSessions,
};
