#!/usr/bin/env node
/**
 * ZCode 会话解析适配器 (ZCode Conversation Adapter).
 *
 * 负责读取、解析及转换 ZCode 本地 SQLite 数据库与 JSON 会话记录为 AssetIWeave 标准会话和内容卡片。
 */
import { readFileSync } from "node:fs";
import shellProjector from "./shell-projector.cjs";
import { emit, fail } from "./src/lib/protocol.mjs";
import { createZcodeHost } from "./src/hosts/zcode/zcode-host.mjs";

const { projectCommandParts, SHELL_PROJECTOR_VERSION } = shellProjector;

process.stdout.on("error", (err) => {
  if (err.code === "EPIPE") process.exit(0);
});

const host = createZcodeHost();

function main() {
  try {
    const raw = readFileSync(0, "utf8").trim();
    if (!raw) {
      throw new Error("adapter request must be a JSON object");
    }
    const request = JSON.parse(raw);
    if (!request || typeof request !== "object" || Array.isArray(request)) {
      throw new Error("adapter request must be a JSON object");
    }
    if (request.method === "project_command_parts") {
      const projections = projectCommandParts(request.params?.parts ?? request.params?.command_parts);
      for (const projection of projections) {
        emit({ type: "item", item: { kind: "command_projection", ...projection } });
      }
      emit({ type: "complete", item: { projection_count: projections.length, projector_version: SHELL_PROJECTOR_VERSION } });
    } else {
      host.run(request);
    }
  } catch (error) {
    fail(error);
  }
}

main();
