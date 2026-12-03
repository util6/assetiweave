import { existsSync, statSync } from "node:fs";
import path from "node:path";
import { CONTENT_CARD_SCHEMA_VERSION, emitProgress, emitWarning, sha256 } from "../../lib/protocol.mjs";
import { expandPath, toPortableProjectPath } from "../../lib/paths.mjs";
import { displayTurns, titleFromUserText } from "../../lib/text-budget.mjs";
import { parseSqliteDb } from "../../raw/sqlite-proto-parser.mjs";
import { inferProjectPath } from "../../domain/project-path.mjs";
import { isSyntheticWorkOrderText } from "../../domain/work-orders.mjs";
import { buildSessionTree, materializeSessionTree } from "../native/session-tree.mjs";
import { createAcpLocator } from "./acp-locator.mjs";
import { alignCleanUserMessages, matchSegmentTurnMeta, sortProviderTurns, unwrapT3CodePromptText } from "./prompt-unwrap.mjs";
import {
  detectT3CodeSchemaDialect,
  resolveDefaultT3CodeSource,
  resolveT3CodeSourceFromLocation,
} from "./schema-db.mjs";
import { loadAntigravityThreads, loadAntigravityUserMessages } from "./thread-query.mjs";

const T3CODE_PREFIX = "t3code:";
const T3CODE_LOCATOR_PROTOCOL = "t3code:";

export function makeT3CodeExternalId(threadId, subagentId = null) {
  return subagentId ? `${T3CODE_PREFIX}${threadId}:subagent:${subagentId}` : `${T3CODE_PREFIX}${threadId}`;
}

export function makeT3CodeLocator(threadId, dbPath, subagentId = null) {
  const portableDb = toPortableProjectPath(dbPath) ?? dbPath;
  const sub = subagentId ? `/subagent/${encodeURIComponent(subagentId)}` : "";
  return `t3code://thread/${encodeURIComponent(threadId)}${sub}?db=${encodeURIComponent(portableDb)}`;
}

export function parseT3CodeExternalId(externalId) {
  if (typeof externalId !== "string" || !externalId.startsWith(T3CODE_PREFIX)) return null;
  const rest = externalId.slice(T3CODE_PREFIX.length);
  const subIdx = rest.indexOf(":subagent:");
  if (subIdx >= 0) {
    return {
      threadId: rest.slice(0, subIdx),
      subagentId: rest.slice(subIdx + ":subagent:".length) || null,
    };
  }
  return { threadId: rest, subagentId: null };
}

export function parseT3CodeLocator(locator) {
  if (typeof locator !== "string" || !locator.startsWith("t3code://")) return null;
  try {
    const url = new URL(locator);
    if (url.protocol !== T3CODE_LOCATOR_PROTOCOL) return null;
    const parts = url.pathname.split("/").filter(Boolean).map((p) => decodeURIComponent(p));
    let threadId = null;
    let subagentId = null;
    if (url.hostname === "thread" && parts.length >= 1) {
      threadId = parts[0];
      if (parts[1] === "subagent" && parts[2]) subagentId = parts[2];
    } else if (parts[0] === "thread" && parts[1]) {
      threadId = parts[1];
      if (parts[2] === "subagent" && parts[3]) subagentId = parts[3];
    }
    const dbParam = url.searchParams.get("db");
    const dbPath = dbParam ? path.resolve(expandPath(dbParam)) : null;
    if (!threadId) return null;
    return { threadId, subagentId, dbPath };
  } catch {
    return null;
  }
}

function groupNativeSegments(antigravityTurns) {
  const ordered = sortProviderTurns(antigravityTurns);
  const segments = [];
  for (const turn of ordered) {
    const prev = segments.at(-1);
    if (prev && prev.nativeSessionId === turn.nativeSessionId) {
      prev.turnMeta.push(turn);
    } else {
      segments.push({
        nativeSessionId: turn.nativeSessionId,
        providerInstanceId: turn.providerInstanceId,
        turnMeta: [turn],
      });
    }
  }
  return segments;
}

function computeT3CodeVersionToken(thread, resolvedSegments, subagents, resolvedProjectPath) {
  const fileParts = resolvedSegments.map((seg) => {
    if (!seg.located?.filePath || !existsSync(seg.located.filePath)) {
      return `missing:${seg.nativeSessionId}`;
    }
    try {
      const st = statSync(seg.located.filePath);
      return `${seg.located.filePath}:${st.size}:${st.mtimeMs}`;
    } catch {
      return `missing:${seg.nativeSessionId}`;
    }
  });
  const subParts = subagents.map((s) => `${s.childId}:${s.size}:${s.mtimeMs}`);
  return sha256([
    CONTENT_CARD_SCHEMA_VERSION,
    thread.updatedAt ?? "",
    thread.title ?? "",
    thread.archivedAt ?? "",
    resolvedProjectPath ?? "",
    String(subagents.length),
    ...fileParts,
    ...subParts,
  ].join("\0"));
}

