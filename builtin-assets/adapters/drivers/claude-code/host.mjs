/**
 * @file Native Claude Code session discovery, claimed-ID / subagent-parent masking, and bundle builder.
 */
import { parseJsonl } from "./turns.mjs";
import {
  basenameOf,
  collapseWhitespace,
  collectJsonlFiles,
  compactObject,
  fileVersionToken,
  isInternalExecutionPath,
  isSubagentSessionPath,
  joinPath,
  projectPathFromValue,
  readStableJsonlLines,
  safeStat,
  sanitizeSessionShortTitle,
} from "./fields.mjs";
import {
  agentIdFromFilePath,
  discoverSubagentFiles,
  linkChildrenToAnchors,
  readSubagentMeta,
  resolveParentExternalIdForSubagent,
  SUBAGENT_INLINE_LOCATOR_MARKER,
  subagentExternalId,
  subagentMetaIndex,
} from "./subagents.mjs";

function parentNativeIdForFile(filePath) {
  return basenameOf(filePath, ".jsonl") || "claude-session";
}

function inferProjectPathFromTurns(turns) {
  for (const turn of turns) {
    for (const part of turn.parts ?? []) {
      if (part.cwd?.trim()) return part.cwd.trim();
    }
  }
  return null;
}

function clearSystemPromptKind(turns) {
  for (const turn of turns ?? []) {
    delete turn.prompt_kind;
    delete turn.prompt_tag;
  }
  return turns;
}

function resolveSessionTitle(parsed, turns, filePath) {
  if (parsed?.title?.trim()) return parsed.title.trim();
  if (parsed?.summary?.trim()) return sanitizeSessionShortTitle(parsed.summary);
  const promptTitle = sanitizeSessionShortTitle(turns[0]?.user_text);
  if (promptTitle) return promptTitle;
  const parts = String(filePath ?? "").replace(/\\/g, "/").split("/");
  const parentName = parts.length >= 2 ? parts[parts.length - 2] : "";
  return parentName ? parentName.replaceAll("-", "/") : null;
}

function isSubstantiveOutput(turn) {
  if (!turn || !Array.isArray(turn.parts)) return false;
  return turn.parts.some((part) => {
    if (!part) return false;
    if (part.content_card?.kind === "prompt_envelope") return false;
    if (part.role === "user") return false;
    if (part.role === "system" && part.kind === "metadata") return false;
    return true;
  });
}

function displayTurns(turns) {
  return turns
    .filter((turn) => isSubstantiveOutput(turn)
      || (turn?.prompt_kind !== "system" && Boolean(String(turn?.user_text ?? "").trim())))
    .map((turn, index) => ({ ...turn, turn_index: index }));
}

export function isNativeFileClaimed(host, filePath, skipNativeIds) {
  if (!skipNativeIds || skipNativeIds.size === 0 || !filePath) return false;
  if (isSubagentSessionPath(filePath)) {
    return skipNativeIds.has(resolveParentExternalIdForSubagent(host, filePath))
      || skipNativeIds.has(parentNativeIdForFile(filePath));
  }
  return skipNativeIds.has(parentNativeIdForFile(filePath));
}

export function buildSubagentSession(host, agentFile, parentExternalId) {
  const agentId = agentIdFromFilePath(agentFile);
  const meta = readSubagentMeta(host, agentFile);
  const { lines, versionToken } = readStableJsonlLines(host, agentFile);
  const parsed = parseJsonl(host, lines, { parentExternalId, ignoreSidechain: true });
  const turns = clearSystemPromptKind(displayTurns(parsed.turns));
  if (!turns.length) return null;
  const projectPath = parsed.projectPath ?? inferProjectPathFromTurns(turns);
  const title = collapseWhitespace(meta?.description) || resolveSessionTitle(parsed, turns, agentFile);
  return {
    external_id: subagentExternalId(parentExternalId, agentId),
    title,
    project_path: projectPath,
    started_at: turns[0]?.started_at ?? null,
    updated_at: turns.at(-1)?.ended_at ?? turns.at(-1)?.started_at ?? null,
    source_locator: agentFile,
    source_fingerprint: versionToken,
    user_visible: false,
    execution_origin: "subagent",
    execution_purpose: JSON.stringify(compactObject({
      parent_external_id: parentExternalId,
      agent_role: meta?.agentType ?? null,
      spawn_anchor: meta?.toolUseId ?? null,
    })),
    turns,
  };
}

function buildInlineSubagentSession(host, agentId, rawRows, parentExternalId, parentFilePath) {
  const parsed = parseJsonl(host, rawRows, { parentExternalId, ignoreSidechain: true });
  const turns = clearSystemPromptKind(displayTurns(parsed.turns));
  if (!turns.length) return null;
  return {
    external_id: subagentExternalId(parentExternalId, agentId),
    title: resolveSessionTitle(parsed, turns, parentFilePath),
    project_path: parsed.projectPath ?? inferProjectPathFromTurns(turns),
    started_at: turns[0]?.started_at ?? null,
    updated_at: turns.at(-1)?.ended_at ?? turns.at(-1)?.started_at ?? null,
    source_locator: `${parentFilePath}${SUBAGENT_INLINE_LOCATOR_MARKER}${agentId}`,
    source_fingerprint: null,
    user_visible: false,
    execution_origin: "subagent",
    execution_purpose: JSON.stringify(compactObject({
      parent_external_id: parentExternalId,
      agent_role: "Sidechain Subagent",
      spawn_anchor: null,
    })),
    turns,
  };
}

