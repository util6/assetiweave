/**
 * @file Antigravity native host: flavor/root discovery, per-root summary cache,
 * ghost-step filtering, recursive subagent tree builder, and delegation helpers.
 * Zero node:* imports.
 */
import {
  basenameOf,
  compactObject,
  dirnameOf,
  displayTurns,
  fileUriToProjectPath,
  firstNonEmptyString,
  hasValidConversationSteps,
  isAppDataPath,
  isInternalExecutionPath,
  isUuidDir,
  joinPath,
  normalizeAbsPath,
  queryAll,
  safeExists,
  safeListDir,
  safeStat,
  sessionVersionToken,
  tableColumns,
  titleFromUserText,
  toPortableProjectPath,
} from "./helpers.mjs";
import { inferProjectPath } from "./project-path.mjs";
import {
  SUBAGENT_PROMPT_FALLBACK,
  firstRealUserInputFromSteps,
  readSubagentRegistry,
  subagentLinkFor,
  summarizeChildSession,
  updateSubagentAnchor,
} from "./subagents.mjs";
import {
  isInternalSessionMeta,
  isSubagentSessionMeta,
  isSyntheticWorkOrderText,
} from "./work-orders.mjs";
import { parseSqliteDb } from "./sources/sqlite-proto.mjs";
import {
  buildTurnsFromSteps,
  conversationDirForTranscript,
  findTranscriptFile,
  readStableTranscriptSteps,
} from "./sources/transcript.mjs";
import {
  createAcpLocator,
  resolveExplicitT3StateRoot,
  resolveT3StateRoot,
} from "./bindings/t3code.mjs";

const STANDARD_FLAVORS = [
  "antigravity",
  "antigravity-cli",
  "antigravity-ide",
  "antigravity-acp",
];

export function detectClientFlavor(targetPath) {
  if (!targetPath) return "antigravity";
  const norm = String(targetPath).toLowerCase();
  if (norm.includes("antigravity-acp")) return "antigravity-acp";
  if (norm.includes("antigravity-cli")) return "antigravity-cli";
  if (norm.includes("antigravity-ide")) return "antigravity-ide";
  if (norm.includes("antigravity")) return "antigravity";
  return "antigravity-custom";
}

export function resolveCandidateRoots(host, startLocation) {
  const candidateRoots = new Set();
  const resolved = normalizeAbsPath(host, startLocation);

  if (resolved) {
    const st = safeStat(host, resolved);
    if (st && st.exists) {
      let baseDir = st.isFile ? dirnameOf(resolved) : resolved;
      const baseName = basenameOf(baseDir);
      if (baseName === "brain" || baseName === "conversations") {
        baseDir = dirnameOf(baseDir);
      }
      candidateRoots.add(baseDir);

      const parent = dirnameOf(baseDir);
      if (parent && parent !== baseDir) {
        for (const f of STANDARD_FLAVORS) {
          const full = joinPath(parent, f);
          if (safeStat(host, full)?.isDir) candidateRoots.add(full);
        }
        const grandParent = dirnameOf(parent);
        if (grandParent && grandParent !== parent) {
          for (const f of STANDARD_FLAVORS) {
            const full = joinPath(grandParent, f);
            if (safeStat(host, full)?.isDir) candidateRoots.add(full);
          }
        }
      }
    }
  } else {
    const geminiDir = normalizeAbsPath(host, "~/.gemini");
    if (geminiDir) {
      for (const f of STANDARD_FLAVORS) {
        const full = joinPath(geminiDir, f);
        if (safeStat(host, full)?.isDir) candidateRoots.add(full);
      }
    }
  }

  return Array.from(candidateRoots);
}

export function readConversationSummaryRows(host, sumDbPath) {
  if (!safeStat(host, sumDbPath)?.isFile) return [];
  const cols = tableColumns(host, sumDbPath, "conversation_summaries");
  if (cols.size === 0) return [];
  const sql = cols.has("step_count")
    ? "SELECT conversation_id, title, last_modified_time, step_count FROM conversation_summaries;"
    : "SELECT conversation_id, title, last_modified_time FROM conversation_summaries;";
  return queryAll(host, sumDbPath, sql);
}

