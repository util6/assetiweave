#!/usr/bin/env node
/**
 * @file OpenCode 会话日志解析适配器 (OpenCode Conversation Adapter)
 * @description 负责读取与解析 OpenCode 本地 SQLite 会话数据库，提取消息、命令执行、
 *              子代理委派与总结差异，并归一化为标准的 Card Contract v1 结构。
 */
import { readFileSync } from "node:fs";
import shellProjector from "./shell-projector.cjs";
import { emit, emitProgress, fail } from "./src/lib/protocol.mjs";
import { finalizeStructuredContentCards } from "./src/domain/content-cards.mjs";
import { createOpencodeHost } from "./src/hosts/opencode/opencode-host.mjs";

const { projectCommandParts, SHELL_PROJECTOR_VERSION } = shellProjector;

process.stdout.on("error", (err) => {
  if (err.code === "EPIPE") process.exit(0);
});

const input = JSON.parse(readFileSync(0, "utf8") || "{}");
const host = createOpencodeHost();

try {
  if (input.method === "project_command_parts") {
    const projections = projectCommandParts(input.params?.parts ?? input.params?.command_parts);
    for (const projection of projections) emit("item", { item: { kind: "command_projection", ...projection } });
    emit("complete", { item: { projection_count: projections.length, projector_version: SHELL_PROJECTOR_VERSION } });
  } else if (input.method === "probe") {
    emit("complete", { item: { session_count: 0 } });
  } else if (input.method === "list_sessions") {
    emitProgress({ stage: "reading", operation: "list_sessions" });
    const descriptors = host.listSessions(input.source?.location ?? null);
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
    const sessions = host.readSession({
      sourceLocation: input.source?.location ?? null,
      sessionId: input.params?.session_id ?? null,
    });
    for (let i = 0; i < sessions.length; i += 1) {
      const session = sessions[i];
      emitProgress({
        stage: "reading",
        operation: "read_session",
        current: i + 1,
        total: sessions.length,
        path: session.external_id,
      });
      emit("item", { item: { kind: "session", session: finalizeStructuredContentCards(session) } });
    }
    emit("complete", { item: { session_count: sessions.length } });
  } else {
    fail(`unsupported method: ${input.method}`);
  }
} catch (error) {
  fail(error instanceof Error ? error.message : String(error));
}
