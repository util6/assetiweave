/**
 * @file CodeBuddy 三平面协议帧路由（Subagent 生命周期/汇报、Agent Tool 异步回调、Harness 上下文帧）。
 */
import { buildAbsorbedProtocolPart } from "../../protocol-frames/index.mjs";
import { summarizeReport, updateSubagentAnchor } from "./subagents.mjs";

export const HARNESS_CONFIG_TAGS = new Set([
  "system-reminder",
  "cb_summary",
  "conversation_history_summary",
  "error-recovery",
  "user-context",
  "ide_opened_file",
  "ide_selection",
]);

function innerTagText(text, tag) {
  const match = String(text ?? "").match(new RegExp(`<${tag}[^>]*>([\\s\\S]*?)<\\/${tag}>`, "i"));
  return match ? match[1].trim() : null;
}

function parseMetadata(part) {
  try {
    const parsed = JSON.parse(part?.metadata_json ?? "{}");
    return parsed && typeof parsed === "object" && !Array.isArray(parsed) ? parsed : {};
  } catch {
    return {};
  }
}

function anchorSearchKeys(entry) {
  const keys = new Set();
  const add = (value) => {
    if (typeof value !== "string") return;
    const trimmed = value.trim().toLowerCase();
    if (trimmed) keys.add(trimmed);
  };
  add(entry?.matchedChildId);
  add(entry?.childExternalId);
  const childId = String(entry?.childExternalId ?? "");
  const lastSegment = childId.split(/[:/\\]/).filter(Boolean).at(-1);
  add(lastSegment);
  add(entry?.args?.subagent_type);
  add(entry?.args?.description);
  const meta = parseMetadata(entry?.anchorPart);
  add(meta.child_external_id?.split(/[:/\\]/).filter(Boolean).at(-1));
  add(meta.agent_role);
  add(meta.title);
  return [...keys];
}

/**
 * 查找与 teammate / tool-use-id / summary 关联的子代理派发锚点条目。
 * @param {Map<string, object>} pendingToolCalls
 * @param {{teammateId?:string|null, summary?:string|null, toolUseId?:string|null}} query
 */
export function findAnchorEntry(pendingToolCalls, query = {}) {
  if (query.toolUseId) {
    const direct = pendingToolCalls.get(query.toolUseId);
    if (direct?.anchorPart) return direct;
  }
  const entries = [...pendingToolCalls.values()].filter((entry) => entry?.anchorPart).reverse();
  if (entries.length === 0) return null;
  const teammateId = String(query.teammateId ?? "").trim().toLowerCase();
  if (teammateId && teammateId !== "system") {
    const direct = entries.find((entry) => anchorSearchKeys(entry).includes(teammateId));
    if (direct) return direct;
  }
  const summary = String(query.summary ?? "").trim().toLowerCase();
  if (summary) {
    const matched = entries.find((entry) => {
      const keys = anchorSearchKeys(entry);
      if (keys.some((key) => key.length >= 3 && summary.includes(key))) return true;
      const tokens = summary.match(/[a-z0-9][a-z0-9_.-]*/g) ?? [];
      return tokens.some((token) => keys.includes(token));
    });
    if (matched) return matched;
  }
  if (teammateId === "system" && entries.length === 1) return entries[0];
  return null;
}

function statusFromSummary(summary) {
  const value = String(summary ?? "");
  if (/fail|error|failed|取消|失败/i.test(value)) return "failed";
  return "completed";
}

function hasAssistantAnswer(turn) {
  if (!turn || !Array.isArray(turn.parts)) return false;
  return turn.parts.some((part) => {
    if (part?.role !== "assistant") return false;
    if (part.kind !== "text" && part.kind !== "code") return false;
    if (!String(part.text ?? "").trim()) return false;
    const meta = parseMetadata(part);
    if (meta.type === "reasoning" || part.content_card?.semantic_role === "reasoning") return false;
    return true;
  });
}

function appendCommunicationCard(turn, { classification, text, childExternalId, teammateId, reportSummary, timestamp }) {
  if (!turn) return;
  turn.parts.push(buildAbsorbedProtocolPart({
    adapterPrefix: "codebuddy",
    tag: classification.tag ?? "teammate-message",
    plane: "subagent",
    text: String(text ?? "").trim(),
    metadata: {
      route: "subagent_anchor",
      ...(childExternalId ? { child_external_id: childExternalId } : {}),
      ...(teammateId ? { teammate_id: teammateId } : {}),
      ...(reportSummary ? { report_summary: reportSummary } : {}),
      status: "completed",
    },
  }));
  if (timestamp) turn.ended_at = new Date(timestamp).toISOString();
}

/**
 * 路由单条用户侧协议帧。
 * @returns {{handled:boolean, summaryChildExternalId?:string|null}}
 */