export function buildParentSessionWithChildren(host, filePath, options = {}) {
  const nativeExternalId = parentNativeIdForFile(filePath);
  const parentExternalId = options.parentExternalId ?? nativeExternalId;
  const mainExternalId = options.mainExternalId ?? parentExternalId;
  const agentFiles = discoverSubagentFiles(host, filePath);
  const { lines, versionToken } = readStableJsonlLines(host, filePath);
  const parsed = parseJsonl(host, lines, {
    parentExternalId,
    subagentMetaByToolUseId: subagentMetaIndex(host, agentFiles),
    collectSidechain: true,
  });
  const turns = displayTurns(parsed.turns);
  if (!turns.length) return [];
  const projectPath = parsed.projectPath ?? inferProjectPathFromTurns(turns) ?? projectPathFromValue(parsed);
  if (isInternalExecutionPath(host, projectPath)) return [];

  const children = agentFiles
    .map((agentFile) => buildSubagentSession(host, agentFile, parentExternalId))
    .filter(Boolean);
  for (const [agentId, bucket] of parsed.sidechain) {
    const inline = buildInlineSubagentSession(host, agentId, bucket.rows, parentExternalId, filePath);
    if (inline) children.push(inline);
  }
  linkChildrenToAnchors(turns, children);

  return [{
    external_id: mainExternalId,
    title: resolveSessionTitle(parsed, turns, filePath),
    project_path: projectPath,
    started_at: turns[0]?.started_at ?? null,
    updated_at: turns.at(-1)?.ended_at ?? turns.at(-1)?.started_at ?? null,
    source_locator: filePath,
    source_fingerprint: versionToken,
    user_visible: true,
    execution_origin: options.originOverride ?? "user",
    execution_purpose: null,
    turns,
  }, ...children];
}

export function buildSessionsFromFile(host, filePath, options = {}) {
  if (!filePath || !safeStat(host, filePath)?.isFile) return [];
  if (isSubagentSessionPath(filePath)) {
    const child = buildSubagentSession(
      host,
      filePath,
      options.parentExternalId ?? resolveParentExternalIdForSubagent(host, filePath),
    );
    return child ? [child] : [];
  }
  return buildParentSessionWithChildren(host, filePath, options);
}

export function listNativeSessions(host, roots, skipNativeIds = null) {
  const seen = new Set();
  const descriptors = [];
  for (const root of roots) {
    for (const filePath of collectJsonlFiles(host, root)) {
      if (isNativeFileClaimed(host, filePath, skipNativeIds)) continue;
      const st = safeStat(host, filePath);
      if (!st) continue;
      const updatedAt = st.mtimeMs != null ? new Date(st.mtimeMs).toISOString() : null;
      const isSub = isSubagentSessionPath(filePath);
      const externalId = isSub
        ? subagentExternalId(resolveParentExternalIdForSubagent(host, filePath), agentIdFromFilePath(filePath))
        : parentNativeIdForFile(filePath);
      if (seen.has(externalId)) continue;
      seen.add(externalId);
      descriptors.push({
        external_id: externalId,
        updated_at: updatedAt,
        source_locator: filePath,
        version_token: fileVersionToken(host, filePath, st),
        ...(isSub ? { is_subagent: true } : {}),
      });
    }
  }
  return descriptors;
}

export function readNativeSessions(host, roots, { sessionId = null, sourceLocator = null, skipNativeIds = null } = {}) {
  const requestedLocator = sourceLocator ? host.path.normalize(host.path.expandHome(sourceLocator)) : null;
  if (requestedLocator && safeStat(host, requestedLocator)?.isFile) {
    if (isNativeFileClaimed(host, requestedLocator, skipNativeIds)) {
      return { sessions: [], skipped: [{ external_id: sessionId || parentNativeIdForFile(requestedLocator), reason: "claimed_by_t3code" }] };
    }
    return { sessions: buildSessionsFromFile(host, requestedLocator), skipped: [] };
  }

  if (sessionId && skipNativeIds?.has(sessionId)) {
    return { sessions: [], skipped: [{ external_id: sessionId, reason: "claimed_by_t3code" }] };
  }

  if (sessionId) {
    for (const root of roots) {
      for (const candidate of [
        joinPath(root, `${sessionId}.jsonl`),
        joinPath(root, "projects", `${sessionId}.jsonl`),
      ]) {
        if (safeStat(host, candidate)?.isFile) {
          return { sessions: buildSessionsFromFile(host, candidate), skipped: [] };
        }
      }
    }
  }

  const seen = new Set();
  const sessions = [];
  for (const root of roots) {
    const matched = collectJsonlFiles(host, root).filter((filePath) => (
      !sessionId || basenameOf(filePath, ".jsonl") === String(sessionId)
    ));
    for (const filePath of matched) {
      if (isNativeFileClaimed(host, filePath, skipNativeIds)) continue;
      for (const session of buildSessionsFromFile(host, filePath)) {
        if (seen.has(session.external_id)) continue;
        seen.add(session.external_id);
        sessions.push(session);
      }
    }
  }
  return {
    sessions,
    skipped: sessions.length === 0 && sessionId ? [{ external_id: sessionId, reason: "no_turns" }] : [],
  };
}
