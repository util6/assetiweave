#!/usr/bin/env node
import { readFileSync } from "node:fs";
import shellProjector from "./shell-projector.cjs";
import { emit, emitProgress, fail } from "./src/lib/protocol.mjs";
import { createHostRegistry } from "./src/hosts/registry.mjs";
import { createNativeHost } from "./src/hosts/native/native-host.mjs";
import { createT3CodeHost } from "./src/hosts/t3code/t3code-host.mjs";
import { createAionUiOverlay } from "./src/hosts/aionui/aionui-overlay.mjs";

const { projectCommandParts, SHELL_PROJECTOR_VERSION } = shellProjector;

const input = JSON.parse(readFileSync(0, "utf8") || "{}");
const registry = createHostRegistry({
  hosts: [createT3CodeHost(), createNativeHost()],
  overlays: [createAionUiOverlay()],
});

try {
  if (input.method === "project_command_parts") {
    const projections = projectCommandParts(input.params?.parts ?? input.params?.command_parts);
    for (const projection of projections) {
      emit("item", { item: { kind: "command_projection", ...projection } });
    }
    emit("complete", {
      item: {
        projection_count: projections.length,
        projector_version: SHELL_PROJECTOR_VERSION,
      },
    });
  } else if (input.method === "list_sessions") {
    registry.listSessions(input);
  } else if (input.method === "probe") {
    emitProgress({ stage: "reading", operation: "probe" });
    registry.listSessions(input);
  } else if (input.method === "read_session") {
    registry.readSession(input);
  } else {
    fail(`unsupported method: ${input.method}`);
  }
} catch (error) {
  fail(error instanceof Error ? error.message : String(error));
}