export function createSummaryStore(host, defaultLocation) {
  const cachedSummaryTitles = new Map();
  const loadedTitleRoots = new Set();
  const cachedSummaryWorkspaces = new Map();
  const loadedWorkspaceRoots = new Set();

  function loadTitles(startLocation = null) {
    const roots = Array.isArray(startLocation)
      ? startLocation
      : resolveCandidateRoots(host, startLocation || defaultLocation);
    for (const root of roots) {
      if (loadedTitleRoots.has(root)) continue;
      loadedTitleRoots.add(root);
      const sumDbPath = joinPath(root, "conversation_summaries.db");
      if (!safeStat(host, sumDbPath)?.isFile) continue;
      for (const row of queryAll(host, sumDbPath, "SELECT conversation_id, title FROM conversation_summaries;")) {
        if (row?.conversation_id && row?.title && !isSyntheticWorkOrderText(row.title)) {
          if (!cachedSummaryTitles.has(row.conversation_id)) {
            cachedSummaryTitles.set(row.conversation_id, String(row.title).trim());
          }
        }
      }
    }
    return cachedSummaryTitles;
  }

  function loadWorkspaces(startLocation = null) {
    const roots = Array.isArray(startLocation)
      ? startLocation
      : resolveCandidateRoots(host, startLocation || defaultLocation);
    for (const root of roots) {
      if (loadedWorkspaceRoots.has(root)) continue;
      loadedWorkspaceRoots.add(root);
      const sumDbPath = joinPath(root, "conversation_summaries.db");
      if (!safeStat(host, sumDbPath)?.isFile) continue;
      for (const row of queryAll(host, sumDbPath, "SELECT conversation_id, workspace_uris FROM conversation_summaries;")) {
        if (!row?.conversation_id || cachedSummaryWorkspaces.has(row.conversation_id)) continue;
        let uris = row.workspace_uris;
        if (typeof uris === "string") {
          try {
            uris = JSON.parse(uris);
          } catch {
            uris = [uris];
          }
        }
        const first = Array.isArray(uris) ? uris.find((uri) => typeof uri === "string" && uri.trim()) : null;
        const resolved = fileUriToProjectPath(first);
        if (resolved && !isAppDataPath(resolved)) {
          cachedSummaryWorkspaces.set(row.conversation_id, resolved);
        }
      }
    }
    return cachedSummaryWorkspaces;
  }

  return {
    getSummaryTitle(externalId, startLocation = null) {
      if (!externalId) return null;
      return loadTitles(startLocation).get(externalId) || null;
    },
    resolveProjectPath(inferred, externalId, startLocation = null) {
      let resolved = null;
      if (inferred && !isAppDataPath(inferred) && !isInternalExecutionPath(host, inferred)) {
        resolved = inferred;
      } else {
        const fallback = loadWorkspaces(startLocation).get(externalId) || null;
        resolved = fallback || inferred || null;
      }
      return toPortableProjectPath(host, resolved);
    },
  };
}

