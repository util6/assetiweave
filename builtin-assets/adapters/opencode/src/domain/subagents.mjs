import { collapseWhitespace, compactObject } from "../lib/protocol.mjs";

export const SUBAGENT_TITLE_SUFFIX = /\(@([^\s()]+)\s+subagent\)\s*$/i;
/** 汇报摘要上限：只用于父轮次锚点，完整汇报留在子会话里 */
export const SUBAGENT_REPORT_SUMMARY_MAX = 240;

export function summarizeReport(text, max = SUBAGENT_REPORT_SUMMARY_MAX) {
  const trimmed = String(text ?? "").trim();
  if (!trimmed) return null;
  if (trimmed.length <= max) return trimmed;
  return `${trimmed.slice(0, max).trim()}...`;
}

export function anchorText(title, summary) {
  const head = collapseWhitespace(title) || "子代理任务";
  return summary ? `[委派任务] ${head}\n[汇报结论] ${summary}` : `[委派任务] ${head}`;
}

/** 锚点 metadata 的稳定字段顺序，便于跨宿主对账与快照 diff。 */
export function orderedAnchorMetadata(metadata) {
  const ordered = {};
  if (metadata?.child_external_id) ordered.child_external_id = metadata.child_external_id;
  if (metadata?.agent_role) ordered.agent_role = metadata.agent_role;
  if (metadata?.title) ordered.title = metadata.title;
  ordered.status = metadata?.status ?? "completed";
  if (metadata?.model) ordered.model = metadata.model;
  if (Number.isInteger(metadata?.step_count)) ordered.step_count = metadata.step_count;
  if (metadata?.report_summary) ordered.report_summary = metadata.report_summary;
  if (metadata?.spawn_anchor) ordered.spawn_anchor = metadata.spawn_anchor;
  return ordered;
}

/**
 * 构造父轮次里的轻量委派锚点 Part（ADR-0022）。
 *
 * 锚点不复制子代理执行过程，只保留任务标题与结论摘要；子会话的确定性
 * `external_id` 写进 metadata，后端据此折算子会话主键。锚点不带 content_card，
 * 后端会把 `kind = "subagent"` 自动映射成 `opencode.subagent` 卡片。
 */
export function subagentAnchorPart({ childExternalId, spawnAnchor, agentRole, title, status, summary }) {
  const normalizedTitle = collapseWhitespace(title) || null;
  const metadata = orderedAnchorMetadata({
    child_external_id: childExternalId ?? null,
    agent_role: agentRole ?? null,
    title: normalizedTitle,
    status: status ?? "completed",
    report_summary: summary ?? null,
    spawn_anchor: spawnAnchor ?? null,
  });
  return {
    role: "assistant",
    kind: "subagent",
    text: anchorText(normalizedTitle, metadata.report_summary),
    language: null,
    command: null,
    cwd: null,
    status: metadata.status,
    exit_code: null,
    source_execution_id: spawnAnchor ?? null,
    metadata_json: JSON.stringify(metadata),
  };
}

export function parseMetadataObject(part) {
  try {
    const parsed = JSON.parse(part?.metadata_json ?? "{}");
    return parsed && typeof parsed === "object" && !Array.isArray(parsed) ? parsed : {};
  } catch {
    return {};
  }
}

/** 就地更新锚点：补角色、标题、步骤数、模型与汇报摘要，并同步刷新正文。 */
export function updateSubagentAnchor(part, patch) {
  if (!part) return;
  const merged = { ...parseMetadataObject(part), ...patch };
  for (const key of Object.keys(merged)) {
    if (merged[key] === null || merged[key] === undefined) delete merged[key];
  }
  const metadata = orderedAnchorMetadata(merged);
  part.metadata_json = JSON.stringify(metadata);
  part.text = anchorText(metadata.title, metadata.report_summary);
  part.status = metadata.status;
  if (metadata.spawn_anchor) part.source_execution_id = metadata.spawn_anchor;
}

// OpenCode titles child sessions as "<task description> (@<type> subagent)".
// The type is the only stable role name; the description belongs to the turn title.
export function parseSubagentTitle(title) {
  const raw = typeof title === "string" ? title.trim() : "";
  if (!raw) return { agentRole: null, description: null };
  const suffix = raw.match(SUBAGENT_TITLE_SUFFIX);
  if (!suffix) return { agentRole: null, description: raw };
  return {
    agentRole: suffix[1],
    description: raw.slice(0, suffix.index).trim() || null,
  };
}

