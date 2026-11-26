/**
 * @file 子代理：独立子会话与父轮次委派锚点领域逻辑（ADR-0022）
 */
import { collapseWhitespace, compactObject } from "../lib/protocol.mjs";

/** 子代理会话 `external_id` 的确定性分隔符：`<parentExternalId>:subagent:<agentId>` */
export const SUBAGENT_EXTERNAL_ID_SEPARATOR = ":subagent:";
/** 内联子代理（无独立磁盘文件）的虚拟定位器标记 */
export const SUBAGENT_INLINE_LOCATOR_MARKER = "#subagent:";
/** 汇报摘要上限：仅用于父轮次锚点，完整汇报留在子会话里 */
export const SUBAGENT_REPORT_SUMMARY_MAX = 240;

/**
 * 合成子代理会话的确定性 `external_id`。
 * @param {string} parentExternalId - 父会话 external_id
 * @param {string} agentId - 子代理标识（子文件名去掉 `agent-` 前缀或行内 agentId）
 * @returns {string}
 */
export function subagentExternalId(parentExternalId, agentId) {
  return `${parentExternalId}${SUBAGENT_EXTERNAL_ID_SEPARATOR}${agentId}`;
}

/**
 * 逆解析子代理会话 external_id。
 * @param {string} externalId
 * @returns {{parentExternalId: string, agentId: string}|null}
 */
export function parseSubagentExternalId(externalId) {
  const text = String(externalId ?? "");
  const index = text.indexOf(SUBAGENT_EXTERNAL_ID_SEPARATOR);
  if (index <= 0) return null;
  const agentId = text.slice(index + SUBAGENT_EXTERNAL_ID_SEPARATOR.length);
  if (!agentId) return null;
  return { parentExternalId: text.slice(0, index), agentId };
}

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

/**
 * 构造父轮次里的轻量委派锚点 Part。
 *
 * 锚点不复制子代理的执行过程，只留任务标题与结论摘要，并把子会话的确定性
 * `external_id` 写进 metadata，后端的 `stable_id` 会在入库时算出子会话主键。
 * @param {object} options
 * @returns {object} NormalizedConversationPart
 */
export function subagentAnchorPart({ childExternalId, spawnAnchor, agentRole, title, status }) {
  const normalizedTitle = collapseWhitespace(title) || null;
  return {
    role: "assistant",
    kind: "subagent",
    text: anchorText(normalizedTitle, null),
    language: null,
    command: null,
    cwd: null,
    status: status ?? "running",
    exit_code: null,
    source_execution_id: spawnAnchor ?? null,
    metadata_json: JSON.stringify(compactObject({
      child_external_id: childExternalId,
      agent_role: agentRole ?? null,
      title: normalizedTitle,
      status: status ?? "running",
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

/**
 * 就地更新锚点：补汇报摘要、状态与步骤数，并同步刷新正文。
 * @param {object} part - 锚点 Part
 * @param {object} patch - 待合并的字段
 */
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

export function summarizeChildSession(turns) {
  let stepCount = 0;
  let reportSummary = null;
  for (const turn of turns) {
    for (const part of turn.parts ?? []) {
      if (part.kind === "command" || part.kind === "tool" || part.kind === "file_change") stepCount += 1;
      if (part.role === "assistant" && (part.kind === "text" || part.kind === "code") && part.text?.trim()) {
        reportSummary = part.text.trim();
      }
    }
  }
  return { stepCount, reportSummary: summarizeReport(reportSummary) };
}
