import { appendPolicyFingerprint } from "../../../payload-policy.mjs";
import { existsSync, readdirSync, statSync } from "node:fs";
import path from "node:path";
import { emitProgress, emitWarning } from "../../lib/protocol.mjs";
import { expandPath, isInternalExecutionPath, isUuidDir } from "../../lib/paths.mjs";
import { hasValidConversationSteps } from "../../lib/sqlite.mjs";
import { displayTurns, titleFromUserText } from "../../lib/text-budget.mjs";
import {
  conversationDirForTranscript,
  findTranscriptFile,
} from "../../raw/transcript-parser.mjs";
import { parseSqliteDb } from "../../raw/sqlite-proto-parser.mjs";
import { inferProjectPath } from "../../domain/project-path.mjs";
import { subagentLinkFor } from "../../domain/subagents.mjs";
import {
  isInternalSessionMeta,
  isSubagentSessionMeta,
  isSyntheticWorkOrderText,
} from "../../domain/work-orders.mjs";
import {
  createSummaryStore,
  detectClientFlavor,
  readConversationSummaryRows,
  resolveCandidateRoots,
  sessionVersionToken,
} from "./discovery.mjs";
import { buildSessionTree, materializeSessionTree } from "./session-tree.mjs";

export function createNativeHost() {
  function summaryStoreFor(context) {
    if (!context._nativeSummaryStore) {
      context._nativeSummaryStore = createSummaryStore(context.input.source?.location);
    }
    return context._nativeSummaryStore;
  }

  function applySessionOverlays(sessions, context) {
    if (!Array.isArray(context.overlays) || context.overlays.length === 0) return sessions;
    for (const session of sessions) {
      if (session.user_visible === false || session.execution_origin === "subagent") continue;
      for (const overlay of context.overlays) {
        if (typeof overlay.enhanceSession === "function") {
          overlay.enhanceSession(session, context);
        }
      }
    }
    return sessions;
  }

  function applyDescriptorOverlays(descriptor, context) {
    if (!Array.isArray(context.overlays) || context.overlays.length === 0) return descriptor;
    let current = descriptor;
    for (const overlay of context.overlays) {
      if (typeof overlay.enhanceDescriptor === "function") {
        current = overlay.enhanceDescriptor(current, context) ?? current;
      }
    }
    return current;
  }

  function buildSessionsForConversationDir(conversationDir, externalId, context) {
    const link = subagentLinkFor(conversationDir);
    const tree = buildSessionTree({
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
      summaryStore: summaryStoreFor(context),
    });
    if (!tree) return { sessions: [], skipReason: "no_turns" };
    const materialized = applySessionOverlays(materializeSessionTree(tree), context);
    return { sessions: materialized, skipReason: null };
  }

  function parseSessionsFromTarget(targetPath, externalIdHint, context) {
    if (!targetPath || !existsSync(targetPath)) {
      return { sessions: [], skipReason: "missing_source" };
    }
    const summaryStore = summaryStoreFor(context);
    const flavor = detectClientFlavor(targetPath);
    try {
      const stat = statSync(targetPath);
      if (stat.isFile()) {
        if (targetPath.endsWith(".db")) {
          const metaP = targetPath.replace(/\.db$/, ".meta");
          if (isInternalSessionMeta(metaP)) return { sessions: [], skipReason: "internal_session_meta" };
          if (!hasValidConversationSteps(targetPath)) return { sessions: [], skipReason: "no_valid_steps" };

          const externalId = externalIdHint || path.basename(targetPath, ".db");
          emitProgress({
            stage: "parse",
            operation: "syncing_session_db",
            path: `${externalId} (${path.basename(targetPath)})`,
            current: 1,
            total: 1,
          });
          const parsed = parseSqliteDb(targetPath);
          const turns = displayTurns(parsed.turns);
          if (!turns.length) return { sessions: [], skipReason: "no_turns" };
          if (isInternalExecutionPath(parsed.projectPath)) return { sessions: [], skipReason: "internal_execution" };
          if (isSyntheticWorkOrderText(turns[0]?.user_text)) return { sessions: [], skipReason: "synthetic_work_order" };
          const title = summaryStore.getSummaryTitle(externalId) || titleFromUserText(turns[0]?.user_text);
          const session = {
            external_id: externalId,
            title,
            project_path: summaryStore.resolveProjectPath(parsed.projectPath ?? inferProjectPath(turns), externalId),
            started_at: turns[0]?.started_at ?? null,
            updated_at: turns.at(-1)?.ended_at ?? turns.at(-1)?.started_at ?? null,
            source_locator: targetPath,
            source_fingerprint: appendPolicyFingerprint(sessionVersionToken(targetPath, externalId)),
            execution_origin: flavor,
            turns,
          };
          return { sessions: applySessionOverlays([session], context), skipReason: null };
        }

        emitProgress({
          stage: "parse",
          operation: "parsing_transcript",
          path: path.basename(targetPath),
          current: 1,
          total: 1,
        });
        const externalId = externalIdHint || path.basename(path.resolve(targetPath, "../../..")) || "antigravity-session";
        return buildSessionsForConversationDir(conversationDirForTranscript(targetPath), externalId, context);
      }

      const transcriptInDir = findTranscriptFile(targetPath);
      if (transcriptInDir) {
        const externalId = externalIdHint || path.basename(targetPath) || "antigravity-session";
        emitProgress({
          stage: "parse",
          operation: "parsing_transcript",
          path: `${externalId}/${path.basename(transcriptInDir)}`,
          current: 1,
          total: 1,
        });
        return buildSessionsForConversationDir(targetPath, externalId, context);
      }
    } catch (error) {
      emitWarning(`Antigravity native parse_error (${targetPath}): ${error instanceof Error ? error.message : String(error)}`);
      return { sessions: [], skipReason: "parse_error" };
    }
    return { sessions: [], skipReason: "not_found" };
  }

  return {
    id: "native",

    matchesLocation() {
      return { matched: true, exclusive: false };
    },

    matchesTarget(params, context) {
      if (context?.exclusiveHostId && context.exclusiveHostId !== "native") {
        return false;
      }
      if (typeof params?.source_locator === "string" && params.source_locator.startsWith("t3code://")) {
        return false;
      }
      if (typeof params?.session_id === "string" && params.session_id.startsWith("t3code:")) {
        return false;
      }
      return true;
    },

    listDescriptors(context) {
      const location = expandPath(context.input.source?.location);
      const roots = resolveCandidateRoots(location);
      const summaryStore = summaryStoreFor(context);
      const seenExternalIds = new Set();
      const descriptors = [];

      for (const root of roots) {
        const flavor = detectClientFlavor(root);
        if (flavor === "antigravity-acp") continue;
        const sumDbPath = path.join(root, "conversation_summaries.db");

        if (existsSync(sumDbPath)) {
          const rows = readConversationSummaryRows(sumDbPath);
          for (const row of rows) {
            const id = row.conversation_id;
            if (!id || seenExternalIds.has(id)) continue;
            if (isSyntheticWorkOrderText(row.title)) continue;
            seenExternalIds.add(id);

            let locator = null;
            for (const candidateRoot of roots) {
              const transcript = findTranscriptFile(path.join(candidateRoot, "brain", id));
              if (transcript) {
                locator = transcript;
                break;
              }
              const dbF = path.join(candidateRoot, "conversations", `${id}.db`);
              if (existsSync(dbF)) {
                locator = dbF;
                break;
              }
            }
            if (!locator) continue;
            if (locator.endsWith(".db")) {
              if (typeof row.step_count === "number" && row.step_count <= 0) continue;
              const metaP = locator.replace(/\.db$/, ".meta");
              if (isInternalSessionMeta(metaP) || !hasValidConversationSteps(locator)) continue;
            }

            const updatedAt = row.last_modified_time
              ? new Date(row.last_modified_time).toISOString()
              : new Date().toISOString();
            const descriptor = applyDescriptorOverlays({
              external_id: id,
              title: row.title || undefined,
              updated_at: updatedAt,
              source_locator: locator,
              version_token: appendPolicyFingerprint(sessionVersionToken(locator, row.last_modified_time || id)),
            }, context);
            descriptors.push(descriptor);
          }
        }

        const brainDir = path.join(root, "brain");
        if (existsSync(brainDir)) {
          try {
            for (const entry of readdirSync(brainDir, { withFileTypes: true })) {
              if (!entry.isDirectory() || !isUuidDir(entry.name)) continue;
              const id = entry.name;
              if (seenExternalIds.has(id)) continue;
              const metaJson = path.join(brainDir, id, "meta.json");
              const dotMeta = path.join(brainDir, id, ".meta");
              const subagentMeta = isSubagentSessionMeta(metaJson) || isSubagentSessionMeta(dotMeta);
              if (!subagentMeta && (isInternalSessionMeta(metaJson) || isInternalSessionMeta(dotMeta))) continue;
              const transcript = findTranscriptFile(path.join(brainDir, id));
              if (transcript) {
                seenExternalIds.add(id);
                const st = statSync(transcript);
                const descriptor = applyDescriptorOverlays({
                  external_id: id,
                  title: summaryStore.getSummaryTitle(id, [root]) || undefined,
                  updated_at: st.mtime.toISOString(),
                  source_locator: transcript,
                  version_token: appendPolicyFingerprint(sessionVersionToken(transcript, id)),
                }, context);
                descriptors.push(descriptor);
              }
            }
          } catch {}
        }

        const convDir = path.join(root, "conversations");
        if (existsSync(convDir)) {
          try {
            for (const entry of readdirSync(convDir, { withFileTypes: true })) {
              if (!entry.isFile() || !entry.name.endsWith(".db")) continue;
              const id = entry.name.slice(0, -3);
              if (!isUuidDir(id) || seenExternalIds.has(id)) continue;
              const full = path.join(convDir, entry.name);
              const metaP = path.join(convDir, `${id}.meta`);
              if (isInternalSessionMeta(metaP)) continue;
              if (!hasValidConversationSteps(full)) continue;

              seenExternalIds.add(id);
              const st = statSync(full);
              const descriptor = applyDescriptorOverlays({
                external_id: id,
                title: summaryStore.getSummaryTitle(id, [root]) || undefined,
                updated_at: st.mtime.toISOString(),
                source_locator: full,
                version_token: appendPolicyFingerprint(sessionVersionToken(full, id)),
              }, context);
              descriptors.push(descriptor);
            }
          } catch {}
        }
      }

      return descriptors;
    },

    readSession(params, context) {
      const requestedLocator = expandPath(params?.source_locator);
      const requestedSessionId = params?.session_id ?? null;

      let resolvedLocator = null;
      let lastSkipReason = null;
      if (requestedLocator && existsSync(requestedLocator)) {
        resolvedLocator = path.resolve(requestedLocator);
        const result = parseSessionsFromTarget(requestedLocator, requestedSessionId, context);
        if (result.sessions.length) return { sessions: result.sessions, skipReason: null };
        lastSkipReason = result.skipReason;
        if (!requestedSessionId) return { sessions: [], skipReason: lastSkipReason };
      }

      const location = expandPath(context.input.source?.location);
      const roots = resolveCandidateRoots(location);

      if (requestedSessionId) {
        let specificSkipReason = lastSkipReason;
        const candidates = [];
        if (location) {
          candidates.push(
            path.join(location, "brain", requestedSessionId),
            path.join(location, requestedSessionId),
            path.join(location, "conversations", `${requestedSessionId}.db`),
            path.join(location, `${requestedSessionId}.db`),
          );
          try {
            if (existsSync(location) && (statSync(location).isFile() || Boolean(findTranscriptFile(location)))) {
              candidates.push(location);
            }
          } catch {}
        }
        for (const root of roots) {
          candidates.push(
            path.join(root, "brain", requestedSessionId, ".system_generated", "logs", "transcript_full.jsonl"),
            path.join(root, "brain", requestedSessionId, ".system_generated", "logs", "transcript.jsonl"),
            path.join(root, "brain", requestedSessionId),
            path.join(root, "conversations", `${requestedSessionId}.db`),
          );
        }

        const seenCandidates = new Set(resolvedLocator ? [resolvedLocator] : []);
        for (const candidate of candidates) {
          const canonical = path.resolve(candidate);
          if (seenCandidates.has(canonical)) continue;
          seenCandidates.add(canonical);
          if (!existsSync(candidate)) continue;
          const result = parseSessionsFromTarget(candidate, requestedSessionId, context);
          if (result.sessions.length) return { sessions: result.sessions, skipReason: null };
          if (!specificSkipReason || (result.skipReason && result.skipReason !== "not_found")) {
            specificSkipReason = result.skipReason;
          }
        }
        return {
          sessions: [],
          skipReason: specificSkipReason || lastSkipReason || "not_found",
        };
      }

      if (location && !requestedLocator) {
        return parseSessionsFromTarget(location, null, context);
      }

      return { sessions: [], skipReason: lastSkipReason || "not_found" };
    },
  };
}