export function buildSessionTree(host, options) {
  const {
    conversationDir,
    externalId,
    hidden = false,
    parentLink = null,
    visited = new Set(),
    titleHint = null,
    parentProjectPath = null,
    summaryStore,
    normalizeUserText = null,
    allowInternalInferredProject = false,
  } = options;
  if (!conversationDir || !externalId) return null;
  if (visited.has(externalId)) {
    if (hidden) {
      host.warn(`Antigravity subagent ${externalId} is already expanded (cycle); skipped`);
    }
    return null;
  }

  const transcriptPath = findTranscriptFile(host, conversationDir);
  if (!transcriptPath) {
    if (hidden) {
      host.warn(`Antigravity subagent ${externalId} has no child session record; kept the dispatch anchor only`);
    }
    return null;
  }
  visited.add(externalId);

  const registryEntries = readSubagentRegistry(host, conversationDir);
  const { steps: rawSteps, versionToken } = readStableTranscriptSteps(host, transcriptPath, externalId);
  let delegationPrompt = null;
  let steps = rawSteps;
  if (hidden) {
    delegationPrompt = firstNonEmptyString(parentLink?.prompt) ?? firstRealUserInputFromSteps(rawSteps);
    if (!delegationPrompt) {
      host.warn(`Antigravity subagent ${externalId} has no task prompt; using placeholder text`);
      delegationPrompt = SUBAGENT_PROMPT_FALLBACK;
    }
    steps = [
      {
        source: "USER_EXPLICIT",
        type: "USER_INPUT",
        content: `<USER_REQUEST>${delegationPrompt}</USER_REQUEST>`,
        created_at: rawSteps[0]?.created_at ?? null,
      },
      ...rawSteps.filter((step) => !(step?.type === "USER_INPUT" && step?.source === "USER_EXPLICIT")),
    ];
  }

  const parsed = buildTurnsFromSteps(host, steps, {
    registryEntries,
    normalizeUserText: hidden ? null : normalizeUserText,
  });
  let turns = displayTurns(parsed.turns);
  if (!turns.length) return null;

  if (hidden) {
    const mergedParts = turns.flatMap((turn) => turn.parts ?? []);
    const merged = {
      external_id: `${externalId}-turn-0`,
      turn_index: 0,
      user_text: delegationPrompt,
      title: null,
      started_at: turns[0]?.started_at ?? null,
      ended_at: turns.at(-1)?.ended_at ?? turns.at(-1)?.started_at ?? null,
      model: turns.map((turn) => turn.model).find(Boolean) ?? null,
      parts: mergedParts,
      _protocol_classified: true,
    };
    for (const anchor of parsed.anchors) anchor.turn = merged;
    turns = [merged];
  } else {
    if (isSyntheticWorkOrderText(turns[0]?.user_text)) return null;
    if (!allowInternalInferredProject && isInternalExecutionPath(host, parsed.projectPath)) return null;
  }

  const inferredProjectPath = parsed.projectPath ?? inferProjectPath(turns);
  const projectPath = summaryStore.resolveProjectPath(inferredProjectPath, externalId) ?? parentProjectPath ?? null;
  const title = hidden
    ? (titleHint || summaryStore.getSummaryTitle(externalId) || titleFromUserText(turns[0]?.user_text))
    : (summaryStore.getSummaryTitle(externalId) || titleFromUserText(turns[0]?.user_text));

  const children = [];
  for (const anchor of parsed.anchors) {
    const childId = anchor.childId;
    if (!childId) continue;
    if (anchor.part) {
      try {
        const meta = JSON.parse(anchor.part.metadata_json ?? "{}");
        meta.child_external_id = childId;
        anchor.part.metadata_json = JSON.stringify(meta);
      } catch {}
    }
    const childConversationDir = joinPath(dirnameOf(conversationDir), childId);
    const childTree = buildSessionTree(host, {
      conversationDir: childConversationDir,
      externalId: childId,
      hidden: true,
      parentLink: {
        parentExternalId: externalId,
        parentTurnIndex: anchor.turn?.turn_index ?? 0,
        agentRole: anchor.agentRole,
        spawnAnchor: anchor.spawnAnchor,
        prompt: anchor.prompt,
      },
      visited,
      titleHint: anchor.titleHint,
      parentProjectPath: projectPath,
      summaryStore,
    });
    if (!childTree) continue;
    const summary = summarizeChildSession(childTree.session.turns);
    updateSubagentAnchor(anchor.part, {
      status: "completed",
      model: summary.model,
      step_count: summary.stepCount,
      report_summary: summary.reportSummary,
    });
    children.push(childTree.session, ...childTree.children);
  }

  const session = {
    external_id: externalId,
    adapter_id: "antigravity",
    title,
    project_path: projectPath,
    started_at: turns[0]?.started_at ?? null,
    updated_at: turns.at(-1)?.ended_at ?? turns.at(-1)?.started_at ?? null,
    source_locator: transcriptPath,
    source_fingerprint: versionToken,
    user_visible: !hidden,
    execution_origin: hidden ? "subagent" : detectClientFlavor(transcriptPath),
    execution_purpose: hidden
      ? JSON.stringify(compactObject({
        parent_external_id: parentLink?.parentExternalId ?? null,
        parent_turn_index: Number.isInteger(parentLink?.parentTurnIndex) ? parentLink.parentTurnIndex : null,
        agent_role: parentLink?.agentRole ?? null,
        spawn_anchor: parentLink?.spawnAnchor ?? null,
      }))
      : null,
    turns,
  };
  return { session, children };
}