function createT3CodeSummaryStore(thread) {
  const preferredProject = thread.worktreePath || thread.workspaceRoot || null;
  return {
    getSummaryTitle() {
      return null;
    },
    getSummaryWorkspacePath() {
      return preferredProject;
    },
    resolveProjectPath(inferred) {
      return toPortableProjectPath(preferredProject || inferred || null);
    },
  };
}

function buildDelegatePurpose(thread) {
  const delegation = thread.delegation;
  if (!delegation) return null;
  const parentThreadId = delegation.parentThreadId ?? null;
  return JSON.stringify({
    kind: "delegate_task",
    parent_external_id: parentThreadId ? makeT3CodeExternalId(parentThreadId) : null,
    parent_turn_index: null,
    agent_role: null,
    spawn_anchor: null,
    delegated_from: delegation.delegatedFrom ?? null,
    parent_thread_id: parentThreadId,
    relationship_to_parent: delegation.relationshipToParent ?? null,
  });
}

export function createT3CodeHost() {
  function resolveActiveSource(location, context, locatorDbPath = null) {
    if (locatorDbPath) {
      const byLocator = resolveT3CodeSourceFromLocation(locatorDbPath);
      if (byLocator) return byLocator;
    }
    if (location) {
      const explicit = resolveT3CodeSourceFromLocation(location);
      if (explicit) return explicit;
    }
    if (context?.isDefaultNativeScope) {
      return resolveDefaultT3CodeSource();
    }
    return null;
  }

  function getState(context, locatorDbPath = null) {
    const source = resolveActiveSource(context.location, context, locatorDbPath);
    if (!source) return null;
    const cacheKey = source.dbPath;
    context._t3codeState ??= new Map();
    if (context._t3codeState.has(cacheKey)) {
      return context._t3codeState.get(cacheKey);
    }
    const state = detectT3CodeSchemaDialect(source.dbPath)
      ? { source, locator: createAcpLocator(source.stateRoot) }
      : null;
    context._t3codeState.set(cacheKey, state);
    return state;
  }

  function locateThreadSegments(thread, acpLocator) {
    const segments = groupNativeSegments(thread.antigravityTurns);
    const seenSubagents = new Set();
    const allSubagents = [];
    const resolvedSegments = [];
    for (const seg of segments) {
      const located = acpLocator.locateNativeSession(seg.nativeSessionId, seg.providerInstanceId || thread.providerInstanceId);
      if (located) {
        for (const sub of acpLocator.collectSubagentsForNative(located)) {
          if (!seenSubagents.has(sub.childId)) {
            seenSubagents.add(sub.childId);
            allSubagents.push(sub);
          }
        }
      }
      resolvedSegments.push({ ...seg, located });
    }
    return { resolvedSegments, allSubagents };
  }

  function sliceSegmentTurns(segTurns, seg, segmentUsageCount, segmentConsumedTurns) {
    if ((segmentUsageCount.get(seg.nativeSessionId) ?? 1) <= 1) return segTurns;
    const offset = segmentConsumedTurns.get(seg.nativeSessionId) ?? 0;
    const sliced = segTurns.slice(offset, offset + seg.turnMeta.length);
    segmentConsumedTurns.set(seg.nativeSessionId, offset + sliced.length);
    return sliced;
  }

  function attachT3CodeSubagentLocators(sessions, threadId, dbPath) {
    return sessions.map((child) => {
      const parsedChild = parseT3CodeExternalId(child.external_id);
      return {
        ...child,
        source_locator: parsedChild?.subagentId
          ? makeT3CodeLocator(threadId, dbPath, parsedChild.subagentId)
          : child.source_locator,
      };
    });
  }

  function readMainThreadSession(thread, state) {
    const { resolvedSegments, allSubagents } = locateThreadSegments(thread, state.locator);
    const summaryStore = createT3CodeSummaryStore(thread);
    const threadExternalId = makeT3CodeExternalId(thread.threadId);
    const externalIdForChild = (childId) => makeT3CodeExternalId(thread.threadId, childId);
    const parentExternalIdForSession = (id) => {
      if (id === threadExternalId) return threadExternalId;
      return id.startsWith(T3CODE_PREFIX) ? id : makeT3CodeExternalId(thread.threadId, id);
    };

    const segmentUsageCount = new Map();
    for (const seg of resolvedSegments) {
      segmentUsageCount.set(seg.nativeSessionId, (segmentUsageCount.get(seg.nativeSessionId) ?? 0) + 1);
    }
    const segmentConsumedTurns = new Map();

    const stitchedTurns = [];
    const stitchedTurnMeta = [];
    const allChildren = [];
    const visitedSubagents = new Set();
    let inferredProjectFromSegments = null;
    let resolvedSegmentCount = 0;

    for (const seg of resolvedSegments) {
      if (!seg.located) {
        emitWarning(`T3 Code thread ${thread.threadId} missing native Antigravity files for ${seg.nativeSessionId}`);
        continue;
      }
      resolvedSegmentCount += 1;

      if (seg.located.kind === "transcript") {
        const tree = buildSessionTree({
          conversationDir: seg.located.conversationDir,
          externalId: threadExternalId,
          hidden: false,
          visited: visitedSubagents,
          summaryStore,
          normalizeUserText: unwrapT3CodePromptText,
          externalIdForChild,
          parentExternalIdForSession,
          executionOriginOverride: "antigravity-t3code",
          allowInternalInferredProject: true,
        });
        visitedSubagents.delete(threadExternalId);
        if (!tree) continue;

        const segTurns = sliceSegmentTurns(tree.session.turns, seg, segmentUsageCount, segmentConsumedTurns);
        const alignedMeta = matchSegmentTurnMeta(segTurns, seg.turnMeta);

        for (let idx = 0; idx < segTurns.length; idx += 1) {
          stitchedTurns.push(segTurns[idx]);
          stitchedTurnMeta.push(alignedMeta[idx]);
        }
        inferredProjectFromSegments ??= tree.session.project_path;
        allChildren.push(...tree.children);
      } else {
        const parsed = parseSqliteDb(seg.located.filePath, {
          normalizeUserText: unwrapT3CodePromptText,
          allowInternalExecution: true,
        });
        const segTurns = sliceSegmentTurns(
          displayTurns(parsed.turns),
          seg,
          segmentUsageCount,
          segmentConsumedTurns,
        );
        const alignedMeta = matchSegmentTurnMeta(segTurns, seg.turnMeta);
        for (let idx = 0; idx < segTurns.length; idx += 1) {
          stitchedTurns.push(segTurns[idx]);
          stitchedTurnMeta.push(alignedMeta[idx]);
        }
        inferredProjectFromSegments ??= toPortableProjectPath(parsed.projectPath);
      }
    }

    if (resolvedSegmentCount === 0 || stitchedTurns.length === 0) {
      return {
        sessions: [],
        skipReason: resolvedSegmentCount === 0 ? "missing_native_files" : "no_turns",
      };
    }

    alignCleanUserMessages(stitchedTurns, stitchedTurnMeta, thread.userMessages ?? []);
    stitchedTurns.forEach((turn, idx) => {
      turn.turn_index = idx;
      turn.external_id = `turn-${idx}`;
    });

    const dbProjectPath = toPortableProjectPath(thread.worktreePath || thread.workspaceRoot);
    const projectPath = dbProjectPath || toPortableProjectPath(inferredProjectFromSegments || inferProjectPath(stitchedTurns));
    const title = (!isSyntheticWorkOrderText(thread.title) && thread.title?.trim())
      ? thread.title.trim()
      : titleFromUserText(stitchedTurns[0]?.user_text);

    const versionToken = computeT3CodeVersionToken(thread, resolvedSegments, allSubagents, dbProjectPath);
    const mainSession = {
      external_id: threadExternalId,
      title,
      project_path: projectPath,
      started_at: stitchedTurns[0]?.started_at ?? thread.createdAt ?? null,
      updated_at: stitchedTurns.at(-1)?.ended_at ?? stitchedTurns.at(-1)?.started_at ?? thread.updatedAt ?? null,
      source_locator: makeT3CodeLocator(thread.threadId, state.source.dbPath),
      source_fingerprint: versionToken,
      user_visible: true,
      execution_origin: "antigravity-t3code",
      execution_purpose: buildDelegatePurpose(thread),
      turns: stitchedTurns,
    };

    const children = attachT3CodeSubagentLocators(allChildren, thread.threadId, state.source.dbPath);

    return { sessions: [mainSession, ...children], skipReason: null };
  }

  function readSubagentSession(thread, subagentId, state) {
    const { allSubagents } = locateThreadSegments(thread, state.locator);
    const targetSub = allSubagents.find((s) => s.childId === subagentId);
    if (!targetSub) return { sessions: [], skipReason: "missing_native_files" };

    const summaryStore = createT3CodeSummaryStore(thread);
    const threadExternalId = makeT3CodeExternalId(thread.threadId);
    const tree = buildSessionTree({
      conversationDir: targetSub.conversationDir,
      externalId: makeT3CodeExternalId(thread.threadId, subagentId),
      hidden: true,
      parentLink: {
        parentExternalId: targetSub.parentChildId
          ? makeT3CodeExternalId(thread.threadId, targetSub.parentChildId)
          : threadExternalId,
        parentTurnIndex: null,
        agentRole: null,
        spawnAnchor: subagentId,
        prompt: null,
      },
      summaryStore,
      externalIdForChild: (childId) => makeT3CodeExternalId(thread.threadId, childId),
      parentExternalIdForSession: (id) => (id.startsWith(T3CODE_PREFIX) ? id : makeT3CodeExternalId(thread.threadId, id)),
    });
    if (!tree) return { sessions: [], skipReason: "no_turns" };
    const sessions = attachT3CodeSubagentLocators(
      materializeSessionTree(tree),
      thread.threadId,
      state.source.dbPath,
    );
    return { sessions, skipReason: null };
  }

  return {
    id: "t3code",

    matchesLocation(location, context) {
      if (location) {
        const explicit = resolveT3CodeSourceFromLocation(location);
        if (explicit) return { matched: true, exclusive: true };
      }
      if (context?.isDefaultNativeScope) {
        return { matched: Boolean(resolveDefaultT3CodeSource()), exclusive: false };
      }
      return { matched: false, exclusive: false };
    },

    matchesTarget(params, context) {
      if (typeof params?.source_locator === "string" && params.source_locator.startsWith("t3code://")) {
        return true;
      }
      if (typeof params?.session_id === "string" && params.session_id.startsWith(T3CODE_PREFIX)) {
        return true;
      }
      return Boolean(context.location && resolveT3CodeSourceFromLocation(context.location));
    },

    listDescriptors(context) {
      const state = getState(context);
      if (!state) return [];

      const descriptors = [];
      for (const thread of loadAntigravityThreads(state.source.dbPath)) {
        const { resolvedSegments, allSubagents } = locateThreadSegments(thread, state.locator);
        const projectPath = toPortableProjectPath(thread.worktreePath || thread.workspaceRoot);
        const versionToken = computeT3CodeVersionToken(thread, resolvedSegments, allSubagents, projectPath);
        descriptors.push({
          external_id: makeT3CodeExternalId(thread.threadId),
          title: (!isSyntheticWorkOrderText(thread.title) && thread.title?.trim()) ? thread.title.trim() : undefined,
          updated_at: thread.updatedAt ?? thread.createdAt ?? new Date().toISOString(),
          source_locator: makeT3CodeLocator(thread.threadId, state.source.dbPath),
          version_token: versionToken,
        });

        for (const sub of allSubagents) {
          descriptors.push({
            external_id: makeT3CodeExternalId(thread.threadId, sub.childId),
            updated_at: new Date(sub.mtimeMs || Date.now()).toISOString(),
            source_locator: makeT3CodeLocator(thread.threadId, state.source.dbPath, sub.childId),
            version_token: `${sub.size}:${sub.mtimeMs}`,
          });
        }
      }
      return descriptors;
    },

    readSession(params, context) {
      const parsedLocator = parseT3CodeLocator(params?.source_locator);
      const parsedId = parseT3CodeExternalId(params?.session_id);
      const threadId = parsedLocator?.threadId ?? parsedId?.threadId ?? null;
      const subagentId = parsedLocator?.subagentId ?? parsedId?.subagentId ?? null;

      const state = getState(context, parsedLocator?.dbPath);
      if (!state) {
        return { sessions: [], skipReason: "missing_source" };
      }

      if (!threadId) {
        return { sessions: [], skipReason: "not_found" };
      }

      const thread = loadAntigravityThreads(state.source.dbPath, { threadId })
        .find((candidate) => candidate.threadId === threadId) ?? null;
      if (!thread) {
        return { sessions: [], skipReason: "not_found" };
      }
      thread.userMessages = loadAntigravityUserMessages(state.source.dbPath, threadId);

      emitProgress({
        stage: "parse",
        operation: "parsing_t3code_thread",
        path: makeT3CodeExternalId(threadId, subagentId),
        current: 1,
        total: 1,
      });

      if (subagentId) {
        return readSubagentSession(thread, subagentId, state);
      }
      return readMainThreadSession(thread, state);
    },
  };
}
