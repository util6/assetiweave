/**
 * @file Stateful JSONL parser & three-plane protocol router for CodeBuddy / WorkBuddy.
 * Preserves CodeBuddy's unique `teammate-message` title derivation, empty `skipRun` drop hook,
 * multi-anchor lifecycle updates, `startsNewUserRequest=false` absorption, `cb_summary`
 * accordion frames, and `pendingSummaryChildId` summary-turn splitting.
 */
import {
  HARNESS_CONFIG_TAGS,
  basenameOf,
  buildAbsorbedProtocolPart,
  buildPromptEnvelopePart,
  buildReasoningPart,
  buildUserTurn,
  classifyPromptText,
  extractAssistantMessageParts,
  extractReasoningText,
  extractToolOutputText,
  extractUserContentText,
  innerTagText,
} from "./messages.mjs";
import { accumulateTurnUsage } from "./usage.mjs";
import {
  childExternalIdForFile,
  findSubagentsForSession,
  isSubagentSessionPath,
  subagentAnchorPart,
  subagentExternalId,
  summarizeReport,
  updateSubagentAnchor,
} from "./subagents.mjs";
import {
  buildEditFileChangePart,
  buildToolCallPart,
  buildToolResultPart,
  buildWriteFileChangePart,
  isSupportedCodebuddyTool,
  resolveFilePathArg,
} from "./tool-parts.mjs";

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
  const lastSegment = String(entry?.childExternalId ?? "").split(/[:/\\]/).filter(Boolean).at(-1);
  add(lastSegment);
  add(entry?.args?.subagent_type);
  add(entry?.args?.description);
  const meta = parseMetadata(entry?.anchorPart);
  add(meta.child_external_id?.split(/[:/\\]/).filter(Boolean).at(-1));
  add(meta.agent_role);
  add(meta.title);
  return [...keys];
}

function findAnchorEntry(pendingToolCalls, query = {}) {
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
  return /fail|error|failed|取消|失败/i.test(String(summary ?? "")) ? "failed" : "completed";
}

