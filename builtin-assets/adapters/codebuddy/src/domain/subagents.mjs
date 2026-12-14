import { existsSync } from "node:fs";
import path from "node:path";
import { collapseWhitespace, compactObject } from "../lib/protocol.mjs";

// ---------------------------------------------------------------------------
// 子代理：独立子会话 + 父轮次委派锚点（ADR-0022）
// ---------------------------------------------------------------------------

/** 子代理会话 `external_id` 的回退格式：`<parentExternalId>:subagent:<agentFileStem>` */
export const SUBAGENT_EXTERNAL_ID_SEPARATOR = ":subagent:";
export const SUBAGENT_REPORT_SUMMARY_MAX = 240;

export function isSubagentSessionPath(filePath) {
  if (!filePath) return false;
  const norm = filePath.replace(/\\/g, "/");
  return (
    norm.includes("/subagents/") ||
    norm.includes("/subagent/") ||
    norm.includes(".subagent.") ||
    path.basename(path.dirname(filePath)) === "subagents"
  );
}

export function subagentExternalId(parentExternalId, childId) {
  return `${parentExternalId}${SUBAGENT_EXTERNAL_ID_SEPARATOR}${childId}`;
}

export function summarizeReport(value, max = SUBAGENT_REPORT_SUMMARY_MAX) {
  const trimmed = String(value ?? "").trim();
  if (!trimmed) return null;
  return trimmed.length <= max ? trimmed : `${trimmed.slice(0, max).trim()}...`;
}

export function anchorText(title, summary) {
  const head = collapseWhitespace(title) || "子代理任务";
  return summary ? `[委派任务] ${head}\n[汇报结论] ${summary}` : `[委派任务] ${head}`;
}

/**
 * 构造父轮次里的轻量委派锚点 Part。
 * 锚点不复制子代理执行过程，只留任务标题与结论摘要，并把子会话的确定性
 * `external_id` 放进 metadata，后端在入库时算出子会话主键。
 */
export function subagentAnchorPart({ childExternalId, spawnAnchor, agentRole, title, status = "running" }) {
  const normalizedTitle = collapseWhitespace(title) || null;
  return {
    role: "assistant",
    kind: "subagent",
    text: anchorText(normalizedTitle, null),
    language: null,
    command: null,
    cwd: null,
    status,
    exit_code: null,
    source_execution_id: spawnAnchor ?? null,
    metadata_json: JSON.stringify(compactObject({
      child_external_id: childExternalId,
      agent_role: agentRole ?? null,
      title: normalizedTitle,
      status,
      spawn_anchor: spawnAnchor ?? null,
    })),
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

export function updateSubagentAnchor(part, patch) {
  if (!part) return;
  const metadata = { ...parseMetadataObject(part), ...patch };
  for (const key of Object.keys(metadata)) {
    if (metadata[key] === null || metadata[key] === undefined) delete metadata[key];
  }
  part.metadata_json = JSON.stringify(metadata);
  part.text = anchorText(metadata.title, metadata.report_summary);
  if (metadata.status) part.status = metadata.status;
}

/** 子代理文件的确定性 external_id：优先子文件内部 sessionId（且不与父 ID 碰撞），缺失时回退到父会话派生。 */
export function childExternalIdForFile(subFile, parentExternalId) {
  const fromInside = typeof subFile?.sessionId === "string" ? subFile.sessionId.trim() : "";
  if (fromInside && fromInside !== parentExternalId) return fromInside;
  return subagentExternalId(parentExternalId, subFile?.id ?? path.basename(subFile?.path ?? "", ".jsonl"));
}

/** 从 `<root>/<parentSessionId>/subagents/*.jsonl` 反推父会话 external_id。 */
export function parentExternalIdForChild(childPath) {
  const subagentsDir = path.dirname(childPath);
  if (path.basename(subagentsDir).toLowerCase() !== "subagents") return path.basename(subagentsDir);
  const parentDir = path.dirname(subagentsDir);
  const candidate = path.basename(parentDir);
  const parentFile = path.join(path.dirname(parentDir), `${candidate}.jsonl`);
  if (candidate && existsSync(parentFile)) return candidate;
  return candidate || path.basename(path.dirname(parentDir));
}

export function subagentPurpose({ parentExternalId, parentTurnIndex, agentRole, spawnAnchor }) {
  return JSON.stringify(compactObject({
    parent_external_id: parentExternalId ?? null,
    parent_turn_index: parentTurnIndex ?? null,
    agent_role: agentRole ?? null,
    spawn_anchor: spawnAnchor ?? null,
  }));
}

export function summarizeChildSession(turns) {
  let stepCount = 0;
  let reportSummary = null;
  for (const turn of turns ?? []) {
    for (const part of turn.parts ?? []) {
      if (part.kind === "command" || part.kind === "tool" || part.kind === "file_change") stepCount += 1;
      if (part.role === "assistant" && (part.kind === "text" || part.kind === "code") && part.text?.trim()) {
        reportSummary = part.text.trim();
      }
    }
  }
  return { stepCount, reportSummary: summarizeReport(reportSummary) };
}

/**
 * 用子会话内容回填父轮次锚点：补角色、标题、步骤数与汇报摘要，
 * 并把父轮次序号与派发标识写回子会话的 `execution_purpose`。
 */
export function linkChildrenToAnchors(turns, children) {
  if (!children.length) return;
  const byExternalId = new Map(children.map((child) => [child.external_id, child]));
  for (const turn of turns) {
    for (const part of turn.parts ?? []) {
      if (part.kind !== "subagent") continue;
      const meta = parseMetadataObject(part);
      const child = byExternalId.get(meta.child_external_id);
      if (!child) continue;
      const { stepCount, reportSummary } = summarizeChildSession(child.turns);
      // 子代理自己的最终汇报优先于父侧工具回执（后者常是启动回执）。
      updateSubagentAnchor(part, {
        agent_role: meta.agent_role ?? null,
        title: meta.title ?? child.title ?? null,
        status: meta.status ?? "completed",
        model: child.turns.map((entry) => entry.model).find(Boolean) ?? null,
        step_count: stepCount,
        report_summary: reportSummary ?? meta.report_summary ?? null,
      });
      const purpose = parseMetadataObject({ metadata_json: child.execution_purpose });
      child.execution_purpose = subagentPurpose({
        parentExternalId: purpose.parent_external_id,
        parentTurnIndex: turn.turn_index,
        agentRole: meta.agent_role ?? purpose.agent_role,
        spawnAnchor: meta.spawn_anchor ?? purpose.spawn_anchor,
      });
    }
  }
}
