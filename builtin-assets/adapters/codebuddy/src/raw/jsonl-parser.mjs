import path from "node:path";
import { emit } from "../lib/protocol.mjs";
import { buildReasoningPart, buildUserTurn, extractAssistantMessageParts } from "../domain/content-cards.mjs";
import {
  childExternalIdForFile,
  isSubagentSessionPath,
  subagentAnchorPart,
  subagentExternalId,
  summarizeReport,
  updateSubagentAnchor,
} from "../domain/subagents.mjs";
import {
  buildEditFileChangePart,
  buildToolCallPart,
  buildToolResultPart,
  buildWriteFileChangePart,
  isSupportedCodebuddyTool,
  resolveFilePathArg,
} from "../domain/tool-parts.mjs";
import {
  extractReasoningText,
  extractToolOutputText,
  extractUserContentText,
} from "./message-extractors.mjs";
import { findSubagentsForSession } from "./subagent-files.mjs";
import { accumulateTurnUsage } from "./turn-usage.mjs";
import { classifyPromptText, hasSubstantiveTurnOutput, promptEnvelopePart } from "../domain/protocol-runtime.mjs";
import { HARNESS_CONFIG_TAGS, routeCodebuddyFrame } from "../domain/protocol-routing.mjs";
import { buildAbsorbedProtocolPart } from "../../protocol-frames/index.mjs";
import { turnHasAnswer } from "../../payload-policy.mjs";

export function handleAgentDispatch({
  entry,
  args,
  callId,
  sessionId,
  sessionIdFallback,
  filePath,
  currentTurn,
  pendingToolCalls,
  subagentFiles,
  subagentIndex,
  externalIdForChild,
}) {
  if (subagentFiles.length === 0 && (sessionId || sessionIdFallback)) {
    const rechecked = findSubagentsForSession(filePath, sessionId || sessionIdFallback);
    if (rechecked.length > 0) subagentFiles.push(...rechecked);
  }
  let matchedChildId = null;
  let matchedChildPath = null;
  let nextSubagentIndex = subagentIndex;
  if (subagentFiles.length > 0) {
    const desc = args?.description || "";
    const p = args?.prompt || "";
    const found = subagentFiles.find((s) => (desc && s.prompt.includes(desc)) || (p && s.prompt.includes(p.slice(0, 30))));
    if (found) {
      matchedChildId = found.id;
      matchedChildPath = found.path;
    } else if (nextSubagentIndex < subagentFiles.length) {
      matchedChildId = subagentFiles[nextSubagentIndex].id;
      matchedChildPath = subagentFiles[nextSubagentIndex].path;
      nextSubagentIndex += 1;
    }
  }
  const parentExternalId = sessionId || sessionIdFallback || path.basename(filePath ?? "", ".jsonl");
  const matchedChild = matchedChildPath
    ? subagentFiles.find((candidate) => candidate.path === matchedChildPath)
    : null;
  // 子文件自带独立 sessionId 时直接采用；否则按 <parent>:subagent:<stem> 确定性派生。
  // T3 Code 宿主通过 externalIdForChild 统一改写为 `t3code:<threadId>:subagent:<childId>` 命名空间。
  const childExternalId = externalIdForChild
    ? externalIdForChild(matchedChild, matchedChildId ?? callId)
    : (matchedChild
        ? childExternalIdForFile(matchedChild, parentExternalId)
        : subagentExternalId(parentExternalId, matchedChildId ?? callId));
  const declaredRole = typeof args?.subagent_type === "string" ? args.subagent_type.trim() : "";
  if (!declaredRole) {
    emit("warning", {
      message: `CodeBuddy subagent ${matchedChildId ?? callId} has no subagent_type; agent_role left empty`,
    });
  }
  const anchorPart = subagentAnchorPart({
    childExternalId,
    spawnAnchor: callId,
    agentRole: declaredRole || null,
    title: args?.description || args?.prompt || args?.subagent_type || "Agent",
    status: "running",
  });
  currentTurn.parts.push(anchorPart);
  pendingToolCalls.set(callId, {
    toolName: "Agent",
    args,
    matchedChildId,
    matchedChildPath,
    anchorTurnId: currentTurn.external_id,
    anchorPart,
    anchorTurn: currentTurn,
    childExternalId,
    parentExternalId,
  });
  if (entry.timestamp) currentTurn.ended_at = new Date(entry.timestamp).toISOString();
  return nextSubagentIndex;
}

