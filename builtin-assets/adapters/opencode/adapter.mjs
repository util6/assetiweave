#!/usr/bin/env node
/**
 * @file OpenCode 会话日志解析适配器 (OpenCode Conversation Adapter)
 * @description 负责读取与解析 OpenCode 本地 SQLite 会话数据库，提取消息、命令执行、
 *              子代理委派与总结差异，并归一化为标准的 Card Contract v1 结构。
 */
import { existsSync, readFileSync, statSync } from "node:fs";
import path from "node:path";
import shellProjector from "./shell-projector.cjs";
import { emit, emitProgress, fail } from "./src/lib/protocol.mjs";
import { expandPath } from "./src/lib/paths.mjs";
import { finalizeStructuredContentCards } from "./src/domain/content-cards.mjs";
import { syncChildParentTurnIndices } from "./payload-policy.mjs";
import { createOpencodeHost } from "./src/hosts/opencode/opencode-host.mjs";
import { collectOpencodeDataDbs } from "./src/hosts/t3code/instances.mjs";
import {
  isDefaultNativeScope,
  resolveT3CodeSourceFromLocation,
} from "./src/hosts/t3code/source-resolve.mjs";
import { createT3CodeHost } from "./src/hosts/t3code/t3code-host.mjs";

const { projectCommandParts, SHELL_PROJECTOR_VERSION } = shellProjector;

process.stdout.on("error", (err) => {
  if (err.code === "EPIPE") process.exit(0);
});

const input = JSON.parse(readFileSync(0, "utf8") || "{}");
const host = createOpencodeHost();
const t3codeHost = createT3CodeHost();
const source = input.source ?? null;
const location = typeof source?.location === "string" && source.location.trim() ? source.location : null;
// 显式指向 T3 状态目录 / SQLite 文件时独占路由；默认原生作用域才双轨并行。
const explicitT3Source = location ? resolveT3CodeSourceFromLocation(location) : null;

function resolveNativeDbs() {
  if (location && !isDefaultNativeScope(source)) {
    const resolved = path.resolve(expandPath(location));
    if (!existsSync(resolved)) return [];
    try {
      if (statSync(resolved).isDirectory()) {
        const candidate = path.join(resolved, "opencode.db");
        return existsSync(candidate) ? [candidate] : [];
      }
    } catch {
      return [];
    }
    return [resolved];
  }
  // 默认原生作用域：默认单库 + T3 实例 environment 聚合出的账号数据库（去重后）。
  return collectOpencodeDataDbs(explicitT3Source?.stateRoot ?? null);
}

function claimedNativeIds() {
  if (!isDefaultNativeScope(source)) return new Set();
  try {
    return t3codeHost.claimedNativeIds({ sourceLocation: null });
  } catch {
    return new Set();
  }
}

function collectNativeDescriptors(excludeIds) {
  const descriptors = [];
  const seen = new Set();
  for (const dbPath of resolveNativeDbs()) {
    for (const descriptor of host.listSessions(dbPath, { excludeIds })) {
      const key = `${descriptor.external_id}\u0000${descriptor.source_locator}`;
      if (seen.has(key)) continue;
      seen.add(key);
      descriptors.push(descriptor);
    }
  }
  return descriptors;
}

function readNativeSessions({ sessionId, excludeIds }) {
  const dbPaths = resolveNativeDbs();
  if (sessionId) {
    for (const dbPath of dbPaths) {
      const sessions = host.readSession({ sourceLocation: dbPath, sessionId, excludeIds });
      if (sessions.length > 0) return sessions;
    }
    return [];
  }
  return dbPaths.flatMap((dbPath) => host.readSession({ sourceLocation: dbPath, excludeIds }));
}

try {
  if (input.method === "project_command_parts") {
    const projections = projectCommandParts(input.params?.parts ?? input.params?.command_parts);
    for (const projection of projections) emit("item", { item: { kind: "command_projection", ...projection } });
    emit("complete", { item: { projection_count: projections.length, projector_version: SHELL_PROJECTOR_VERSION } });
  } else if (input.method === "probe") {
    emit("complete", { item: { session_count: 0 } });
  } else if (input.method === "list_sessions") {
    emitProgress({ stage: "reading", operation: "list_sessions" });
    let descriptors;
    if (explicitT3Source) {
      try {
        descriptors = t3codeHost.listSessions({ sourceLocation: location });
      } catch {
        descriptors = [];
      }
    } else if (isDefaultNativeScope(source)) {
      const excludeIds = claimedNativeIds();
      let t3Descriptors = [];
      try {
        t3Descriptors = t3codeHost.listSessions({ sourceLocation: null });
      } catch {
        // T3 数据库瞬时锁竞争/结构不匹配时静默降级，绝不阻断原生扫描。
        t3Descriptors = [];
      }
      descriptors = [...collectNativeDescriptors(excludeIds), ...t3Descriptors];
    } else {
      descriptors = collectNativeDescriptors(new Set());
    }
    for (let i = 0; i < descriptors.length; i += 1) {
      const descriptor = descriptors[i];
      if (i === 0 || i === descriptors.length - 1 || (i + 1) % 10 === 0) {
        emitProgress({
          stage: "reading",
          operation: "list_sessions",
          current: i + 1,
          total: descriptors.length,
          path: descriptor.external_id,
        });
      }
      emit("item", { item: { kind: "session_descriptor", ...descriptor } });
    }
    emit("complete", { item: { session_count: descriptors.length, snapshot_complete: true } });
  } else if (input.method === "read_session") {
    emitProgress({ stage: "reading", operation: "read_session" });
    const sessionId = input.params?.session_id ?? null;
    const sourceLocator = input.params?.source_locator ?? null;
    const targetIsT3 = (typeof sessionId === "string" && sessionId.startsWith("t3code:"))
      || (typeof sourceLocator === "string" && sourceLocator.startsWith("t3code://"));
    let sessions;
    if (explicitT3Source || targetIsT3) {
      try {
        sessions = t3codeHost.readSession({
          sourceLocation: explicitT3Source ? location : null,
          sessionId,
          sourceLocator,
        });
      } catch {
        sessions = [];
      }
    } else {
      sessions = readNativeSessions({ sessionId, excludeIds: claimedNativeIds() });
    }
    const finalizedSessions = syncChildParentTurnIndices(
      sessions.map((session) => finalizeStructuredContentCards(session)),
    );
    for (let i = 0; i < finalizedSessions.length; i += 1) {
      const session = finalizedSessions[i];
      emitProgress({
        stage: "reading",
        operation: "read_session",
        current: i + 1,
        total: finalizedSessions.length,
        path: session.external_id,
      });
      emit("item", { item: { kind: "session", session } });
    }
    emit("complete", { item: { session_count: finalizedSessions.length } });
  } else {
    fail(`unsupported method: ${input.method}`);
  }
} catch (error) {
  fail(error instanceof Error ? error.message : String(error));
}
