#!/usr/bin/env node
/**
 * @file Tencent CodeBuddy 统一会话解析适配器 (CodeBuddy & WorkBuddy Conversation Adapter)
 * @description 统一适配腾讯智能体生态，涵盖 CodeBuddy (CLI) 与 WorkBuddy (GUI)。
 *              自动多根目录探测 (~/.codebuddy 与 ~/.workbuddy)，
 *              读取 JSONL 交互流与 WorkBuddy SQLite 索引库，
 *              规范输出符合 Card Contract v1 的标准化会话。
 */
import { readFileSync } from "node:fs";
import shellProjector from "./shell-projector.cjs";
import { emit, emitProgress, fail } from "./src/lib/protocol.mjs";
import { createCodeBuddyHost } from "./src/hosts/codebuddy/codebuddy-host.mjs";
import { createT3CodeHost } from "./src/hosts/t3code/t3code-host.mjs";
import { isDefaultNativeScope, resolveT3CodeSourceFromLocation } from "./src/hosts/t3code/source-resolve.mjs";

const { projectCommandParts, SHELL_PROJECTOR_VERSION } = shellProjector;

process.stdout.on("error", (err) => {
  if (err.code === "EPIPE") process.exit(0);
});

const input = JSON.parse(readFileSync(0, "utf8") || "{}");
const host = createCodeBuddyHost();
const t3codeHost = createT3CodeHost();
const source = input.source ?? null;
const location = typeof source?.location === "string" && source.location.trim() ? source.location : null;
// 显式指向 T3 状态目录 / SQLite 文件时独占路由；默认原生作用域才双轨并行。
const explicitT3Source = location ? resolveT3CodeSourceFromLocation(location) : null;

function collectNativeDescriptors() {
  return host.listSessions(location);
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
    const descriptors = explicitT3Source
      ? collectT3Descriptors()
      : isDefaultNativeScope(source)
        ? [...collectNativeDescriptors(), ...collectT3Descriptors()]
        : collectNativeDescriptors();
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
      sessions = host.readSession({ sourceLocation: location, sessionId, sourceLocator });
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
    emit("complete", { item: { session_count: sessions.length } });
  } else {
    fail(`unsupported method: ${input.method}`);
  }
} catch (error) {
  fail(error);
}
