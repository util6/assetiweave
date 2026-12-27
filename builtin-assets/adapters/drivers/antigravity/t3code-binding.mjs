/**
 * @file Declarative T3 Code binding descriptor and two-level ACP session locator for Antigravity.
 * Zero node:* imports, zero copies of wrappers/t3code/.
 */
import {
  dirnameOf,
  hasValidConversationSteps,
  isDefaultNativeScope,
  isUuidDir,
  joinPath,
  normalizeAbsPath,
  safeListDir,
  safeStat,
} from "./lib/helpers.mjs";
import { findTranscriptFile } from "./raw/transcript-parser.mjs";

export const ANTIGRAVITY_T3CODE_BINDING = Object.freeze({
  driverId: "antigravity",
  providerNames: ["antigravity"],
  driverNames: ["antigravity"],
  instanceIds: [],
  homeEnvKeys: [],
});

const T3_DB_NAMES = ["statev2.sqlite", "state.sqlite"];

let rememberedSource = null;

export function rememberActiveSource(source) {
  rememberedSource = source && typeof source === "object" ? source : null;
}

export function getRememberedSource() {
  return rememberedSource;
}

export function resolveExplicitT3StateRoot(host, source) {
  const configured = typeof source?.config?.t3code_home === "string"
    ? source.config.t3code_home.trim()
    : "";
  if (configured) {
    const resolved = normalizeAbsPath(host, configured);
    if (resolved) {
      const st = safeStat(host, resolved);
      if (st?.isFile && /\.(?:sqlite|sqlite3|db)$/i.test(resolved)) {
        return dirnameOf(resolved);
      }
      if (st?.isDir) {
        for (const root of [resolved, joinPath(resolved, "userdata")]) {
          for (const dbName of T3_DB_NAMES) {
            if (safeStat(host, joinPath(root, dbName))?.isFile) {
              return root;
            }
          }
        }
      }
    }
  }

  const location = normalizeAbsPath(host, source?.location);
  if (!location) return null;
  const st = safeStat(host, location);
  if (!st || !st.exists) return null;
  if (st.isFile && /\.(?:sqlite|sqlite3|db)$/i.test(location)) {
    const parent = dirnameOf(location);
    for (const dbName of T3_DB_NAMES) {
      if (safeStat(host, joinPath(parent, dbName))?.isFile) {
        return parent;
      }
    }
    return null;
  }
  if (st.isDir) {
    for (const root of [location, joinPath(location, "userdata")]) {
      for (const dbName of T3_DB_NAMES) {
        if (safeStat(host, joinPath(root, dbName))?.isFile) {
          return root;
        }
      }
    }
  }
  return null;
}

export function resolveT3StateRoot(host, source) {
  const explicit = resolveExplicitT3StateRoot(host, source);
  if (explicit) return explicit;
  if (isDefaultNativeScope(host, source)) {
    return normalizeAbsPath(host, "~/.t3/userdata");
  }
  return null;
}

function locateInAcpRoot(host, acpRoot, nativeSessionId) {
  if (!acpRoot || !nativeSessionId) return null;
  if (!safeStat(host, acpRoot)?.isDir) return null;
  const brainDir = joinPath(acpRoot, "brain");
  const conversationDir = joinPath(brainDir, nativeSessionId);
  const transcriptPath = findTranscriptFile(host, conversationDir);
  if (transcriptPath) {
    return {
      kind: "transcript",
      acpRoot,
      brainDir,
      conversationDir,
      filePath: transcriptPath,
    };
  }
  const dbPath = joinPath(acpRoot, joinPath("conversations", `${nativeSessionId}.db`));
  if (safeStat(host, dbPath)?.isFile && hasValidConversationSteps(host, dbPath)) {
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

export function createAcpLocator(host, stateRoot) {
  const providersAntigravityRoot = joinPath(stateRoot, "providers/antigravity");
  let fullScanIndex = null;

  function buildFullScanIndex() {
    if (fullScanIndex !== null) return fullScanIndex;
    fullScanIndex = new Map();
    if (!safeStat(host, providersAntigravityRoot)?.isDir) return fullScanIndex;

    const accountDirs = safeListDir(host, providersAntigravityRoot)
      .filter((entry) => entry.isDir)
      .map((entry) => entry.name)
      .sort();

    for (const accountName of accountDirs) {
      const acpRoot = joinPath(joinPath(providersAntigravityRoot, accountName), "antigravity-acp");
      if (!safeStat(host, acpRoot)?.isDir) continue;

      const brainDir = joinPath(acpRoot, "brain");
      if (safeStat(host, brainDir)?.isDir) {
        for (const entry of safeListDir(host, brainDir)) {
          if (!entry.isDir || !isUuidDir(entry.name)) continue;
          const id = entry.name.toLowerCase();
          if (fullScanIndex.has(id)) continue;
          const convDir = entry.path;
          const transcriptPath = findTranscriptFile(host, convDir);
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
      }

      const convDir = joinPath(acpRoot, "conversations");
      if (safeStat(host, convDir)?.isDir) {
        for (const entry of safeListDir(host, convDir)) {
          if (!entry.isFile || !entry.name.endsWith(".db")) continue;
          const id = entry.name.slice(0, -3).toLowerCase();
          if (!isUuidDir(id) || fullScanIndex.has(id)) continue;
          if (hasValidConversationSteps(host, entry.path)) {
            fullScanIndex.set(id, {
              kind: "db",
              acpRoot,
              brainDir,
              conversationDir: null,
              filePath: entry.path,
            });
          }
        }
      }
    }
    return fullScanIndex;
  }

  return {
    locateNativeSession(nativeSessionId, providerInstanceId = "antigravity") {
      const normalizedId = String(nativeSessionId ?? "").trim().toLowerCase();
      if (!normalizedId) return null;

      if (providerInstanceId) {
        const directHash = host.sha256(String(providerInstanceId));
        const directRoot = joinPath(joinPath(providersAntigravityRoot, directHash), "antigravity-acp");
        const hit = locateInAcpRoot(host, directRoot, normalizedId);
        if (hit) return hit;
      }

      return buildFullScanIndex().get(normalizedId) ?? null;
    },
  };
}