function buildSessionsForConversationDir(host, conversationDir, externalId, summaryStore, registryCache, allowInternal = false) {
  const link = subagentLinkFor(host, conversationDir, registryCache);
  const tree = buildSessionTree(host, {
    conversationDir,
    externalId,
    hidden: Boolean(link),
    parentLink: link
      ? {
        parentExternalId: link.parentId,
        parentTurnIndex: null,
        agentRole: link.entry.role ?? link.entry.typeName,
        spawnAnchor: link.entry.conversationId,
        prompt: null,
      }
      : null,
    summaryStore,
    allowInternalInferredProject: allowInternal,
  });
  if (!tree) return { sessions: [], skipReason: "no_turns" };
  return { sessions: [tree.session, ...tree.children], skipReason: null };
}

function parseSessionsFromTarget(host, targetPath, externalIdHint, summaryStore, registryCache, options = {}) {
  const allowInternal = options.allowInternalExecution === true;
  if (!targetPath) return { sessions: [], skipReason: "missing_source" };
  const st = safeStat(host, targetPath);
  if (!st || !st.exists) return { sessions: [], skipReason: "missing_source" };

  const flavor = detectClientFlavor(targetPath);
  try {
    if (st.isFile) {
      if (targetPath.endsWith(".db")) {
        const metaP = targetPath.replace(/\.db$/, ".meta");
        if (!allowInternal && isInternalSessionMeta(host, metaP)) {
          return { sessions: [], skipReason: "internal_session_meta" };
        }
        if (!hasValidConversationSteps(host, targetPath)) {
          return { sessions: [], skipReason: "no_valid_steps" };
        }
        const baseName = basenameOf(targetPath);
        const externalId = externalIdHint || baseName.slice(0, -3);
        host.progress({
          stage: "parse",
          operation: "syncing_session_db",
          path: `${externalId} (${baseName})`,
          current: 1,
          total: 1,
        });
        const parsed = parseSqliteDb(host, targetPath, { allowInternalExecution: allowInternal });
        const turns = displayTurns(parsed.turns);
        if (!turns.length) return { sessions: [], skipReason: "no_turns" };
        if (!allowInternal && isInternalExecutionPath(host, parsed.projectPath)) {
          return { sessions: [], skipReason: "internal_execution" };
        }
        if (isSyntheticWorkOrderText(turns[0]?.user_text)) {
          return { sessions: [], skipReason: "synthetic_work_order" };
        }
        const title = summaryStore.getSummaryTitle(externalId) || titleFromUserText(turns[0]?.user_text);
        const session = {
          external_id: externalId,
          adapter_id: "antigravity",
          title,
          project_path: summaryStore.resolveProjectPath(parsed.projectPath ?? inferProjectPath(turns), externalId),
          started_at: turns[0]?.started_at ?? null,
          updated_at: turns.at(-1)?.ended_at ?? turns.at(-1)?.started_at ?? null,
          source_locator: targetPath,
          source_fingerprint: sessionVersionToken(host, targetPath, externalId),
          user_visible: true,
          execution_origin: flavor,
          turns,
        };
        return { sessions: [session], skipReason: null };
      }

      host.progress({
        stage: "parse",
        operation: "parsing_transcript",
        path: basenameOf(targetPath),
        current: 1,
        total: 1,
      });
      const convDir = conversationDirForTranscript(targetPath);
      const externalId = externalIdHint || basenameOf(convDir) || "antigravity-session";
      return buildSessionsForConversationDir(host, convDir, externalId, summaryStore, registryCache, allowInternal);
    }

    const transcriptInDir = findTranscriptFile(host, targetPath);
    if (transcriptInDir) {
      const externalId = externalIdHint || basenameOf(targetPath) || "antigravity-session";
      host.progress({
        stage: "parse",
        operation: "parsing_transcript",
        path: `${externalId}/${basenameOf(transcriptInDir)}`,
        current: 1,
        total: 1,
      });
      return buildSessionsForConversationDir(host, targetPath, externalId, summaryStore, registryCache, allowInternal);
    }
  } catch (error) {
    host.warn(`Antigravity native parse_error (${targetPath}): ${error instanceof Error ? error.message : String(error)}`);
    return { sessions: [], skipReason: "parse_error" };
  }
  return { sessions: [], skipReason: "not_found" };
}

