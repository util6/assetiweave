#!/usr/bin/env node
/**
 * @file OpenAI Codex / Codex App 会话日志解析适配器 (Codex Conversation Adapter)
 * @description 负责读取与解析 Codex 本地 SQLite 数据库 (`state_5.sqlite`) 及 JSONL (`rollout.jsonl`) 会话日志，
 *              提取消息、命令行指令执行（Tool Exec）、Skill 软链接依赖与终端输出，并归一化为标准的 Card Schema v1 结构。
 */
import { readFileSync } from "node:fs";
import shellProjector from "./shell-projector.cjs";
import { emit, emitProgress, fail } from "./src/lib/protocol.mjs";
import { createCodexHost } from "./src/hosts/codex/codex-host.mjs";

const { projectCommandParts, SHELL_PROJECTOR_VERSION } = shellProjector;

process.stdout.on("error", (err) => {
  if (err.code === "EPIPE") process.exit(0);
});

/** 从 Rust 标准输入 (FD 0) 同步读取传入的 JSON 格式 IPC 请求参数 */
const input = JSON.parse(readFileSync(0, "utf8") || "{}");
const host = createCodexHost();

try {
  if (input.method === "project_command_parts") {
    const projections = projectCommandParts(input.params?.parts ?? input.params?.command_parts);
    for (const projection of projections) {
      emit("item", { item: { kind: "command_projection", ...projection } });
    }
    emit("complete", { item: { projection_count: projections.length, projector_version: SHELL_PROJECTOR_VERSION } });
  } else if (input.method === "probe") {
    // 立即向 stdout 发送 complete 信号，表示探针响应成功且会话总数为 0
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
      emit("item", { item: { kind: "session", session } });
    }
    emit("complete", { item: { session_count: sessions.length } });
  } else {
    fail(`unsupported method: ${input.method}`);
  }
} catch (error) {
  fail(error instanceof Error ? error.message : String(error));
}
