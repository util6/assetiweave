import { appendPolicyFingerprint } from "../../../payload-policy.mjs";
import { readStableValue } from "../../../stable-read.mjs";
import { existsSync } from "node:fs";
import { expandPath, isInternalExecutionPath } from "../../lib/paths.mjs";
import {
  compactObject,
  displayTurns,
  normalizeTimestamp,
  sanitizeSessionShortTitle,
  sessionVersionToken,
} from "../../lib/protocol.mjs";
import {
  linkChildrenToAnchors,
  parseSubagentTitle,
  summarizeChildTurns,
} from "../../domain/subagents.mjs";
import { readTurnsBySession } from "../../raw/session-turns.mjs";
import {
  childRowsForParents,
  listSessions,
  sessionQueryContext,
  sessionRowsById,
  topLevelSessionRows,
} from "./sqlite-sessions.mjs";

/**
 * 把一个子会话行组装成独立的 `Subagent Session`（ADR-0022）。
 *
 * `external_id` 直接用 OpenCode 原生 session id；父子溯源写进
 * `execution_purpose.parent_external_id`，后端入库时再折算成父会话主键。
 */
export function childSessionEntry(childRow, childTurns, dbPath, parentExternalId) {
  const parsed = parseSubagentTitle(childRow.title);
  const rawTitle = childRow.title == null ? null : String(childRow.title).trim();
  // 子代理会话已由 `execution_origin = "subagent"` 标明，委派 Prompt 永不标记为系统触发轮。
  const turns = (childTurns ?? []).map((turn) => {
    const { prompt_kind: _kind, prompt_tag: _tag, ...rest } = turn;
    return rest;
  });
  const title = parsed.description
    || sanitizeSessionShortTitle(turns[0]?.user_text)
    || rawTitle
    || null;
  return {
    parsed,
    summary: summarizeChildTurns(turns),
    agentRole: parsed.agentRole ?? null,
    spawnAnchor: null,
    parentTurnIndex: null,
    parentExternalId,
    session: {
      external_id: String(childRow.id),
      title,
      project_path: childRow.project_path == null ? null : String(childRow.project_path),
      started_at: normalizeTimestamp(turns[0]?.started_at) ?? null,
      updated_at: normalizeTimestamp(turns.at(-1)?.ended_at ?? turns.at(-1)?.started_at ?? childRow.updated_at),
      source_locator: dbPath,
      source_fingerprint: appendPolicyFingerprint(sessionVersionToken(childRow)),
      user_visible: false,
      execution_origin: "subagent",
      execution_purpose: null,
      turns,
    },
  };
}

/**
 * 解析一批顶层会话：每个父会话产出 `[父会话, ...直接子会话]`。
 *
 * 父会话的轮次只按真实人类提问切分；子代理派发步在 parts 序列的原位置
 * 保留一个 `kind = "subagent"` 锚点，不再产生 subagent / continuation 伪轮次。
 */
export function buildSessionBundles(rootRows, context, dbPath, excludeIds = new Set()) {
  const roots = rootRows
    .filter((row) => !isInternalExecutionPath(row.project_path))
    .filter((row) => !excludeIds.has(String(row.id)));
  if (roots.length === 0) return [];
  const rootIds = roots.map((row) => String(row.id));
  const childRows = childRowsForParents(context, dbPath, rootIds)
    .filter((row) => !isInternalExecutionPath(row.project_path))
    .filter((row) => !excludeIds.has(String(row.id)));
  const childrenByParent = new Map();
  for (const childRow of childRows) {
    const parentId = String(childRow.parent_id);
    const list = childrenByParent.get(parentId) ?? [];
    list.push(childRow);
    childrenByParent.set(parentId, list);
  }
  const turnsBySession = readTurnsBySession(
    dbPath,
    context,
    [...roots, ...childRows],
  );

  const bundles = [];
  for (const row of roots) {
    const sessionId = String(row.id);
    const parentTurns = displayTurns(turnsBySession.get(sessionId) ?? []);
    if (parentTurns.length === 0) continue;
    const childEntries = (childrenByParent.get(sessionId) ?? []).map((childRow) => childSessionEntry(
      childRow,
      displayTurns(turnsBySession.get(String(childRow.id)) ?? []),
      dbPath,
      sessionId,
    ));
    linkChildrenToAnchors(parentTurns, childEntries);
    const parentSession = {
      external_id: sessionId,
      title: (row.title == null || !String(row.title).trim())
        ? (sanitizeSessionShortTitle(parentTurns[0]?.user_text) || null)
        : String(row.title).trim(),
      project_path: row.project_path == null ? null : String(row.project_path),
      started_at: normalizeTimestamp(parentTurns[0]?.started_at) ?? null,
      updated_at: normalizeTimestamp(parentTurns.at(-1)?.ended_at ?? parentTurns.at(-1)?.started_at ?? row.updated_at),
      source_locator: dbPath,
      source_fingerprint: appendPolicyFingerprint(sessionVersionToken(row)),
      user_visible: true,
      execution_origin: "opencode",
      execution_purpose: null,
      turns: parentTurns,
    };
    bundles.push([parentSession, ...childEntries.map((entry) => entry.session)]);
  }
  return bundles;
}