function normalizedClaimSet(list) {
  return new Set(
    (Array.isArray(list) ? list : [])
      .map((id) => String(id ?? "").trim().toLowerCase())
      .filter(Boolean),
  );
}

const _summaryStoreCache = new Map();
const _acpLocatorCache = new Map();

function getCachedSummaryStore(host, defaultLocation) {
  const roots = resolveCandidateRoots(host, defaultLocation);
  const keyParts = [normalizeAbsPath(host, defaultLocation) ?? ""];
  for (const r of roots) {
    const sumDb = joinPath(r, "conversation_summaries.db");
    const st = safeStat(host, sumDb);
    keyParts.push(`${r}:${st?.size ?? 0}:${st?.mtimeMs ?? 0}`);
  }
  const cacheKey = keyParts.join("|");
  if (_summaryStoreCache.has(cacheKey)) {
    return _summaryStoreCache.get(cacheKey);
  }
  const store = createSummaryStore(host, defaultLocation);
  _summaryStoreCache.set(cacheKey, store);
  return store;
}

function getCachedAcpLocator(host, stateRoot) {
  if (_acpLocatorCache.has(stateRoot)) {
    return _acpLocatorCache.get(stateRoot);
  }
  const locator = createAcpLocator(host, stateRoot);
  _acpLocatorCache.set(stateRoot, locator);
  return locator;
}

export function listNativeSessions(host, source, claimedNativeIds = []) {
  if (resolveExplicitT3StateRoot(host, source)) {
    return [];
  }
  const claimed = normalizedClaimSet(claimedNativeIds);
  const location = normalizeAbsPath(host, source?.location);
  const roots = resolveCandidateRoots(host, location);
  const summaryStore = getCachedSummaryStore(host, location);
  const seenExternalIds = new Set();
  const descriptors = [];

  for (const root of roots) {
    const flavor = detectClientFlavor(root);
    if (flavor === "antigravity-acp") continue;
    const sumDbPath = joinPath(root, "conversation_summaries.db");

    if (safeStat(host, sumDbPath)?.isFile) {
      for (const row of readConversationSummaryRows(host, sumDbPath)) {
        const id = row?.conversation_id;
        if (!id) continue;
        const idLower = String(id).toLowerCase();
        if (seenExternalIds.has(idLower) || claimed.has(idLower)) continue;
        if (isSyntheticWorkOrderText(row.title)) continue;
        seenExternalIds.add(idLower);

        let locator = null;
        for (const candidateRoot of roots) {
          const transcript = findTranscriptFile(host, joinPath(candidateRoot, joinPath("brain", id)));
          if (transcript) {
            locator = transcript;
            break;
          }
          const dbF = joinPath(candidateRoot, joinPath("conversations", `${id}.db`));
          if (safeStat(host, dbF)?.isFile) {
            locator = dbF;
            break;
          }
        }
        if (!locator) continue;
        if (locator.endsWith(".db")) {
          if (typeof row.step_count === "number" && row.step_count <= 0) continue;
          const metaP = locator.replace(/\.db$/, ".meta");
          if (isInternalSessionMeta(host, metaP) || !hasValidConversationSteps(host, locator)) continue;
        }

        const updatedAt = row.last_modified_time
          ? new Date(row.last_modified_time).toISOString()
          : new Date().toISOString();
        descriptors.push({
          external_id: id,
          title: row.title || undefined,
          updated_at: updatedAt,
          source_locator: locator,
          version_token: sessionVersionToken(host, locator, row.last_modified_time || id),
        });
      }
    }

    const brainDir = joinPath(root, "brain");
    if (safeStat(host, brainDir)?.isDir) {
      for (const entry of safeListDir(host, brainDir)) {
        if (!entry.isDir || !isUuidDir(entry.name)) continue;
        const id = entry.name;
        const idLower = id.toLowerCase();
        if (seenExternalIds.has(idLower) || claimed.has(idLower)) continue;
        const metaJson = joinPath(entry.path, "meta.json");
        const dotMeta = joinPath(entry.path, ".meta");
        const subagentMeta = isSubagentSessionMeta(host, metaJson) || isSubagentSessionMeta(host, dotMeta);
        if (!subagentMeta && (isInternalSessionMeta(host, metaJson) || isInternalSessionMeta(host, dotMeta))) continue;
        const transcript = findTranscriptFile(host, entry.path);
        if (!transcript) continue;
        const st = safeStat(host, transcript);
        if (!st || !st.isFile) continue;
        seenExternalIds.add(idLower);
        descriptors.push({
          external_id: id,
          title: summaryStore.getSummaryTitle(id, [root]) || undefined,
          updated_at: new Date(st.mtimeMs || Date.now()).toISOString(),
          source_locator: transcript,
          version_token: sessionVersionToken(host, transcript, id),
          ...(subagentMeta ? { is_subagent: true } : {}),
        });
      }
    }

    const convDir = joinPath(root, "conversations");
    if (safeStat(host, convDir)?.isDir) {
      for (const entry of safeListDir(host, convDir)) {
        if (!entry.isFile || !entry.name.endsWith(".db")) continue;
        const id = entry.name.slice(0, -3);
        const idLower = id.toLowerCase();
        if (!isUuidDir(id) || seenExternalIds.has(idLower) || claimed.has(idLower)) continue;
        const metaP = joinPath(convDir, `${id}.meta`);
        if (isInternalSessionMeta(host, metaP)) continue;
        if (!hasValidConversationSteps(host, entry.path)) continue;
        const st = safeStat(host, entry.path);
        if (!st || !st.isFile) continue;
        seenExternalIds.add(idLower);
        descriptors.push({
          external_id: id,
          title: summaryStore.getSummaryTitle(id, [root]) || undefined,
          updated_at: new Date(st.mtimeMs || Date.now()).toISOString(),
          source_locator: entry.path,
          version_token: sessionVersionToken(host, entry.path, id),
        });
      }
    }
  }

  return descriptors;
}

