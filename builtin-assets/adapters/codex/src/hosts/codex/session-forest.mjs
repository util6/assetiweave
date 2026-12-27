import { appendPolicyFingerprint } from "../../../payload-policy.mjs";
import { existsSync } from "node:fs";
import { isInternalExecutionPath } from "../../lib/paths.mjs";
import { emit, filesVersionToken } from "../../lib/protocol.mjs";
import { displayTurns, sanitizeSessionShortTitle, textPart } from "../../lib/text-budget.mjs";
import { inferProjectPath } from "../../domain/project-path.mjs";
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
} from "../../domain/subagents.mjs";
import { readStableRolloutLines, resolveRolloutPath, rolloutFilesForSession } from "../../raw/rollout-files.mjs";
import { normalizeTurns } from "../../raw/rollout-turns.mjs";

/** 子代理线程树的最大展开层数，超过后壳化为叶子会话 */
export const MAX_SUBAGENT_DEPTH = 4;

/**
 * 解析某个 thread 行的 rollout 文件。
 * @param {object} row - threads 行
 * @param {string|null} [sourceLocation=null] - 数据源路径
 * @returns {{ rolloutPath: string, files: string[], versionToken: string, parsed: object }|null}
 */
export function parseRowRollout(row, sourceLocation = null) {
  const rolloutPath = resolveRolloutPath(row.rollout_path, sourceLocation);
  if (!rolloutPath || !existsSync(rolloutPath)) return null;
  const files = rolloutFilesForSession(rolloutPath, String(row.id), sourceLocation);
  if (!files.length) return null;
  const { lines, versionToken } = readStableRolloutLines(files, row.updated_at);
  return { rolloutPath, files, versionToken, parsed: normalizeTurns(lines) };
}

/**
 * 构造壳子会话：子代理 rollout 已被宿主清理时，仍用 threads 元数据产出一个
 * 单轮摘要，保证父锚点点击不会 404。
 */
