/**
 * @file Codex recursive session forest builder with cycle detection and max depth 4.
 * Uses `host.fs.*`, `host.warn`, and `host.path.isInternalExecutionPath`.
 */
import {
  parseSubagentSpawn,
  rowIsSubagent,
  rowTitleOf,
  SUBAGENT_PLACEHOLDER_PROMPT,
  subagentAnchorPart,
  subagentNicknameFromSpawn,
  subagentPurpose,
  subagentRoleFromSpawn,
  subagentTaskPrompt,
  summarizeChildSession,
} from "./subagents.mjs";
import { filesVersionToken, safeStat, sanitizeSessionShortTitle, textPart } from "./rollout/json-text.mjs";
import { displayTurns } from "./rollout/protocol-runtime.mjs";
import { resolveRolloutPath, rolloutFilesForSession, streamStableRollout } from "./rollout/files.mjs";
import { createRolloutTurnParser } from "./rollout/turns.mjs";

/** 子代理线程树的最大展开层数，超过后壳化为叶子会话 */
export const MAX_SUBAGENT_DEPTH = 4;

function inferProjectPath(turns) {
  for (const turn of turns) {
    for (const part of turn.parts ?? []) {
      if (part.cwd?.trim()) return part.cwd;
    }
  }
  return null;
}

export function parseRowRollout(host, row, sourceLocation = null) {
  const rolloutPath = resolveRolloutPath(host, row.rollout_path, sourceLocation);
  if (!rolloutPath || !safeStat(host, rolloutPath)?.isFile) return null;
  const files = rolloutFilesForSession(host, rolloutPath, String(row.id), sourceLocation);
  if (!files.length) return null;
  const { parsed, versionToken } = streamStableRollout(host, files, row.updated_at, (forEachLine) => {
    const parser = createRolloutTurnParser(host);
    forEachLine((line) => parser.pushLine(line));
    return parser.finish();
  });
  return { rolloutPath, files, versionToken, parsed };
}

export function buildShellChildSession(host, row, spawn, parentExternalId) {
  const externalId = String(row.id);
  const updatedAt = row.updated_at == null ? null : String(row.updated_at);
  const title = rowTitleOf(row, spawn);
  const agentRole = subagentRoleFromSpawn(spawn);
  const model = row.model == null ? null : String(row.model);
  const summaryText = [
    title ? `子代理「${title}」的会话源文件已清理，仅保留元数据摘要。` : "子代理会话源文件已清理，仅保留元数据摘要。",
    agentRole ? `角色：${agentRole}。` : null,
    model ? `模型：${model}。` : null,
  ].filter(Boolean).join(" ");
  const turn = {
    external_id: `${externalId}-summary`,
    turn_index: 0,
    user_text: title || SUBAGENT_PLACEHOLDER_PROMPT,
    title: null,
    started_at: updatedAt,
    ended_at: updatedAt,
    model,
    _protocol_classified: true,
    parts: [textPart("assistant", summaryText)].filter(Boolean),
  };
  return {
    external_id: externalId,
    title,
    project_path: row.cwd == null ? null : String(row.cwd),
    started_at: updatedAt,
    updated_at: updatedAt,
    source_locator: null,
    source_fingerprint: filesVersionToken(host, [], updatedAt),
    user_visible: false,
    execution_origin: "subagent",
    execution_purpose: subagentPurpose({
      parentExternalId,
      parentTurnIndex: null,
      agentRole,
      spawnAnchor: externalId,
    }),
    turns: [turn],
  };
}

