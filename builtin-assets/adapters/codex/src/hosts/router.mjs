import { dedupeNativeRoots, buildNativeIndex, expandClaimedWithSubagents } from "./t3code/native-index.mjs";
import { discoverCodexHomes } from "./t3code/instances.mjs";
import { defaultCodexHome, isDefaultCodexScope, resolveDefaultT3Source, resolveT3SourceFromLocation } from "./t3code/source.mjs";
import { loadClaimedNativeIds } from "./t3code/claim.mjs";
import { loadCodexUserMessages } from "./t3code/thread-query.mjs";
import {
  listT3CodeDescriptors,
  parseT3CodeExternalId,
  readAllT3CodeThreads,
  readT3CodeThread,
} from "./t3code/t3code-host.mjs";
import { listSessions as listNativeSessions } from "./codex/sqlite-threads.mjs";
import { readNativeSession } from "./codex/native-host.mjs";

function t3LookupRoots(source) {
  const homes = [defaultCodexHome()];
  if (source?.stateRoot) {
    for (const instance of discoverCodexHomes(source.stateRoot)) homes.push(instance.home);
  }
  return dedupeNativeRoots(homes);
}

function resolveSources(sourceLocation) {
  const explicit = sourceLocation ? resolveT3SourceFromLocation(sourceLocation) : null;
  const defaultScope = isDefaultCodexScope(sourceLocation);
  const t3Source = explicit ?? (defaultScope ? resolveDefaultT3Source() : null);
  return { explicit, defaultScope, t3Source, exclusiveT3: Boolean(explicit) };
}

function uniqueSessionAppend(target, seen, sessions) {
  for (const session of sessions) {
    if (!session) continue;
    if (seen.has(session.external_id)) continue;
    seen.add(session.external_id);
    target.push(session);
  }
  return target;
}

/**
 * 列举会话：默认原生作用域聚合「默认 CODEX_HOME + T3 实例多账号目录 + T3 缝合宿主」，
 * 显式指向 T3 状态目录/数据库时独占路由，其余自定义目录严格只走原生扫描。
 */
export function listSessions(sourceLocation = null) {
  const { defaultScope, t3Source, exclusiveT3 } = resolveSources(sourceLocation);

  if (exclusiveT3) {
    const index = buildNativeIndex(t3LookupRoots(t3Source));
    return listT3CodeDescriptors(t3Source, index);
  }

  const roots = defaultScope
    ? (t3Source ? t3LookupRoots(t3Source) : dedupeNativeRoots([defaultCodexHome()]))
    : (sourceLocation ? dedupeNativeRoots([sourceLocation]) : []);

  let index = { entries: new Map(), roots: [] };
  let claimed = new Set();
  if (t3Source) {
    index = buildNativeIndex(roots);
    claimed = expandClaimedWithSubagents(loadClaimedNativeIds(t3Source.dbPath), index);
  }

  const descriptors = [];
  const seen = new Set();
  const push = (descriptor) => {
    if (!descriptor || seen.has(descriptor.external_id)) return;
    seen.add(descriptor.external_id);
    descriptors.push(descriptor);
  };

  if (t3Source) {
    for (const descriptor of listT3CodeDescriptors(t3Source, index)) push(descriptor);
  }
  for (const root of roots) {
    for (const descriptor of listNativeSessions(root, { claimedNativeIds: claimed })) push(descriptor);
  }
  return descriptors;
}

/**
 * 读取会话：`t3code:*` 走 T3 缝合宿主；原生 ID 走原生森林并跳过认领屏蔽集合；
 * 无 session_id 时按当前作用域全量读取。
 */
export function readSession({ sourceLocation = null, sessionId = null } = {}) {
  const { explicit, defaultScope, t3Source } = resolveSources(sourceLocation);
  const parsedT3 = parseT3CodeExternalId(sessionId);

  if (parsedT3) {
    if (!t3Source) return [];
    const index = buildNativeIndex(t3LookupRoots(t3Source));
    const userMessages = loadCodexUserMessages(t3Source.dbPath, parsedT3.threadId);
    return readT3CodeThread(
      t3Source,
      { threadId: parsedT3.threadId, subagentId: parsedT3.subagentId, userMessages },
      index,
    ).sessions;
  }

  if (explicit) {
    if (sessionId != null) return [];
    const index = buildNativeIndex(t3LookupRoots(t3Source));
    return readAllT3CodeThreads(t3Source, index);
  }

  const roots = defaultScope
    ? (t3Source ? t3LookupRoots(t3Source) : dedupeNativeRoots([defaultCodexHome()]))
    : (sourceLocation ? dedupeNativeRoots([sourceLocation]) : []);

  let index = { entries: new Map(), roots: [] };
  let claimed = new Set();
  if (t3Source) {
    index = buildNativeIndex(roots);
    claimed = expandClaimedWithSubagents(loadClaimedNativeIds(t3Source.dbPath), index);
  }

  if (sessionId != null) {
    for (const root of roots) {
      const sessions = readNativeSession({ sourceLocation: root, sessionId, claimedNativeIds: claimed });
      if (sessions.length > 0) return sessions;
    }
    return [];
  }

  const sessions = [];
  const seen = new Set();
  if (t3Source && defaultScope) {
    uniqueSessionAppend(sessions, seen, readAllT3CodeThreads(t3Source, index));
  }
  for (const root of roots) {
    uniqueSessionAppend(sessions, seen, readNativeSession({ sourceLocation: root, sessionId: null, claimedNativeIds: claimed }));
  }
  return sessions;
}
