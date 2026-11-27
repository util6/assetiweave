#!/usr/bin/env node
/**
 * @file Claude Code 会话日志解析适配器 (Claude Code Conversation Adapter)
 * @description 负责读取与解析 Claude Code JSONL 会话日志与子代理记录，
 *              提取消息、工具调用、推理、用量与内容卡片，并归一化为标准 Card Schema v1 结构；
 *              同时接入 T3 Code 认领屏蔽、多账号目录聚合与多段原生会话缝合。
 */
import { readFileSync } from "node:fs";
import shellProjector from "./shell-projector.cjs";
import { emit, emitProgress, fail } from "./src/lib/protocol.mjs";
import {
  createClaudeCodeHost,
  isNativeFileClaimed,
} from "./src/hosts/claude-code/claude-code-host.mjs";
import { createT3CodeHost } from "./src/hosts/t3code/t3code-host.mjs";
import { aggregateNativeRoots } from "./src/hosts/t3code/instances.mjs";
import {
  isDefaultNativeScope,
  resolveDefaultT3CodeSource,
  resolveT3CodeSourceFromLocation,
} from "./src/hosts/t3code/source-resolve.mjs";

const { projectCommandParts, SHELL_PROJECTOR_VERSION } = shellProjector;

process.stdout.on("error", (err) => {
  if (err.code === "EPIPE") process.exit(0);
});

const input = JSON.parse(readFileSync(0, "utf8") || "{}");
const host = createClaudeCodeHost();
const t3codeHost = createT3CodeHost();
const source = input.source ?? null;
const location = typeof source?.location === "string" && source.location.trim() ? source.location : null;
// 显式指向 T3 状态目录 / SQLite 文件时独占路由；默认原生作用域才双轨并行。
const explicitT3Source = location ? resolveT3CodeSourceFromLocation(location) : null;
const defaultNativeScope = isDefaultNativeScope(source);

function defaultNativeRoots() {
  const t3Source = resolveDefaultT3CodeSource();
  return aggregateNativeRoots(t3Source?.stateRoot ?? null);
}

function claimedNativeIds() {
  try {
    return t3codeHost.claimedNativeIds();
  } catch {
    return new Set();
  }
}

function collectNativeDescriptors(skipNativeIds) {
  if (!defaultNativeScope) return host.listSessions(location);
  return host.listSessions(location, { roots: defaultNativeRoots(), skipNativeIds });
}

function collectT3Descriptors() {
  try {
    return t3codeHost.listSessions({ sourceLocation: explicitT3Source ? location : null });
  } catch {
    // T3 数据库瞬时锁竞争/结构不匹配时静默降级，绝不阻断原生扫描。
    return [];
  }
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
    const skipNativeIds = defaultNativeScope && !explicitT3Source ? claimedNativeIds() : null;
    const descriptors = explicitT3Source
      ? collectT3Descriptors()
      : defaultNativeScope
        ? [...collectNativeDescriptors(skipNativeIds), ...collectT3Descriptors()]
        : collectNativeDescriptors(null);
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
    let skipReason = null;
    if (explicitT3Source || targetIsT3) {
      try {
        const result = t3codeHost.readSession({
          sourceLocation: explicitT3Source ? location : null,
          sessionId,
          sourceLocator,
        });
        sessions = result.sessions;
        skipReason = result.skipReason;
      } catch {
        sessions = [];
        skipReason = "t3code_read_failed";
      }
    } else {
      const skipNativeIds = defaultNativeScope ? claimedNativeIds() : null;
      sessions = host.readSession(
        { sourceLocation: location, sessionId, sourceLocator },
        defaultNativeScope ? { roots: defaultNativeRoots(), skipNativeIds } : {},
      );
      if (sessions.length === 0) {
        if (skipNativeIds?.has(sessionId) || isNativeFileClaimed(sourceLocator, skipNativeIds)) {
          skipReason = "claimed_by_t3code";
        }
      }
    }

    for (let i = 0; i < sessions.length; i += 1) {
      const session = sessions[i];
      emitProgress({
        stage: "reading",
        operation: "read_session",
        current: i + 1,
        total: sessions.length,
        path: session.external_id,
      });
      emit("item", { item: { kind: "session", session } });
    }
    if (sessions.length === 0 && sessionId) {
      emit("item", {
        item: { kind: "session_skipped", external_id: sessionId, reason: skipReason || "no_turns" },
      });
    }
    emit("complete", { item: { session_count: sessions.length } });
  } else {
    fail(`unsupported method: ${input.method}`);
  }
} catch (error) {
  fail(error instanceof Error ? error.message : String(error));
}