let _cachedAntiDescriptorsKey = null;
let _cachedAntiDescriptorsMap = null;

export function readNativeDescriptorForId(host, source, nativeSessionId) {
  if (!nativeSessionId) return null;
  const idLower = String(nativeSessionId).trim().toLowerCase();
  if (!idLower) return null;
  const key = `${source?.location ?? ""}\0${source?.kind ?? ""}`;
  if (!_cachedAntiDescriptorsMap || _cachedAntiDescriptorsKey !== key) {
    const map = new Map();
    for (const d of listNativeSessions(host, source, [])) {
      map.set(String(d.external_id).toLowerCase(), d);
    }
    _cachedAntiDescriptorsKey = key;
    _cachedAntiDescriptorsMap = map;
  }
  return _cachedAntiDescriptorsMap.get(idLower) ?? null;
}

export function readNativeSessions(host, source, params = {}, claimedNativeIds = []) {
  const claimed = normalizedClaimSet(claimedNativeIds);
  const requestedLocator = normalizeAbsPath(host, params?.source_locator);
  const requestedSessionId = typeof params?.session_id === "string" && params.session_id.trim()
    ? params.session_id.trim()
    : null;

  if (requestedSessionId && requestedSessionId.startsWith("t3code:")) {
    return { sessions: [], skipped: [] };
  }
  if (typeof params?.source_locator === "string" && params.source_locator.startsWith("t3code://")) {
    return { sessions: [], skipped: [] };
  }
  if (requestedSessionId && claimed.has(requestedSessionId.toLowerCase())) {
    return { sessions: [], skipped: [] };
  }
  if (resolveExplicitT3StateRoot(host, source) && !requestedLocator) {
    return { sessions: [], skipped: [] };
  }

  const location = normalizeAbsPath(host, source?.location);
  const roots = resolveCandidateRoots(host, location);
  const summaryStore = getCachedSummaryStore(host, location);
  const registryCache = new Map();

  let resolvedLocator = null;
  let lastSkipReason = null;
  if (requestedLocator && safeExists(host, requestedLocator)) {
    resolvedLocator = requestedLocator;
    const result = parseSessionsFromTarget(host, requestedLocator, requestedSessionId, summaryStore, registryCache);
    if (result.sessions.length > 0) return { sessions: result.sessions, skipped: [] };
    lastSkipReason = result.skipReason;
    if (!requestedSessionId) {
      return { sessions: [], skipped: [] };
    }
  }

  if (requestedSessionId) {
    let specificSkipReason = lastSkipReason;
    const candidates = [];
    if (location) {
      candidates.push(
        joinPath(location, joinPath("brain", requestedSessionId)),
        joinPath(location, requestedSessionId),
        joinPath(location, joinPath("conversations", `${requestedSessionId}.db`)),
        joinPath(location, `${requestedSessionId}.db`),
      );
      const locSt = safeStat(host, location);
      if (locSt && (locSt.isFile || Boolean(findTranscriptFile(host, location)))) {
        candidates.push(location);
      }
    }
    for (const root of roots) {
      candidates.push(
        joinPath(root, `brain/${requestedSessionId}/.system_generated/logs/transcript_full.jsonl`),
        joinPath(root, `brain/${requestedSessionId}/.system_generated/logs/transcript.jsonl`),
        joinPath(root, `brain/${requestedSessionId}`),
        joinPath(root, `conversations/${requestedSessionId}.db`),
      );
    }

    const seenCandidates = new Set(resolvedLocator ? [resolvedLocator] : []);
    for (const candidate of candidates) {
      const canonical = normalizeAbsPath(host, candidate);
      if (!canonical || seenCandidates.has(canonical)) continue;
      seenCandidates.add(canonical);
      if (!safeExists(host, canonical)) continue;
      const result = parseSessionsFromTarget(host, canonical, requestedSessionId, summaryStore, registryCache);
      if (result.sessions.length > 0) return { sessions: result.sessions, skipped: [] };
      if (!specificSkipReason || (result.skipReason && result.skipReason !== "not_found")) {
        specificSkipReason = result.skipReason;
      }
    }
    return {
      sessions: [],
      skipped: [{ external_id: requestedSessionId, reason: specificSkipReason || lastSkipReason || "not_found" }],
    };
  }

  // Untargeted read_session: only parse direct single-session file or single-session dir
  if (location && !requestedLocator) {
    const result = parseSessionsFromTarget(host, location, null, summaryStore, registryCache);
    if (result.sessions.length > 0) {
      const filtered = result.sessions.filter((s) => !claimed.has(String(s.external_id).toLowerCase()));
      return { sessions: filtered, skipped: [] };
    }
  }

  return { sessions: [], skipped: [] };
}

