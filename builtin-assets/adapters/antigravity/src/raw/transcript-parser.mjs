import { existsSync } from "node:fs";
import path from "node:path";
import { forEachFileLine, readStableJsonlObjects } from "../../jsonl-reader.mjs";
import { emitWarning, firstNonEmptyString, collapseWhitespace } from "../lib/protocol.mjs";
import { displayTurns, extractUserRequestText, reasoningPart, sanitizeSessionShortTitle, textPart } from "../lib/text-budget.mjs";
import { inferProjectPathFromToolCalls, inferProjectPathFromTranscriptSteps } from "../domain/project-path.mjs";
import {
  commitFileOperationCache,
  fileOperationFromToolCall,
  matchPendingFileOperation,
  operationFromMatchedCall,
} from "../domain/file-diff.mjs";
import { isSubagentCall, resolveTurnForStep, subagentAnchorPart, subagentItemsFromCall, subagentStatusFromRegistryState } from "../domain/subagents.mjs";
import {
  findMatchingToolCallIndex,
  isCodeActionFailureText,
  isSupportedAntigravityTool,
} from "../domain/tool-matching.mjs";
import { toolCallExecutionId, toolCallParts, toolResultPart } from "../domain/tool-parts.mjs";
import { classifyPromptText, promptEnvelopePart } from "../domain/protocol-runtime.mjs";
import { agentToolAmbientPart, isAgentToolNotificationText } from "../domain/protocol-routing.mjs";
import { buildAbsorbedProtocolPart } from "../../protocol-frames/index.mjs";
import { turnHasAnswer } from "../../payload-policy.mjs";
import {
  applyAskQuestionResult,
  isAckOnlyPlanResult,
  isAskQuestionTool,
  stripEnvelopeText,
} from "../domain/plan-and-question.mjs";

export const IGNORED_STEP_TYPES = new Set([
  "CONVERSATION_HISTORY",
  "KNOWLEDGE_ARTIFACTS",
  "CHECKPOINT",
  "SYSTEM_MESSAGE",
]);

export const DEFAULT_USAGE_MODEL = "gemini-2.5-pro";

export function findTranscriptFile(conversationDir) {
  const logsDir = path.join(conversationDir, ".system_generated", "logs");
  const fullPath = path.join(logsDir, "transcript_full.jsonl");
  if (existsSync(fullPath)) return fullPath;
  const shortPath = path.join(logsDir, "transcript.jsonl");
  if (existsSync(shortPath)) return shortPath;
  const directFull = path.join(conversationDir, "transcript_full.jsonl");
  if (existsSync(directFull)) return directFull;
  const directShort = path.join(conversationDir, "transcript.jsonl");
  if (existsSync(directShort)) return directShort;
  return null;
}

export function conversationDirForTranscript(transcriptPath) {
  const logsDir = path.dirname(transcriptPath);
  const systemDir = path.dirname(logsDir);
  if (path.basename(systemDir) === ".system_generated") return path.dirname(systemDir);
  return logsDir;
}

export function readTranscriptSteps(transcriptPath) {
  const steps = [];
  try {
    forEachFileLine(transcriptPath, (line) => {
      if (!line.trim()) return;
      try {
        steps.push(JSON.parse(line));
      } catch {}
    });
  } catch {
    return [];
  }
  return steps;
}

export function readStableTranscriptSteps(transcriptPath, computeToken) {
  const { objects, versionToken } = readStableJsonlObjects(transcriptPath, computeToken);
  return { steps: objects, versionToken };
}

function tokenCount(value) {
  const num = Number(value);
  return Number.isFinite(num) && num > 0 ? Math.trunc(num) : 0;
}