export function buildChildSessionFromRollout(row, parsed, turns, rollout, spawn, parentExternalId) {
  const externalId = String(row.id);
  const taskPrompt = subagentTaskPrompt(parsed.turns);
  if (!taskPrompt) {
    // Kept quiet-warn via host.warn (captured into run_result.warnings)
    if (typeof parsed._warn === "function") {
      parsed._warn(`subagent ${externalId} has no readable task prompt in its rollout; placeholder text used`);
    }
  }
  const sourceTurns = turns.length > 0 ? turns : parsed.turns;
  const first = sourceTurns[0] ?? null;
  const last = sourceTurns.at(-1) ?? null;
  const model = sourceTurns.map((turn) => turn.model).find(Boolean)
    ?? (row.model == null ? null : String(row.model));
  const childTurn = {
    external_id: `${externalId}-turn-1`,
    turn_index: 0,
    user_text: taskPrompt ?? SUBAGENT_PLACEHOLDER_PROMPT,
    title: subagentNicknameFromSpawn(spawn),
    started_at: first?.started_at ?? (row.updated_at == null ? null : String(row.updated_at)),
    ended_at: last?.ended_at ?? last?.started_at ?? first?.started_at ?? (row.updated_at == null ? null : String(row.updated_at)),
    model,
    _protocol_classified: true,
    parts: sourceTurns
      .flatMap((turn) => (Array.isArray(turn.parts) ? turn.parts : []))
      .filter((part) => part?.content_card?.kind !== "prompt_envelope"),
  };
  const title = rowTitleOf(row, spawn) ?? sanitizeSessionShortTitle(taskPrompt) ?? null;
  return {
    external_id: externalId,
    title,
    project_path: parsed.projectPath ?? inferProjectPath(sourceTurns) ?? (row.cwd == null ? null : String(row.cwd)),
    started_at: childTurn.started_at,
    updated_at: childTurn.ended_at,
    source_locator: rollout.files.length > 1 ? rollout.files[rollout.files.length - 1] : rollout.rolloutPath,
    source_fingerprint: rollout.versionToken,
    user_visible: false,
    execution_origin: "subagent",
    execution_purpose: subagentPurpose({
      parentExternalId,
      parentTurnIndex: null,
      agentRole: subagentRoleFromSpawn(spawn),
      spawnAnchor: externalId,
    }),
    turns: [childTurn],
  };
}

export function placeholderChildSession(host, row, spawn, parentExternalId) {
  const externalId = String(row.id);
  const updatedAt = row.updated_at == null ? null : String(row.updated_at);
  return {
    external_id: externalId,
    title: rowTitleOf(row, spawn),
    project_path: row.cwd == null ? null : String(row.cwd),
    started_at: updatedAt,
    updated_at: updatedAt,
    source_locator: null,
    source_fingerprint: filesVersionToken(host, [], updatedAt),
    user_visible: false,
    execution_origin: "subagent",
    execution_purpose: subagentPurpose({
      parentExternalId,
      parentTurnIndex: null,
      agentRole: subagentRoleFromSpawn(spawn),
      spawnAnchor: externalId,
    }),
    turns: [],
  };
}

export function anchorHostTurn(turns, startedAt, parentTurnId) {
  if (!turns.length) return null;
  if (parentTurnId != null) {
    const explicit = turns.find((turn) => String(turn.external_id) === String(parentTurnId));
    if (explicit) return explicit;
  }
  const target = startedAt ? new Date(startedAt).getTime() : Number.NaN;
  if (Number.isNaN(target)) return turns[0];
  let hostTurn = null;
  for (const turn of turns) {
    const time = turn.started_at ? new Date(turn.started_at).getTime() : Number.NaN;
    if (!Number.isNaN(time) && time <= target) hostTurn = turn;
  }
  return hostTurn ?? turns[0];
}

export function linkChildAnchor(parentTurns, { row, spawn, session, parentExternalId }) {
  const hostTurn = anchorHostTurn(
    parentTurns,
    session?.started_at ?? (row.updated_at == null ? null : String(row.updated_at)),
    spawn?.parent_turn_id,
  );
  if (!hostTurn) return;
  const summary = summarizeChildSession(session?.turns ?? []);
  const externalId = String(row.id);
  const anchor = subagentAnchorPart({
    childExternalId: externalId,
    spawnAnchor: externalId,
    agentRole: subagentRoleFromSpawn(spawn),
    title: rowTitleOf(row, spawn),
    reportSummary: summary.reportSummary,
    model: summary.model ?? (row.model == null ? null : String(row.model)),
    stepCount: summary.stepCount,
  });
  hostTurn.parts.push(anchor);
  if (session) {
    session.execution_purpose = subagentPurpose({
      parentExternalId,
      parentTurnIndex: hostTurn.turn_index,
      agentRole: subagentRoleFromSpawn(spawn),
      spawnAnchor: externalId,
    });
  }
}