export function buildOrphanChildSession(childRow, childTurns, dbPath, parentExternalId) {
  const entry = childSessionEntry(childRow, childTurns, dbPath, parentExternalId);
  entry.session.execution_purpose = JSON.stringify(compactObject({
    parent_external_id: parentExternalId,
    agent_role: entry.agentRole,
  }));
  return entry.session;
}

export function readSession({ sourceLocation = null, sessionId = null, excludeIds = null } = {}) {
  const requestedSessionId = sessionId ?? null;
  const excluded = excludeIds instanceof Set ? excludeIds : new Set(excludeIds ?? []);
  const dbPath = expandPath(sourceLocation);
  if (!dbPath || !existsSync(dbPath)) return [];
  const context = sessionQueryContext(dbPath);
  if (!context) return [];

  if (requestedSessionId && excluded.has(String(requestedSessionId))) return [];

  if (!requestedSessionId) {
    return buildSessionBundles(topLevelSessionRows(context, dbPath), context, dbPath, excluded).flat();
  }

  const readSnapshotToken = (parentIdHint) => {
    const rows = [];
    const current = sessionRowsById(context, dbPath, String(requestedSessionId));
    rows.push(...current);
    const targetRow = current[0] ?? null;
    if (targetRow && context.parentCol && targetRow.parent_id) {
      const parentRows = sessionRowsById(context, dbPath, String(targetRow.parent_id));
      rows.push(...parentRows);
      rows.push(...childRowsForParents(context, dbPath, [String(targetRow.parent_id)]));
    } else if (targetRow) {
      rows.push(...childRowsForParents(context, dbPath, [String(targetRow.id)]));
    } else if (parentIdHint) {
      rows.push(...sessionRowsById(context, dbPath, parentIdHint));
    }
    return rows
      .map((row) => [
        row.id ?? "",
        row.updated_at ?? "",
        row.message_version ?? "",
        row.part_version ?? "",
        row.v2_msg_count ?? "",
        row.v2_part_count ?? "",
        row.schema_version ?? "",
      ].join(":"))
      .sort()
      .join("|");
  };

  const initialRows = sessionRowsById(context, dbPath, String(requestedSessionId));
  if (initialRows.length === 0) return [];
  const initialParentId = (context.parentCol && initialRows[0].parent_id)
    ? String(initialRows[0].parent_id)
    : null;

  const stable = readStableValue({
    readToken: () => readSnapshotToken(initialParentId),
    readValue: () => {
      const targetRows = sessionRowsById(context, dbPath, String(requestedSessionId));
      if (targetRows.length === 0) return [];
      const target = targetRows[0];
      if (!context.parentCol || !target.parent_id) {
        return buildSessionBundles(targetRows, context, dbPath, excluded).flat();
      }

      // 直接读取子会话：连同父会话一起解析，才能得到与父会话打包时一致的
      // parent_turn_index / spawn_anchor；返回时只保留该子会话本身。
      const parentId = String(target.parent_id);
      const parentRows = sessionRowsById(context, dbPath, parentId);
      if (parentRows.length > 0) {
        for (const bundle of buildSessionBundles(parentRows, context, dbPath, excluded)) {
          const child = bundle.find((session) => session.external_id === String(target.id));
          if (child) return [child];
        }
      }
      const childTurns = displayTurns(
        readTurnsBySession(dbPath, context, [target])
          .get(String(target.id)) ?? [],
      );
      return [buildOrphanChildSession(target, childTurns, dbPath, parentId)];
    },
    label: `opencode:${requestedSessionId}`,
  });
  return stable.value;
}

export function createOpencodeHost() {
  return {
    listSessions,
    readSession,
  };
}