export function summarizeChildTurns(turns) {
  let stepCount = 0;
  let reportSummary = null;
  for (const turn of turns) {
    for (const part of Array.isArray(turn?.parts) ? turn.parts : []) {
      if (part.kind === "command" || part.kind === "tool" || part.kind === "file_change") stepCount += 1;
      if (part.role === "assistant" && (part.kind === "text" || part.kind === "code") && part.text?.trim()) {
        reportSummary = part.text.trim();
      }
    }
  }
  return {
    stepCount,
    reportSummary: summarizeReport(reportSummary),
    model: turns.map((turn) => turn.model).find(Boolean) ?? null,
  };
}

/** 把子会话的权威信息回填进父轮次锚点，并交换双方的互相引用。 */
export function applyAnchorLink(anchor, entry) {
  const meta = anchor.metadata ?? {};
  const spawnAnchor = typeof meta.spawn_anchor === "string" && meta.spawn_anchor.trim()
    ? meta.spawn_anchor.trim()
    : null;
  const agentRole = entry.agentRole ?? meta.agent_role ?? null;
  const title = meta.title ?? entry.session.title ?? null;
  const reportSummary = entry.summary.reportSummary ?? meta.report_summary ?? null;
  const patch = {
    child_external_id: entry.session.external_id,
    agent_role: agentRole,
    title,
    status: "completed",
    step_count: entry.summary.stepCount,
    report_summary: reportSummary,
  };
  if (entry.summary.model) patch.model = entry.summary.model;
  if (spawnAnchor) patch.spawn_anchor = spawnAnchor;
  updateSubagentAnchor(anchor.part, patch);
  entry.agentRole = agentRole ?? entry.agentRole;
  entry.spawnAnchor = spawnAnchor;
  entry.parentTurnIndex = anchor.turn.turn_index;
  anchor.metadata = parseMetadataObject(anchor.part);
}

export function anchorHostTurn(parentTurns, entry) {
  const startedAt = entry.session.started_at;
  if (!startedAt) return parentTurns.at(-1) ?? null;
  let host = null;
  for (const turn of parentTurns) {
    if (turn.started_at && turn.started_at <= startedAt) host = turn;
  }
  return host ?? parentTurns[0] ?? null;
}

/**
 * 父轮次锚点与子会话的配对：先按 `child_external_id` 精确匹配（宿主写入
 * `state.metadata.sessionId` 的情形），再按派发顺序兜底（历史数据缺 sessionId）。
 */
export function linkChildrenToAnchors(parentTurns, childEntries) {
  if (childEntries.length === 0) return;
  const anchors = [];
  for (const turn of parentTurns) {
    for (const part of Array.isArray(turn.parts) ? turn.parts : []) {
      if (part?.kind !== "subagent") continue;
      anchors.push({ turn, part, metadata: parseMetadataObject(part), used: false });
    }
  }

  const unmatched = [];
  for (const entry of childEntries) {
    const childId = entry.session.external_id;
    const match = anchors.find((anchor) => !anchor.used
      && anchor.metadata.child_external_id
      && String(anchor.metadata.child_external_id) === childId);
    if (match) {
      match.used = true;
      applyAnchorLink(match, entry);
    } else {
      unmatched.push(entry);
    }
  }

  const freeAnchors = anchors.filter((anchor) => !anchor.used);
  while (unmatched.length > 0 && freeAnchors.length > 0) {
    const anchor = freeAnchors.shift();
    const entry = unmatched.shift();
    anchor.used = true;
    applyAnchorLink(anchor, entry);
  }

  // 宿主没有留下 task 工具调用步（旧库/异常中断）时，仍在包含该子会话的
  // 父轮次末尾补一个锚点，保证“派发必有锚点”的契约成立。
  for (const entry of unmatched) {
    const host = anchorHostTurn(parentTurns, entry);
    if (!host) continue;
    const anchorPart = subagentAnchorPart({
      childExternalId: entry.session.external_id,
      spawnAnchor: entry.session.external_id,
      agentRole: entry.agentRole,
      title: entry.session.title,
      status: "completed",
      summary: entry.summary.reportSummary,
    });
    host.parts.push(anchorPart);
    applyAnchorLink({ turn: host, part: anchorPart, metadata: parseMetadataObject(anchorPart) }, entry);
  }

  for (const entry of childEntries) {
    entry.session.execution_purpose = JSON.stringify(compactObject({
      parent_external_id: entry.parentExternalId,
      parent_turn_index: entry.parentTurnIndex,
      agent_role: entry.agentRole,
      spawn_anchor: entry.spawnAnchor,
    }));
  }
}