export function readNativeSessionBundle(host, source, ref) {
  const nativeSessionId = typeof ref?.nativeSessionId === "string" ? ref.nativeSessionId.trim() : "";
  if (!nativeSessionId) return null;

  const summaryStore = getCachedSummaryStore(host, source?.location ?? null);
  const registryCache = new Map();

  // 1) Wrapper delegation from T3 Code: check ACP multi-account locator first when T3 state root exists.
  const stateRoot = resolveT3StateRoot(host, source);
  if (stateRoot && (ref?.providerInstanceId || ref?.threadId)) {
    const locator = getCachedAcpLocator(host, stateRoot);
    const located = locator.locateNativeSession(nativeSessionId, ref?.providerInstanceId ?? "antigravity");
    if (located) {
      const res = parseSessionsFromTarget(
        host,
        located.filePath,
        nativeSessionId,
        summaryStore,
        registryCache,
        { allowInternalExecution: true },
      );
      if (res.sessions.length > 0) {
        const [root, ...children] = res.sessions;
        return { root, children };
      }
    }
    return null;
  }

  // 2) Wrapper delegation from AionUI overlay (or native lookup by explicit sourceLocator).
  const directLocator = normalizeAbsPath(host, ref?.sourceLocator);
  if (directLocator && safeExists(host, directLocator)) {
    const res = parseSessionsFromTarget(host, directLocator, nativeSessionId, summaryStore, registryCache);
    if (res.sessions.length > 0) {
      const [root, ...children] = res.sessions;
      return { root, children };
    }
  }

  const nativeRes = readNativeSessions(host, source, { session_id: nativeSessionId }, []);
  if (nativeRes.sessions.length > 0) {
    const [root, ...children] = nativeRes.sessions;
    return { root, children };
  }
  return null;
}