export function routeCodebuddyFrame({ classification, text, rawText, entry, currentTurn, pendingToolCalls }) {
  const tag = String(classification?.tag ?? "").toLowerCase();
  const timestamp = entry?.timestamp ?? null;
  const frameText = String(text ?? rawText ?? "").trim();
  if (tag === "teammate-message") {
    const teammateId = String(classification.attrs?.teammate_id ?? "").trim();
    const summary = String(classification.attrs?.summary ?? "").trim();
    const isLifecycle = teammateId === "system";
    const isReport = /^res[-_]/i.test(teammateId);
    if (!isLifecycle && !isReport) return { handled: false };
    const anchorEntry = findAnchorEntry(pendingToolCalls, { teammateId, summary });
    if (!anchorEntry) {
      const reportSummary = summarizeReport(summary || innerTagText(rawText, "summary") || frameText);
      if (isLifecycle) {
        // 多锚点/无单一锚点的系统生命周期通知：统一更新全部 pending 锚点状态，绝不回落成人类轮。
        for (const pending of pendingToolCalls.values()) {
          if (!pending?.anchorPart) continue;
          updateSubagentAnchor(pending.anchorPart, {
            status: statusFromSummary(summary),
            ...(reportSummary ? { report_summary: reportSummary } : {}),
          });
          if (pending.anchorTurn && timestamp) {
            pending.anchorTurn.ended_at = new Date(timestamp).toISOString();
          }
        }
        return { handled: true };
      }
      // 无匹配锚点的 res-* 汇报帧：降级为活跃轮通信过程卡片或安全丢弃，绝不打开人类/系统轮。
      if (currentTurn) {
        appendCommunicationCard(currentTurn, {
          classification,
          text: frameText || summary,
          childExternalId: null,
          teammateId,
          reportSummary,
          timestamp,
        });
      }
      return { handled: true };
    }
    const reportSummary = summarizeReport(summary || innerTagText(rawText, "summary") || frameText);
    if (isLifecycle) {
      updateSubagentAnchor(anchorEntry.anchorPart, {
        status: statusFromSummary(summary),
        ...(reportSummary ? { report_summary: reportSummary } : {}),
      });
      if (anchorEntry.anchorTurn && timestamp) {
        anchorEntry.anchorTurn.ended_at = new Date(timestamp).toISOString();
      }
      return { handled: true };
    }
    updateSubagentAnchor(anchorEntry.anchorPart, { status: "completed", report_summary: reportSummary });
    const targetTurn = currentTurn ?? anchorEntry.anchorTurn;
    appendCommunicationCard(targetTurn, {
      classification,
      text: frameText || summary,
      childExternalId: anchorEntry.childExternalId ?? null,
      teammateId,
      reportSummary,
      timestamp,
    });
    const parentCompleted = Boolean(currentTurn && hasAssistantAnswer(currentTurn));
    return {
      handled: true,
      summaryChildExternalId: parentCompleted ? (anchorEntry.childExternalId ?? teammateId) : null,
    };
  }
  if (tag === "task-notification") {
    const toolUseId = innerTagText(rawText ?? frameText, "tool-use-id");
    if (!toolUseId) {
      if (!currentTurn) return { handled: false };
      currentTurn.parts.push(buildAbsorbedProtocolPart({
        adapterPrefix: "codebuddy",
        tag: "task-notification",
        plane: "agent_tool",
        text: frameText,
        metadata: { route: "process_card", missing_tool_use_id: true },
      }));
      if (timestamp) currentTurn.ended_at = new Date(timestamp).toISOString();
      return { handled: true };
    }
    const callEntry = pendingToolCalls.get(toolUseId);
    const summary = summarizeReport(innerTagText(frameText, "summary") ?? frameText);
    if (callEntry?.anchorPart || callEntry?.toolName === "Agent" || callEntry?.toolName === "Task") {
      if (callEntry?.anchorPart) {
        updateSubagentAnchor(callEntry.anchorPart, { status: "completed", report_summary: summary });
      }
      const targetTurn = currentTurn ?? callEntry?.anchorTurn;
      appendCommunicationCard(targetTurn, {
        classification,
        text: frameText,
        childExternalId: callEntry?.childExternalId ?? null,
        teammateId: null,
        reportSummary: summary,
        timestamp,
      });
      const parentCompleted = Boolean(currentTurn && hasAssistantAnswer(currentTurn));
      return {
        handled: true,
        summaryChildExternalId: parentCompleted ? (callEntry?.childExternalId ?? toolUseId) : null,
      };
    }
    if (currentTurn) {
      currentTurn.parts.push(buildAbsorbedProtocolPart({
        adapterPrefix: "codebuddy",
        tag: "task-notification",
        plane: "agent_tool",
        text: frameText,
        metadata: {
          route: "process_card",
          tool_use_id: toolUseId,
          ...(callEntry?.toolName ? { tool_name: callEntry.toolName } : {}),
        },
      }));
      if (timestamp) currentTurn.ended_at = new Date(timestamp).toISOString();
    }
    return { handled: true };
  }
  if (tag === "subagent_notification") {
    const teammateId = classification.attrs?.teammate_id ?? null;
    const anchorEntry = findAnchorEntry(pendingToolCalls, {
      teammateId,
      summary: innerTagText(frameText, "summary") ?? frameText,
    });
    const reportSummary = summarizeReport(innerTagText(frameText, "summary") ?? frameText);
    if (!anchorEntry) {
      if (currentTurn) {
        appendCommunicationCard(currentTurn, {
          classification,
          text: frameText,
          childExternalId: null,
          teammateId,
          reportSummary,
          timestamp,
        });
      }
      return { handled: true };
    }
    updateSubagentAnchor(anchorEntry.anchorPart, { status: "completed", report_summary: reportSummary });
    const targetTurn = currentTurn ?? anchorEntry.anchorTurn;
    appendCommunicationCard(targetTurn, {
      classification,
      text: frameText,
      childExternalId: anchorEntry.childExternalId ?? null,
      teammateId,
      reportSummary,
      timestamp,
    });
    const parentCompleted = Boolean(currentTurn && hasAssistantAnswer(currentTurn));
    return {
      handled: true,
      summaryChildExternalId: parentCompleted ? (anchorEntry.childExternalId ?? teammateId) : null,
    };
  }
  return { handled: false };
}