export function handleToolCall({
  entry,
  currentTurn,
  pendingToolCalls,
  sessionId,
  sessionIdFallback,
  filePath,
  subagentFiles,
  subagentIndex,
  externalIdForChild,
}) {
  const toolUseItem = Array.isArray(entry.content) ? entry.content.find((c) => c?.type === "tool_use") : null;
  const toolName = entry.name || toolUseItem?.name || "tool";
  const callId = entry.callId || entry.id || toolUseItem?.id;
  let args = entry.arguments || toolUseItem?.input;
  if (typeof args === "string") {
    try { args = JSON.parse(args); } catch {}
  }
  if (!isSupportedCodebuddyTool(toolName)) {
    pendingToolCalls.set(callId, { toolName, args, ignored: true });
    return subagentIndex;
  }

  pendingToolCalls.set(callId, { toolName, args });

  if (toolName === "Agent") {
    return handleAgentDispatch({
      entry,
      args,
      callId,
      sessionId,
      sessionIdFallback,
      filePath,
      currentTurn,
      pendingToolCalls,
      subagentFiles,
      subagentIndex,
      externalIdForChild,
    });
  }

  const targetPath = resolveFilePathArg(args);
  if (toolName === "Write" && targetPath && args?.content != null) {
    currentTurn.parts.push(buildWriteFileChangePart({ toolName, callId, args, cwd: entry.cwd }));
    if (entry.timestamp) currentTurn.ended_at = new Date(entry.timestamp).toISOString();
    return subagentIndex;
  }

  if (toolName === "Edit" && targetPath && args?.old_string != null && args?.new_string != null) {
    currentTurn.parts.push(buildEditFileChangePart({ toolName, callId, args, cwd: entry.cwd }));
    if (entry.timestamp) currentTurn.ended_at = new Date(entry.timestamp).toISOString();
    return subagentIndex;
  }

  currentTurn.parts.push(buildToolCallPart({ toolName, callId, args, cwd: entry.cwd }));
  if (entry.timestamp) currentTurn.ended_at = new Date(entry.timestamp).toISOString();
  return subagentIndex;
}

export function handleToolResult({ entry, currentTurn, pendingToolCalls }) {
  const callId = entry.callId || entry.id;
  const matchedCall = pendingToolCalls.get(callId);
  const matchedTool = matchedCall?.toolName;

  if (matchedCall?.ignored || (!matchedCall && entry.name && !isSupportedCodebuddyTool(entry.name))) {
    if (entry.timestamp) currentTurn.ended_at = new Date(entry.timestamp).toISOString();
    return;
  }

  if (matchedTool === "Write" || matchedTool === "Edit") {
    if (entry.status !== "failed") {
      if (entry.timestamp) currentTurn.ended_at = new Date(entry.timestamp).toISOString();
      return;
    }
    // 写入或编辑明确失败时撤销预先写入的 file_change，回落发射错误诊断。
    currentTurn.parts = currentTurn.parts.filter(
      (part) => !(part.source_execution_id === callId && part.kind === "file_change"),
    );
  }

  // 子代理派发结果只用于回填锚点摘要；不切轮、不内联、不造续接伪轮次。
  if (matchedTool === "Agent") {
    const outputText = extractToolOutputText(entry.output);
    updateSubagentAnchor(matchedCall.anchorPart, {
      status: entry.status === "failed" ? "failed" : "completed",
      report_summary: summarizeReport(outputText),
    });
    if (entry.timestamp) currentTurn.ended_at = new Date(entry.timestamp).toISOString();
    return;
  }

  const outputText = extractToolOutputText(entry.output);
  currentTurn.parts.push(buildToolResultPart({ matchedTool, matchedCall, callId, entry, outputText }));
  if (entry.timestamp) currentTurn.ended_at = new Date(entry.timestamp).toISOString();
}

