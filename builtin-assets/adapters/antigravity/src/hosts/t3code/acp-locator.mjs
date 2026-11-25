import { existsSync, readdirSync, statSync } from "node:fs";
import path from "node:path";
import { sha256 } from "../../lib/protocol.mjs";
import { isUuidDir } from "../../lib/paths.mjs";
import { hasValidConversationSteps } from "../../lib/sqlite.mjs";
import { findTranscriptFile } from "../../raw/transcript-parser.mjs";
import { readSubagentRegistry } from "../../domain/subagents.mjs";

function locateInAcpRoot(acpRoot, nativeSessionId) {
  if (!acpRoot || !nativeSessionId || !existsSync(acpRoot)) return null;
  const brainDir = path.join(acpRoot, "brain");
  const conversationDir = path.join(brainDir, nativeSessionId);
  const transcriptPath = findTranscriptFile(conversationDir);
  if (transcriptPath) {
    return {
      kind: "transcript",
      acpRoot,
      brainDir,
      conversationDir,
      filePath: transcriptPath,
    };
  }
  const dbPath = path.join(acpRoot, "conversations", `${nativeSessionId}.db`);
  if (existsSync(dbPath) && hasValidConversationSteps(dbPath)) {
    return {
      kind: "db",
      acpRoot,
      brainDir,
      conversationDir: null,
      filePath: dbPath,
    };
  }
  return null;
}

export function createAcpLocator(stateRoot) {
  const providersAntigravityRoot = path.join(stateRoot, "providers", "antigravity");
  let fullScanIndex = null;

  function buildFullScanIndex() {
    if (fullScanIndex !== null) return fullScanIndex;
    fullScanIndex = new Map();
    if (!existsSync(providersAntigravityRoot)) return fullScanIndex;

    let accountDirs = [];
    try {
      accountDirs = readdirSync(providersAntigravityRoot, { withFileTypes: true })
        .filter((entry) => entry.isDirectory())
        .map((entry) => entry.name)
        .sort();
    } catch {
      return fullScanIndex;
    }

    for (const accountName of accountDirs) {
      const acpRoot = path.join(providersAntigravityRoot, accountName, "antigravity-acp");
      if (!existsSync(acpRoot)) continue;

      const brainDir = path.join(acpRoot, "brain");
      if (existsSync(brainDir)) {
        try {
          for (const entry of readdirSync(brainDir, { withFileTypes: true })) {
            if (!entry.isDirectory() || !isUuidDir(entry.name)) continue;
            const id = entry.name.toLowerCase();
            if (fullScanIndex.has(id)) continue;
            const convDir = path.join(brainDir, entry.name);
            const transcriptPath = findTranscriptFile(convDir);
            if (transcriptPath) {
              fullScanIndex.set(id, {
                kind: "transcript",
                acpRoot,
                brainDir,
                conversationDir: convDir,
                filePath: transcriptPath,
              });
            }
          }
        } catch {}
      }

      const convDir = path.join(acpRoot, "conversations");
      if (existsSync(convDir)) {
        try {
          for (const entry of readdirSync(convDir, { withFileTypes: true })) {
            if (!entry.isFile() || !entry.name.endsWith(".db")) continue;
            const id = entry.name.slice(0, -3).toLowerCase();
            if (!isUuidDir(id) || fullScanIndex.has(id)) continue;
            const dbPath = path.join(convDir, entry.name);
            if (hasValidConversationSteps(dbPath)) {
              fullScanIndex.set(id, {
                kind: "db",
                acpRoot,
                brainDir,
                conversationDir: null,
                filePath: dbPath,
              });
            }
          }
        } catch {}
      }
    }
    return fullScanIndex;
  }

  function locateNativeSession(nativeSessionId, providerInstanceId = "antigravity") {
    const normalizedId = String(nativeSessionId ?? "").toLowerCase();
    if (!normalizedId) return null;

    if (providerInstanceId) {
      const directHash = sha256(providerInstanceId);
      const directRoot = path.join(providersAntigravityRoot, directHash, "antigravity-acp");
      const hit = locateInAcpRoot(directRoot, normalizedId);
      if (hit) return hit;
    }

    return buildFullScanIndex().get(normalizedId) ?? null;
  }

  function collectSubagentsForNative(located, visited = new Set(), parentChildId = null) {
    if (!located || located.kind !== "transcript" || !located.conversationDir || !located.brainDir) {
      return [];
    }
    const collected = [];
    const entries = readSubagentRegistry(located.conversationDir);
    for (const entry of entries) {
      const childId = entry.conversationId;
      if (!childId || visited.has(childId)) continue;
      visited.add(childId);
      const childDir = path.join(located.brainDir, childId);
      const childTranscript = findTranscriptFile(childDir);
      if (!childTranscript) continue;
      let stat = null;
      try {
        stat = statSync(childTranscript);
      } catch {}
      collected.push({
        childId,
        parentChildId,
        conversationDir: childDir,
        brainDir: located.brainDir,
        transcriptPath: childTranscript,
        size: stat?.size ?? 0,
        mtimeMs: stat?.mtimeMs ?? 0,
      });
      collected.push(
        ...collectSubagentsForNative(
          { kind: "transcript", brainDir: located.brainDir, conversationDir: childDir },
          visited,
          childId,
        ),
      );
    }
    return collected;
  }

  return {
    locateNativeSession,
    collectSubagentsForNative,
  };
}