function hasAssistantAnswer(turn) {
  if (!turn || !Array.isArray(turn.parts)) return false;
  return turn.parts.some((part) => {
    if (part?.role !== "assistant") return false;
    if (part.kind !== "text" && part.kind !== "code") return false;
    if (!String(part.text ?? "").trim()) return false;
    const meta = parseMetadata(part);
    return meta.type !== "reasoning" && part.content_card?.semantic_role !== "reasoning";
  });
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

function appendCommunicationCard(turn, { tag, text, childExternalId, teammateId, reportSummary, timestamp }) {
  if (!turn) return;
  turn.parts.push(buildAbsorbedProtocolPart({
    tag: tag ?? "teammate-message",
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

function routeCodebuddyFrame({ classification, text, rawText, entry, currentTurn, pendingToolCalls }) {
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
    const reportSummary = summarizeReport(summary || innerTagText(rawText, "summary") || frameText);
    if (!anchorEntry) {
      if (isLifecycle) {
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
      if (currentTurn) {
        appendCommunicationCard(currentTurn, {
          tag,
          text: frameText || summary,
          childExternalId: null,
          teammateId,
          reportSummary,
          timestamp,
        });
      }
      return { handled: true };
    }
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
    appendCommunicationCard(currentTurn ?? anchorEntry.anchorTurn, {
      tag,
      text: frameText || summary,
      childExternalId: anchorEntry.childExternalId ?? null,
      teammateId,
      reportSummary,
      timestamp,
    });
    return {
      handled: true,
      summaryChildExternalId: currentTurn && hasAssistantAnswer(currentTurn)
        ? (anchorEntry.childExternalId ?? teammateId)
        : null,
    };
  }

  if (tag === "task-notification") {
    const toolUseId = innerTagText(rawText ?? frameText, "tool-use-id");
    if (!toolUseId) {
      if (!currentTurn) return { handled: false };
      currentTurn.parts.push(buildAbsorbedProtocolPart({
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
      appendCommunicationCard(currentTurn ?? callEntry?.anchorTurn, {
        tag: "task-notification",
        text: frameText,
        childExternalId: callEntry?.childExternalId ?? null,
        teammateId: null,
        reportSummary: summary,
        timestamp,
      });
      return {
        handled: true,
        summaryChildExternalId: currentTurn && hasAssistantAnswer(currentTurn)
          ? (callEntry?.childExternalId ?? toolUseId)
          : null,
      };
    }
    if (!currentTurn) return { handled: false };
    currentTurn.parts.push(buildAbsorbedProtocolPart({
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
          tag,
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
    appendCommunicationCard(currentTurn ?? anchorEntry.anchorTurn, {
      tag,
      text: frameText,
      childExternalId: anchorEntry.childExternalId ?? null,
      teammateId,
      reportSummary,
      timestamp,
    });
    return {
      handled: true,
      summaryChildExternalId: currentTurn && hasAssistantAnswer(currentTurn)
        ? (anchorEntry.childExternalId ?? teammateId)
        : null,
    };
  }

  return { handled: false };
}

function handleAgentDispatch(host, ctx) {
  const { entry, args, callId, sessionId, sessionIdFallback, filePath, currentTurn, pendingToolCalls, subagentFiles, externalIdForChild } = ctx;
  let { subagentIndex } = ctx;
  if (subagentFiles.length === 0 && (sessionId || sessionIdFallback)) {
    const rechecked = findSubagentsForSession(host, filePath, sessionId || sessionIdFallback);
    if (rechecked.length > 0) subagentFiles.push(...rechecked);
  }
  let matchedChildId = null;
  let matchedChildPath = null;
  if (subagentFiles.length > 0) {
    const desc = args?.description || "";
    const p = args?.prompt || "";
    const found = subagentFiles.find((s) => (desc && s.prompt.includes(desc)) || (p && s.prompt.includes(p.slice(0, 30))));
    if (found) {
      matchedChildId = found.id;
      matchedChildPath = found.path;
    } else if (subagentIndex < subagentFiles.length) {
      matchedChildId = subagentFiles[subagentIndex].id;
      matchedChildPath = subagentFiles[subagentIndex].path;
      subagentIndex += 1;
    }
  }
  const parentExternalId = sessionId || sessionIdFallback || basenameOf(filePath ?? "", ".jsonl");
  const matchedChild = matchedChildPath
    ? subagentFiles.find((candidate) => candidate.path === matchedChildPath)
    : null;
  const childExternalId = externalIdForChild
    ? externalIdForChild(matchedChild, matchedChildId ?? callId)
    : (matchedChild
        ? childExternalIdForFile(matchedChild, parentExternalId)
        : subagentExternalId(parentExternalId, matchedChildId ?? callId));
  const declaredRole = typeof args?.subagent_type === "string" ? args.subagent_type.trim() : "";
  if (!declaredRole) {
    host.warn(`CodeBuddy subagent ${matchedChildId ?? callId} has no subagent_type; agent_role left empty`);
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
  return subagentIndex;
}

export function parseJsonl(host, lines, sessionIdFallback, filePath, options = {}) {
  const externalIdForChild = typeof options.externalIdForChild === "function" ? options.externalIdForChild : null;
  let sessionId = sessionIdFallback;
  let projectPath = null;
  let sessionTitle = null;
  const turns = [];
  let currentTurn = null;
  const pendingToolCalls = new Map();
  const subagentFiles = Array.isArray(options.subagentFiles)
    ? [...options.subagentFiles]
    : findSubagentsForSession(host, filePath, sessionIdFallback);
  let subagentIndex = 0;
  let pendingSummaryChildId = null;
  const pendingLeadingParts = [];

  const keepTurn = (turn) => Boolean(turn) && (
    isSubstantiveOutput(turn)
    || (turn.prompt_kind !== "system" && Boolean(String(turn.user_text ?? "").trim()))
  );
  const fsmStateOf = (turn) => (!turn ? "idle" : (hasAssistantAnswer(turn) ? "active_answered" : "active_unanswered"));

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
        const part = buildAbsorbedProtocolPart({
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
      if (classification.promptKind === "system" && (HARNESS_CONFIG_TAGS.has(tag) || (classification.plane === "harness" && classification.source === "profile"))) {
        const part = buildAbsorbedProtocolPart({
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
        envelope: buildPromptEnvelopePart(classification.envelope),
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
        _protocol_classified: true,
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
      entry.type === "function_call"
      || (entry.type === "message" && entry.role === "assistant" && Array.isArray(entry.content) && entry.content.some((c) => c?.type === "tool_use"))
    ) {
      const toolUseItem = Array.isArray(entry.content) ? entry.content.find((c) => c?.type === "tool_use") : null;
      const toolName = entry.name || toolUseItem?.name || "tool";
      const callId = entry.callId || entry.id || toolUseItem?.id;
      let args = entry.arguments || toolUseItem?.input;
      if (typeof args === "string") {
        try { args = JSON.parse(args); } catch {}
      }
      if (!isSupportedCodebuddyTool(toolName)) {
        pendingToolCalls.set(callId, { toolName, args, ignored: true });
        continue;
      }
      pendingToolCalls.set(callId, { toolName, args });
      if (toolName === "Agent") {
        subagentIndex = handleAgentDispatch(host, {
          entry, args, callId, sessionId, sessionIdFallback, filePath,
          currentTurn, pendingToolCalls, subagentFiles, subagentIndex, externalIdForChild,
        });
        continue;
      }
      const targetPath = resolveFilePathArg(args);
      if (toolName === "Write" && targetPath && args?.content != null) {
        currentTurn.parts.push(buildWriteFileChangePart({ toolName, callId, args, cwd: entry.cwd }));
        if (entry.timestamp) currentTurn.ended_at = new Date(entry.timestamp).toISOString();
        continue;
      }
      if (toolName === "Edit" && targetPath && args?.old_string != null && args?.new_string != null) {
        currentTurn.parts.push(buildEditFileChangePart({ toolName, callId, args, cwd: entry.cwd }));
        if (entry.timestamp) currentTurn.ended_at = new Date(entry.timestamp).toISOString();
        continue;
      }
      currentTurn.parts.push(buildToolCallPart({ toolName, callId, args, cwd: entry.cwd }));
      if (entry.timestamp) currentTurn.ended_at = new Date(entry.timestamp).toISOString();
      continue;
    }

    if (entry.type === "function_call_result" || (entry.type === "message" && entry.role === "tool")) {
      const callId = entry.callId || entry.id;
      const matchedCall = pendingToolCalls.get(callId);
      const matchedTool = matchedCall?.toolName;
      if (matchedCall?.ignored || (!matchedCall && entry.name && !isSupportedCodebuddyTool(entry.name))) {
        if (entry.timestamp) currentTurn.ended_at = new Date(entry.timestamp).toISOString();
        continue;
      }
      if (matchedTool === "Write" || matchedTool === "Edit") {
        if (entry.status !== "failed") {
          if (entry.timestamp) currentTurn.ended_at = new Date(entry.timestamp).toISOString();
          continue;
        }
        currentTurn.parts = currentTurn.parts.filter(
          (part) => !(part.source_execution_id === callId && part.kind === "file_change"),
        );
      }
      if (matchedTool === "Agent") {
        updateSubagentAnchor(matchedCall.anchorPart, {
          status: entry.status === "failed" ? "failed" : "completed",
          report_summary: summarizeReport(extractToolOutputText(entry.output)),
        });
        if (entry.timestamp) currentTurn.ended_at = new Date(entry.timestamp).toISOString();
        continue;
      }
      currentTurn.parts.push(buildToolResultPart({
        matchedTool,
        matchedCall,
        callId,
        entry,
        outputText: extractToolOutputText(entry.output),
      }));
      if (entry.timestamp) currentTurn.ended_at = new Date(entry.timestamp).toISOString();
      continue;
    }

    if (entry.type === "message" && entry.role === "assistant") {
      currentTurn.parts.push(...extractAssistantMessageParts(entry));
      if (entry.timestamp) currentTurn.ended_at = new Date(entry.timestamp).toISOString();
      if (!currentTurn.model && (entry.providerData?.model || entry.providerData?.requestModelId)) {
        currentTurn.model = entry.providerData.model || entry.providerData.requestModelId;
      }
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