export function parseJsonl(input, sessionIdFallback, filePath, options = {}) {
  const externalIdForChild = typeof options.externalIdForChild === "function" ? options.externalIdForChild : null;
  const lines = Array.isArray(input) ? input : String(input ?? "").trim().split("\n");
  let sessionId = sessionIdFallback;
  let projectPath = null;
  let sessionTitle = null;
  const turns = [];
  let currentTurn = null;
  const pendingToolCalls = new Map();
  const subagentFiles = findSubagentsForSession(filePath, sessionIdFallback);
  let subagentIndex = 0;
  let pendingSummaryChildId = null;
  const pendingLeadingParts = [];
  // 合并前保留全部非空人类轮次（含 0 输出中断轮），由 mergeInterruptedTurns
  // 折叠后再通过 pruneEmptyTurns 统一清理未被合并的空轮与空系统轮。
  const keepTurn = (turn) => Boolean(turn) && (
    hasSubstantiveTurnOutput(turn)
    || (turn.prompt_kind !== "system" && Boolean(String(turn.user_text ?? "").trim()))
  );
  const fsmStateOf = (turn) => (!turn ? "idle" : (turnHasAnswer(turn) ? "active_answered" : "active_unanswered"));

  for (const line of lines) {
    if (!line.trim()) continue;
    let entry;
    try {
      entry = JSON.parse(line);
    } catch {
      continue;
    }

    if (entry.sessionId && !sessionId) sessionId = entry.sessionId;
    if (entry.cwd && !projectPath) projectPath = entry.cwd;
    if (entry.type === "summary" && entry.summary && !sessionTitle) {
      sessionTitle = entry.summary;
    }

    if (entry.type === "message" && entry.role === "user") {
      const wire = {
        skipRun: entry.providerData?.skipRun === true,
        ...(entry.providerData?.startsNewUserRequest === false ? { startsNewUserRequest: false } : {}),
      };
      const rawText = extractUserContentText(entry);
      const classification = classifyPromptText(rawText, wire, fsmStateOf(currentTurn));
      if (classification.dropped) continue;
      const prompt = classification.prompt.trim();
      if (!prompt) continue;

      if (entry.providerData?.startsNewUserRequest === false) {
        // Wire 信号：非新用户请求的续写消息吸收进当前活跃轮，绝不错误拆出新人类轮。
        const part = buildAbsorbedProtocolPart({
          adapterPrefix: "codebuddy",
          tag: classification.tag ?? "continuation",
          plane: classification.plane ?? "harness",
          text: prompt,
          metadata: { starts_new_user_request: false, source: "wire" },
        });
        if (currentTurn) {
          currentTurn.parts.push(part);
          if (entry.timestamp) currentTurn.ended_at = new Date(entry.timestamp).toISOString();
        } else {
          pendingLeadingParts.push(part);
        }
        continue;
      }

      const routing = routeCodebuddyFrame({
        classification,
        text: prompt,
        rawText,
        entry,
        currentTurn,
        pendingToolCalls,
      });
      if (routing.handled) {
        if (routing.summaryChildExternalId) pendingSummaryChildId = routing.summaryChildExternalId;
        continue;
      }

      const isCompactionContinuation = currentTurn && (
        classification.promptTag === "conversation_history_summary"
        || /^Please continue with the conversation based on the summarized context above\b/i.test(prompt)
      );
      if (isCompactionContinuation) {
        if (entry.timestamp) currentTurn.ended_at = new Date(entry.timestamp).toISOString();
        continue;
      }

      const tag = String(classification.tag ?? "").toLowerCase();
      if (classification.promptKind === "system" && (HARNESS_CONFIG_TAGS.has(tag) || classification.plane === "harness" && classification.source === "profile")) {
        // Harness 上下文 / 压缩 / 恢复帧：吸收进活跃轮，无活跃轮时挂会话前导。
        const part = buildAbsorbedProtocolPart({
          adapterPrefix: "codebuddy",
          tag: tag || "harness-context",
          plane: "harness",
          text: prompt,
          metadata: { route: "process_card", harness: true },
        });
        if (currentTurn) {
          currentTurn.parts.push(part);
          if (entry.timestamp) currentTurn.ended_at = new Date(entry.timestamp).toISOString();
        } else {
          pendingLeadingParts.push(part);
        }
        continue;
      }

      if (currentTurn && keepTurn(currentTurn)) {
        turns.push(currentTurn);
      }
      const leadingParts = pendingLeadingParts.splice(0);
      currentTurn = buildUserTurn({
        entry,
        prompt,
        turnIndex: turns.length,
        promptKind: classification.promptKind,
        promptTag: classification.promptTag,
        title: classification.title,
        envelope: promptEnvelopePart(classification.envelope),
      });
      if (leadingParts.length > 0) {
        currentTurn.parts.unshift(...leadingParts);
      }
      pendingSummaryChildId = null;
      continue;
    }

    if (!currentTurn) continue;

    accumulateTurnUsage(currentTurn, entry);

    if (pendingSummaryChildId && (
      entry.type === "reasoning"
      || entry.type === "function_call"
      || (entry.type === "message" && entry.role === "assistant")
    )) {
      if (keepTurn(currentTurn)) turns.push(currentTurn);
      currentTurn = {
        external_id: entry.id ?? `turn-${turns.length}`,
        turn_index: turns.length,
        user_text: `Subagent report: ${pendingSummaryChildId}`,
        title: null,
        started_at: entry.timestamp ? new Date(entry.timestamp).toISOString() : null,
        ended_at: null,
        model: entry.providerData?.model || entry.providerData?.requestModelId || null,
        parts: [],
        prompt_kind: "system",
        prompt_tag: "subagent-report",
        subagent_child_external_id: pendingSummaryChildId,
      };
      pendingSummaryChildId = null;
    }

    if (entry.type === "reasoning") {
      const reasoningText = extractReasoningText(entry);
      if (reasoningText && reasoningText.trim()) {
        currentTurn.parts.push(buildReasoningPart({ text: reasoningText.trim(), cwd: entry.cwd }));
      }
      if (entry.timestamp) currentTurn.ended_at = new Date(entry.timestamp).toISOString();
      continue;
    }

    if (
      entry.type === "function_call" ||
      (entry.type === "message" && entry.role === "assistant" && Array.isArray(entry.content) && entry.content.some((c) => c?.type === "tool_use"))
    ) {
      subagentIndex = handleToolCall({
        entry,
        currentTurn,
        pendingToolCalls,
        sessionId,
        sessionIdFallback,
        filePath,
        subagentFiles,
        subagentIndex,
        externalIdForChild,
      });
      continue;
    }

    if (entry.type === "function_call_result" || (entry.type === "message" && entry.role === "tool")) {
      handleToolResult({ entry, currentTurn, pendingToolCalls });
      continue;
    }

    if (entry.type === "message" && entry.role === "assistant") {
      currentTurn.parts.push(...extractAssistantMessageParts(entry));
      if (entry.timestamp) currentTurn.ended_at = new Date(entry.timestamp).toISOString();
      if (!currentTurn.model && (entry.providerData?.model || entry.providerData?.requestModelId)) {
        currentTurn.model = entry.providerData.model || entry.providerData.requestModelId;
      }
      continue;
    }
  }

  if (currentTurn && keepTurn(currentTurn)) {
    turns.push(currentTurn);
  }

  return {
    sessionId,
    projectPath,
    sessionTitle,
    turns,
    isSubagent: isSubagentSessionPath(filePath),
    executionOrigin: isSubagentSessionPath(filePath) ? "subagent" : null,
  };
}