export function buildShellChildSession(row, spawn, parentExternalId) {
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
    parts: [textPart("assistant", summaryText)].filter(Boolean),
  };
  return {
    external_id: externalId,
    title,
    project_path: row.cwd == null ? null : String(row.cwd),
    started_at: updatedAt,
    updated_at: updatedAt,
    source_locator: null,
    // rollout 不存在时以含 schema 版本的 updated_at 哈希作为稳定指纹，重同步不会抖动。
    source_fingerprint: appendPolicyFingerprint(filesVersionToken([], updatedAt)),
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

/**
 * 把子线程 rollout 组装为独立子会话：`#T1` 承载全量委派 Prompt、工具链与最终汇报，
 * 不再向父会话混入任何 turn_kind 伪轮次。
 */
export function buildChildSessionFromRollout(row, parsed, turns, rollout, spawn, parentExternalId) {
  const externalId = String(row.id);
  const taskPrompt = subagentTaskPrompt(parsed.turns);
  if (!taskPrompt) {
    emit("warning", {
      message: `subagent ${externalId} has no readable task prompt in its rollout; placeholder text used`,
    });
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
    // 子代理会话只承载执行链；宿主上下文折叠卡片属于父轮次的 Prompt 语义，不混入子会话。
    parts: sourceTurns.flatMap((turn) => (Array.isArray(turn.parts) ? turn.parts : []))
      .filter((part) => part?.content_card?.kind !== "prompt_envelope"),
  };
  const title = rowTitleOf(row, spawn)
    ?? sanitizeSessionShortTitle(taskPrompt)
    ?? null;
  return {
    external_id: externalId,
    title,
    project_path: parsed.projectPath ?? inferProjectPath(sourceTurns) ?? (row.cwd == null ? null : String(row.cwd)),
    started_at: childTurn.started_at,
    updated_at: childTurn.ended_at,
    source_locator: rollout.files.length > 1 ? rollout.files[rollout.files.length - 1] : rollout.rolloutPath,
    source_fingerprint: appendPolicyFingerprint(rollout.versionToken),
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

export function placeholderChildSession(row, spawn, parentExternalId) {
  const externalId = String(row.id);
  const updatedAt = row.updated_at == null ? null : String(row.updated_at);
  return {
    external_id: externalId,
    title: rowTitleOf(row, spawn),
    project_path: row.cwd == null ? null : String(row.cwd),
    started_at: updatedAt,
    updated_at: updatedAt,
    source_locator: null,
    source_fingerprint: appendPolicyFingerprint(filesVersionToken([], updatedAt)),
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

/**
 * 按 `parent_turn_id` 精确锚定；缺失时按子线程启动时间选择父轮次。
 */
export function anchorHostTurn(turns, startedAt, parentTurnId) {
  if (!turns.length) return null;
  if (parentTurnId != null) {
    const explicit = turns.find((turn) => String(turn.external_id) === String(parentTurnId));
    if (explicit) return explicit;
  }
  const target = startedAt ? new Date(startedAt).getTime() : Number.NaN;
  if (Number.isNaN(target)) return turns[0];
  let host = null;
  for (const turn of turns) {
    const time = turn.started_at ? new Date(turn.started_at).getTime() : Number.NaN;
    if (!Number.isNaN(time) && time <= target) host = turn;
  }
  return host ?? turns[0];
}

/**
 * 在父轮次 parts 中追加轻量委派锚点，并把父轮次序号回写到子会话的
 * `execution_purpose.parent_turn_index`。
 */
export function linkChildAnchor(parentTurns, { row, spawn, session, parentExternalId }) {
  const host = anchorHostTurn(
    parentTurns,
    session?.started_at ?? (row.updated_at == null ? null : String(row.updated_at)),
    spawn?.parent_turn_id,
  );
  if (!host) return;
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
  host.parts.push(anchor);
  if (session) {
    session.execution_purpose = subagentPurpose({
      parentExternalId,
      parentTurnIndex: host.turn_index,
      agentRole: subagentRoleFromSpawn(spawn),
      spawnAnchor: externalId,
    });
  }
}

/**
 * 从一批根线程出发，递归建立“父会话 + 子代理会话”森林。
 *
 * 子代理不再作为 Turn 混入父数组：父轮次只追加 anchor Part，子线程本身是
 * 独立 Session；递归时锚点写在其直接父会话的轮次里。
 * @returns {Map<string, object>} external_id -> Session
 */
export function buildSessionForest({ roots, hierarchy, sourceLocation = null }) {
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

    const rollout = parseRowRollout(row, sourceLocation);
    let session = null;
    if (!rollout) {
      if (!isSubagent) {
        building.delete(rowId);
        return null;
      }
      session = buildShellChildSession(row, spawn, parentExternalId);
    } else {
      const turns = displayTurns(rollout.parsed.turns);
      if (!turns.length) {
        if (!isSubagent) {
          building.delete(rowId);
          return null;
        }
        session = buildShellChildSession(row, spawn, parentExternalId);
        session.source_locator = rollout.files.length > 1
          ? rollout.files[rollout.files.length - 1]
          : rollout.rolloutPath;
        session.source_fingerprint = appendPolicyFingerprint(rollout.versionToken);
      } else if (isSubagent) {
        session = buildChildSessionFromRollout(row, rollout.parsed, turns, rollout, spawn, parentExternalId);
      } else {
        const projectPath = rollout.parsed.projectPath ?? inferProjectPath(turns);
        if (isInternalExecutionPath(projectPath)) {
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
          source_fingerprint: appendPolicyFingerprint(rollout.versionToken),
          user_visible: true,
          execution_origin: "user",
          execution_purpose: null,
          turns,
        };
      }
    }

    // 递归：仅在未超过深度上限时继续展开；超限层保留为叶子会话并告警。
    if (depth <= MAX_SUBAGENT_DEPTH) {
      for (const childRow of hierarchy.childrenByParent.get(rowId) ?? []) {
        const childId = String(childRow.id);
        const childDepth = depth + 1;
        let childSession = null;
        if (ancestry.has(childId) || building.has(childId)) {
          emit("warning", {
            message: `subagent ${childId} is already expanded (cycle); kept as a leaf session`,
          });
        } else {
          childSession = build(childId, childDepth, new Set(ancestry).add(rowId));
        }
        if (childDepth > MAX_SUBAGENT_DEPTH) {
          emit("warning", {
            message: `subagent ${childId} exceeds the depth limit of ${MAX_SUBAGENT_DEPTH}; kept as a leaf session`,
          });
        }
        if (!childSession) {
          childSession = placeholderChildSession(childRow, parseSubagentSpawn(childRow.source), rowId);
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