export function buildSessionForest(host, { roots, hierarchy, sourceLocation = null }) {
  const sessionsById = new Map();
  const building = new Set();

  const build = (rowId, depth, ancestry) => {
    if (sessionsById.has(rowId)) return sessionsById.get(rowId);
    if (building.has(rowId)) return null;
    const row = hierarchy.rowById.get(rowId);
    if (!row) return null;
    building.add(rowId);

    const isSubagent = rowIsSubagent(row);
    const spawn = parseSubagentSpawn(row.source);
    const parentExternalId = hierarchy.parentByChild.get(rowId)
      ?? (spawn?.parent_thread_id != null ? String(spawn.parent_thread_id) : null)
      ?? (spawn?.parent_id != null ? String(spawn.parent_id) : null);

    const rollout = parseRowRollout(host, row, sourceLocation);
    let session = null;
    if (!rollout) {
      if (!isSubagent) {
        building.delete(rowId);
        return null;
      }
      session = buildShellChildSession(host, row, spawn, parentExternalId);
    } else {
      const turns = displayTurns(rollout.parsed.turns);
      if (!turns.length) {
        if (!isSubagent) {
          building.delete(rowId);
          return null;
        }
        session = buildShellChildSession(host, row, spawn, parentExternalId);
        session.source_locator = rollout.files.length > 1
          ? rollout.files[rollout.files.length - 1]
          : rollout.rolloutPath;
        session.source_fingerprint = rollout.versionToken;
      } else if (isSubagent) {
        rollout.parsed._warn = (msg) => host.warn(msg);
        session = buildChildSessionFromRollout(row, rollout.parsed, turns, rollout, spawn, parentExternalId);
      } else {
        const projectPath = rollout.parsed.projectPath ?? inferProjectPath(turns);
        if (host.path.isInternalExecutionPath(projectPath)) {
          building.delete(rowId);
          return null;
        }
        session = {
          external_id: String(row.id),
          title: (row.title == null || !String(row.title).trim())
            ? (sanitizeSessionShortTitle(turns[0]?.user_text) || null)
            : String(row.title).trim(),
          project_path: projectPath,
          started_at: turns[0]?.started_at ?? null,
          updated_at: turns.at(-1)?.ended_at ?? turns.at(-1)?.started_at ?? (row.updated_at == null ? null : String(row.updated_at)),
          source_locator: rollout.files.length > 1 ? rollout.files[rollout.files.length - 1] : rollout.rolloutPath,
          source_fingerprint: rollout.versionToken,
          user_visible: true,
          execution_origin: "user",
          execution_purpose: null,
          turns,
        };
      }
    }

    if (depth <= MAX_SUBAGENT_DEPTH) {
      for (const childRow of hierarchy.childrenByParent.get(rowId) ?? []) {
        const childId = String(childRow.id);
        const childDepth = depth + 1;
        let childSession = null;
        if (ancestry.has(childId) || building.has(childId)) {
          host.warn(`subagent ${childId} is already expanded (cycle); kept as a leaf session`);
        } else {
          childSession = build(childId, childDepth, new Set(ancestry).add(rowId));
        }
        if (childDepth > MAX_SUBAGENT_DEPTH) {
          host.warn(`subagent ${childId} exceeds the depth limit of ${MAX_SUBAGENT_DEPTH}; kept as a leaf session`);
        }
        if (!childSession) {
          childSession = placeholderChildSession(host, childRow, parseSubagentSpawn(childRow.source), rowId);
        }
        linkChildAnchor(session.turns, {
          row: childRow,
          spawn: parseSubagentSpawn(childRow.source),
          session: childSession,
          parentExternalId: rowId,
        });
      }
    }

    building.delete(rowId);
    sessionsById.set(rowId, session);
    return session;
  };

  for (const root of roots) build(String(root.id), 0, new Set());
  return sessionsById;
}

export function topAncestorId(rowId, hierarchy) {
  let current = String(rowId);
  const seen = new Set();
  while (hierarchy.parentByChild.has(current) && !seen.has(current)) {
    seen.add(current);
    current = String(hierarchy.parentByChild.get(current));
    if (!hierarchy.rowById.has(current)) break;
  }
  return current;
}

export function collectDescendantSessions(rowId, hierarchy, sessionsById) {
  const out = [];
  const seen = new Set([String(rowId)]);
  const walk = (currentId) => {
    for (const childRow of hierarchy.childrenByParent.get(currentId) ?? []) {
      const childId = String(childRow.id);
      if (seen.has(childId)) continue;
      seen.add(childId);
      const session = sessionsById.get(childId);
      if (session) out.push(session);
      walk(childId);
    }
  };
  walk(String(rowId));
  return out;
}