export function accumulateTurnUsage(turn, step) {
  if (!turn || !step) return;
  const delta = {
    input_tokens: tokenCount(step.input_tokens),
    output_tokens: tokenCount(step.output_tokens),
    cache_read_tokens: tokenCount(step.cache_read_tokens),
    cache_write_tokens: tokenCount(step.cache_write_tokens),
    reasoning_tokens: tokenCount(step.reasoning_tokens),
  };
  const total = delta.input_tokens + delta.output_tokens + delta.cache_read_tokens
    + delta.cache_write_tokens + delta.reasoning_tokens;
  if (total === 0) return;
  if (!turn.usage) {
    turn.usage = {
      input_tokens: 0,
      output_tokens: 0,
      cache_read_tokens: 0,
      cache_write_tokens: 0,
      reasoning_tokens: 0,
      provider: "google",
    };
  }
  for (const key of Object.keys(delta)) turn.usage[key] += delta[key];
  if (!turn.model) turn.model = DEFAULT_USAGE_MODEL;
}

export function buildTurnsFromSteps(steps, options = {}) {
  const registryEntries = Array.isArray(options.registryEntries) ? options.registryEntries.slice() : [];
  const normalizeUserText = typeof options.normalizeUserText === "function"
    ? options.normalizeUserText
    : (text) => text;
  const turns = [];
  const anchors = [];
  const stepIndexTurns = new Map();
  let current = null;
  let projectPath = null;
  let currentModel = null;
  let dispatchOrdinal = 0;
  const pendingFileOperations = [];
  const pendingToolCalls = [];
  const knownFileContents = new Map();
  const fsmStateOf = (turn) => (!turn ? "idle" : (turnHasAnswer(turn) ? "active_answered" : "active_unanswered"));

  const takeRegistryEntry = (item) => {
    if (registryEntries.length === 0) return null;
    let index = item?.role ? registryEntries.findIndex((entry) => entry.role === item.role) : -1;
    if (index < 0 && item?.typeName) {
      index = registryEntries.findIndex((entry) => entry.typeName === item.typeName);
    }
    if (index < 0) index = 0;
    return registryEntries.splice(index, 1)[0] ?? null;
  };

  const appendDispatchAnchor = (item) => {
    if (!current) return null;
    const entry = takeRegistryEntry(item);
    dispatchOrdinal += 1;
    const spawnAnchor = entry?.conversationId
      ?? firstNonEmptyString(item?.id)
      ?? `${current.external_id}:dispatch:${dispatchOrdinal}`;
    const childExternalId = entry?.conversationId ?? spawnAnchor;
    const agentRole = firstNonEmptyString(entry?.role, item?.role, entry?.typeName, item?.typeName);
    const prompt = firstNonEmptyString(item?.prompt);
    const title = collapseWhitespace(sanitizeSessionShortTitle(prompt, 80))
      || firstNonEmptyString(entry?.typeName, entry?.role, item?.typeName, item?.role)
      || "Subagent task";
    const part = subagentAnchorPart({
      childExternalId,
      spawnAnchor,
      agentRole,
      title,
      status: entry ? subagentStatusFromRegistryState(entry.state) : "completed",
    });
    current.parts.push(part);
    anchors.push({
      part,
      turn: current,
      entry,
      childId: entry?.conversationId ?? null,
      agentRole,
      spawnAnchor,
      prompt,
      titleHint: firstNonEmptyString(entry?.typeName, entry?.role, item?.typeName, item?.role),
    });
    return part;
  };

  const openSystemTurn = (stepIndex, text, title, timestamp, promptTag) => {
    const turn = {
      external_id: `turn-${turns.length}`,
      turn_index: turns.length,
      user_text: text,
      title,
      started_at: timestamp,
      ended_at: null,
      model: currentModel,
      parts: [],
      prompt_kind: "system",
      prompt_tag: promptTag,
    };
    if (Number.isInteger(stepIndex)) stepIndexTurns.set(stepIndex, turn);
    return turn;
  };

  for (const step of steps) {
    if (!step) continue;
    const source = step.source ?? "";
    const type = step.type ?? "";
    const timestamp = step.created_at ?? null;

    if (typeof step.content === "string") {
      const match = step.content.match(/The user changed setting [`']?Model Selection[`']? from .+? to (.+?)(?:\.\s+[A-Z]|\n|$)/i);
      if (match) {
        currentModel = match[1].replace(/\.+$/, "").trim();
        if (current && !current.model) current.model = currentModel;
      }
    }
    if (step.model) {
      currentModel = String(step.model);
      if (current && !current.model) current.model = currentModel;
    }

    if (Number.isInteger(step.step_index) && current) stepIndexTurns.set(step.step_index, current);

    // Wire-First：SYSTEM_MESSAGE / CONTEXT_SUMMARY 直接以 isSystemByWire 信号送入协议帧引擎。
    // 后台任务回报（Agent Tool 平面）在活跃轮内降级为折叠过程卡片，独立出现且无回答时由空轮守卫丢弃；
    // 其余系统注入仅当尚无活跃用户轮次时创建会话前导 system Turn。
    if (source === "SYSTEM" && (type === "SYSTEM_MESSAGE" || type === "CONTEXT_SUMMARY")) {
      const content = String(step.content ?? "").trim();
      if (!content) continue;
      const classification = classifyPromptText(content, { isSystemByWire: true }, fsmStateOf(current));
      if (classification.dropped) continue;
      if (isAgentToolNotificationText(content)) {
        if (current) {
          current.parts.push(agentToolAmbientPart({
            tag: classification.tag,
            text: content,
            metadata: { wire_source: "system", step_type: type },
          }));
          current.ended_at = timestamp ?? current.ended_at;
          continue;
        }
        current = openSystemTurn(step.step_index, content, classification.title, timestamp, classification.tag ?? "background-task-completed");
        continue;
      }
      if (current) {
        current.parts.push(buildAbsorbedProtocolPart({
          adapterPrefix: "antigravity",
          tag: classification.tag ?? type.toLowerCase(),
          plane: classification.plane ?? "harness",
          text: content,
          metadata: { source: "system_wire", step_type: type, disposition: classification.disposition, route: "process_card" },
        }));
        current.ended_at = timestamp ?? current.ended_at;
        continue;
      }
      current = openSystemTurn(step.step_index, content, classification.title, timestamp, classification.promptTag ?? type.toLowerCase());
      continue;
    }

    if (source === "SYSTEM" && IGNORED_STEP_TYPES.has(type)) continue;

    if (type === "USER_INPUT" && source === "USER_EXPLICIT") {
      const rawContent = String(step.content ?? "").trim();
      if (!rawContent) continue;
      const isUnclosedRequest = /^\s*<USER_REQUEST>/i.test(rawContent) && !/<\/USER_REQUEST>/i.test(rawContent);
      const inputText = isUnclosedRequest ? extractUserRequestText(rawContent) : rawContent;
      if (!inputText) continue;
      const classification = classifyPromptText(inputText, {}, fsmStateOf(current));
      if (classification.dropped) continue;
      if (isAgentToolNotificationText(inputText)) {
        if (current) {
          current.parts.push(agentToolAmbientPart({
            tag: classification.tag,
            text: inputText,
            metadata: { wire_source: "user_input" },
          }));
          current.ended_at = timestamp ?? current.ended_at;
          continue;
        }
        current = openSystemTurn(step.step_index, inputText, classification.title, timestamp, classification.tag ?? "background-task-completed");
        continue;
      }
      if (classification.promptKind === "system" && current) {
        // 无 tool-use-id 的系统回调（如 task-notification）吸收进当前活跃轮，绝不另开空系统轮。
        current.parts.push(buildAbsorbedProtocolPart({
          adapterPrefix: "antigravity",
          tag: classification.tag ?? "system_callback",
          plane: classification.plane ?? "agent_tool",
          text: inputText,
          metadata: { route: "process_card", wire_source: "user_input", disposition: classification.disposition },
        }));
        current.ended_at = timestamp ?? current.ended_at;
        continue;
      }
      if (
        classification.promptKind !== "system"
        && !classification.envelope
        && /^\s*<USER_REQUEST\b/i.test(rawContent)
        && !extractUserRequestText(rawContent)
      ) {
        continue;
      }
      const normalizedText = classification.promptKind === "system"
        ? classification.prompt
        : (normalizeUserText(classification.prompt, turns.length) || classification.prompt);
      if (!normalizedText) continue;
      const envelope = promptEnvelopePart(classification.envelope);
      if (current) turns.push(current);
      pendingFileOperations.length = 0;
      pendingToolCalls.length = 0;
      current = {
        external_id: `turn-${turns.length}`,
        turn_index: turns.length,
        user_text: normalizedText,
        title: classification.title,
        started_at: timestamp,
        ended_at: null,
        model: currentModel,
        parts: envelope ? [envelope] : [],
        ...(classification.promptKind
          ? { prompt_kind: classification.promptKind, prompt_tag: classification.promptTag }
          : {}),
      };
      if (Number.isInteger(step.step_index)) stepIndexTurns.set(step.step_index, current);
      continue;
    }

    if (!current) continue;

    if (type === "PLANNER_RESPONSE" && (source === "MODEL" || source === "PLANNER" || !source)) {
      accumulateTurnUsage(current, step);
    }

    if (type === "PLANNER_RESPONSE" && source === "MODEL") {
      const thinkingText = String(step.thinking ?? "").trim();
      if (thinkingText) {
        const thinkingPart = reasoningPart(thinkingText);
        if (thinkingPart) current.parts.push(thinkingPart);
      }

      const responseText = String(step.content ?? "").trim();
      const toolCalls = Array.isArray(step.tool_calls) ? step.tool_calls : [];
      const subagentCalls = toolCalls.filter(isSubagentCall);
      const otherCalls = toolCalls.filter((call) => !isSubagentCall(call));

      if (responseText) {
        const part = textPart("assistant", responseText);
        if (part) current.parts.push(part);
      }

      if (otherCalls.length > 0) {
        const supportedCalls = [];
        for (let idx = 0; idx < otherCalls.length; idx += 1) {
          const call = otherCalls[idx];
          if (!call?.name) continue;
          const executionId = toolCallExecutionId(call, current.external_id, current.parts.length + idx + 1);
          call.execution_id = executionId;
          const ignored = !isSupportedAntigravityTool(call.name);
          pendingToolCalls.push({ executionId, name: call.name, args: call.args, ignored });
          if (!ignored) supportedCalls.push(call);
        }
        if (supportedCalls.length > 0) {
          pendingFileOperations.push(
            ...supportedCalls
              .map((call) => fileOperationFromToolCall(call, knownFileContents, {
                mutateCache: false,
                executionId: call.execution_id,
              }))
              .filter(Boolean),
          );
          current.parts.push(...toolCallParts(supportedCalls, current.external_id));
          projectPath ??= inferProjectPathFromToolCalls(supportedCalls);
        }
      }

      if (subagentCalls.length > 0) {
        for (const call of subagentCalls) {
          if (!call?.name) continue;
          const executionId = toolCallExecutionId(call, current.external_id, current.parts.length + 1);
          call.execution_id = executionId;
          pendingToolCalls.push({ executionId, name: call.name, args: call.args, isSubagentDispatch: true });
        }
        const items = subagentCalls.flatMap((call) => subagentItemsFromCall(call));
        if (items.length === 0) {
          items.push({ role: null, typeName: subagentCalls[0]?.name ?? null, prompt: null, model: null });
        }
        for (const item of items) appendDispatchAnchor(item);
      }

      current.ended_at = timestamp;
      continue;
    }

    if (source === "MODEL" || source === "SYSTEM") {
      const resultTypes = [
        "RUN_COMMAND", "CODE_ACTION", "VIEW_FILE",
        "GREP_SEARCH", "LIST_DIRECTORY", "ERROR_MESSAGE", "GENERIC",
      ];
      if (resultTypes.includes(type)) {
        const matchedIndex = findMatchingToolCallIndex(pendingToolCalls, step, stripEnvelopeText);
        const matchedCall = matchedIndex >= 0 ? pendingToolCalls.splice(matchedIndex, 1)[0] : null;
        const sourceExecutionId = matchedCall?.executionId ?? null;

        if (matchedCall?.ignored || (!matchedCall && step.tool_name && !isSupportedAntigravityTool(step.tool_name))) {
          current.ended_at = timestamp;
          continue;
        }
        if (matchedCall?.isSubagentDispatch || (matchedCall && isSubagentCall(matchedCall))) {
          current.ended_at = timestamp;
          continue;
        }
        if (matchedCall && isAskQuestionTool(matchedCall.name)) {
          const paired = applyAskQuestionResult(current, matchedCall, step.content, step.status);
          if (paired) {
            current.ended_at = timestamp;
            continue;
          }
        }
        if (matchedCall && isAckOnlyPlanResult(matchedCall.name, step.content, step.status)) {
          current.ended_at = timestamp;
          continue;
        }

        const isCodeAction = type === "CODE_ACTION" || (matchedCall && /write|replace|edit|patch/i.test(matchedCall.name));
        const consumedFileOperation = isCodeAction
          ? (matchPendingFileOperation(pendingFileOperations, step.content, sourceExecutionId)
            || operationFromMatchedCall(matchedCall, knownFileContents, {
              mutateCache: false,
              executionId: sourceExecutionId,
            }))
          : null;
        const failedCodeAction = isCodeAction && (
          type === "ERROR_MESSAGE"
          || step.status === "ERROR"
          || step.status === "CANCELLED"
          || isCodeActionFailureText(step.content)
        );
        const fileOperation = failedCodeAction ? null : consumedFileOperation;
        const effectiveStep = failedCodeAction && step.status !== "ERROR"
          ? { ...step, status: "ERROR", error: step.error ?? stripEnvelopeText(step.content) }
          : step;
        if (fileOperation) {
          commitFileOperationCache(fileOperation, knownFileContents);
        }

        current.parts.push(...toolResultPart(effectiveStep, fileOperation, sourceExecutionId, matchedCall));
        current.ended_at = timestamp;
      }
    }
  }
  if (current) turns.push(current);

  for (const entry of registryEntries) {
    const turn = resolveTurnForStep(entry.spawnStepIndex, stepIndexTurns, turns);
    if (!turn) {
      emitWarning(`Antigravity subagent ${entry.conversationId} has no dispatching turn; skipped`);
      continue;
    }
    const agentRole = firstNonEmptyString(entry.role, entry.typeName);
    const title = firstNonEmptyString(entry.typeName, entry.role) ?? "Subagent task";
    const part = subagentAnchorPart({
      childExternalId: entry.conversationId,
      spawnAnchor: entry.conversationId,
      agentRole,
      title,
      status: subagentStatusFromRegistryState(entry.state),
    });
    turn.parts.push(part);
    anchors.push({
      part,
      turn,
      entry,
      childId: entry.conversationId,
      agentRole,
      spawnAnchor: entry.conversationId,
      prompt: null,
      titleHint: firstNonEmptyString(entry.typeName, entry.role),
    });
  }

  for (let i = 0; i < turns.length; i++) {
    turns[i].turn_index = i;
  }
  if (!projectPath) {
    projectPath = inferProjectPathFromTranscriptSteps(steps);
  }
  if (projectPath) {
    for (const turn of turns) {
      for (const part of turn.parts) {
        if (part.kind === "command" && !part.cwd) {
          part.cwd = projectPath;
        }
      }
    }
  }
  return { turns, projectPath, anchors };
}

export { displayTurns, extractUserRequestText };
