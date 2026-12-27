/**
 * @file Claude Code JSONL 事件流解析（轮次切分、Wire 路由与内联子代理捕获）
 */
import { stringField } from "../lib/json.mjs";
import { sanitizeSessionShortTitle } from "../lib/text.mjs";
import {
  subagentAnchorPart,
  subagentExternalId,
  summarizeReport,
  updateSubagentAnchor,
} from "../domain/subagents.mjs";
import {
  classifyPromptText,
  hasSubstantiveTurnOutput,
  promptEnvelopePart,
} from "../domain/protocol-runtime.mjs";
import { buildAbsorbedProtocolPart } from "../../protocol-frames/index.mjs";
import { turnHasAnswer } from "../../payload-policy.mjs";
import {
  contentItemsOfType,
  eventPayload,
  extractText,
  isUserToolResultMessage,
  projectPathFromValue,
  realUserText,
  roleOf,
  toolText,
  wireFlagsFromRecord,
} from "./payload-fields.mjs";
import { assistantMessageParts, toolPart, toolResultPart } from "./tool-parts.mjs";
import { accumulateTurnUsage, FALLBACK_USAGE_MODEL } from "./turn-usage.mjs";

function innerTagText(text, tag) {
  const match = String(text ?? "").match(new RegExp(`<${tag}[^>]*>([\\s\\S]*?)<\\/${tag}>`, "i"));
  return match ? match[1].trim() : null;
}

function notificationSummary(text) {
  return innerTagText(text, "summary") ?? innerTagText(text, "result") ?? String(text ?? "").trim();
}

function parseAnchorMetadata(part) {
  try {
    const parsed = JSON.parse(part?.metadata_json ?? "{}");
    return parsed && typeof parsed === "object" && !Array.isArray(parsed) ? parsed : {};
  } catch {
    return {};
  }
}

function findAnchor(toolCalls, pendingAnchors, teammateId) {
  const candidates = [];
  for (const call of toolCalls.values()) {
    if (call?.anchor) candidates.push(call.anchor);
  }
  for (const anchor of pendingAnchors.values()) {
    if (anchor && !candidates.includes(anchor)) candidates.push(anchor);
  }
  if (!teammateId) return candidates[0] ?? null;
  return candidates.find((anchor) => {
    const metadata = parseAnchorMetadata(anchor);
    const childId = String(metadata.child_external_id ?? "");
    return childId === teammateId
      || childId.endsWith(`:${teammateId}`)
      || metadata.spawn_anchor === teammateId;
  }) ?? null;
}

/**
 * 解析一段会话事件流为交互轮次。
 *
 * Wire-First：顶层 `origin.kind` / `turnOrigin` / `promptSource` / `isMeta` /
 * `isSynthetic` / `isCompactSummary` 与协议帧标签统一交给共享协议帧引擎分类；
 * 本地命令噪声 Drop，`[Request interrupted by user]` 吸收进当前活跃轮，
 * `<task-notification>` / `<subagent_notification>` 按来源路由到子代理锚点或 Agent Tool 过程卡片。
 */
export function parseJsonl(text, options = {}) {
  const parentExternalId = options.parentExternalId ?? null;
  const subagentMetaByToolUseId = options.subagentMetaByToolUseId ?? new Map();
  const collectSidechain = options.collectSidechain === true;
  const ignoreSidechain = options.ignoreSidechain === true;
  const turns = [];
  let current = null;
  let projectPath = null;
  let pendingSubagentCallId = null;
  let pendingInlineAnchor = null;
  const pendingAnchors = new Map();
  const toolCalls = new Map();
  const sidechain = new Map();
  const pendingLeadingParts = [];
  const fsmStateOf = (turn) => (!turn ? "idle" : (turnHasAnswer(turn) ? "active_answered" : "active_unanswered"));

  const buildContextPart = (classification, userText, wire, metadata = {}) => buildAbsorbedProtocolPart({
    adapterPrefix: "claude-code",
    tag: classification.tag ?? "wire-context",
    plane: classification.plane ?? "harness",
    text: userText,
    metadata: {
      disposition: classification.disposition,
      ...(wire.isMeta ? { isMeta: true } : {}),
      ...(wire.isSynthetic ? { isSynthetic: true } : {}),
      ...(wire.isCompactSummary ? { isCompactSummary: true } : {}),
      ...(wire.origin?.kind ? { origin_kind: wire.origin.kind } : {}),
      ...(wire.turnOrigin ? { turn_origin: wire.turnOrigin } : {}),
      ...(wire.promptSource ? { prompt_source: wire.promptSource } : {}),
      ...metadata,
    },
  });

  const handleNotificationFrame = (classification, rawText, timestamp) => {
    if (classification.tag === "subagent_notification") {
      const teammateId = classification.attrs?.teammate_id ?? null;
      const anchor = findAnchor(toolCalls, pendingAnchors, teammateId);
      if (anchor) {
        updateSubagentAnchor(anchor, {
          status: "completed",
          report_summary: summarizeReport(notificationSummary(rawText)),
        });
        if (current) current.ended_at = timestamp;
        return true;
      }
      if (!current) return false;
      current.parts.push(buildAbsorbedProtocolPart({
        adapterPrefix: "claude-code",
        tag: "subagent_notification",
        plane: "subagent",
        text: rawText,
        metadata: {
          route: "subagent_anchor",
          ...(teammateId ? { teammate_id: teammateId } : {}),
        },
      }));
      current.ended_at = timestamp;
      return true;
    }
    const toolUseId = innerTagText(rawText, "tool-use-id");
    if (!toolUseId) {
      if (!current) return false;
      current.parts.push(buildAbsorbedProtocolPart({
        adapterPrefix: "claude-code",
        tag: classification.tag ?? "task-notification",
        plane: "agent_tool",
        text: notificationSummary(rawText),
        metadata: { route: "process_card", missing_tool_use_id: true },
      }));
      current.ended_at = timestamp;
      return true;
    }
    const call = toolCalls.get(toolUseId);
    if (call && (call.name === "Agent" || call.name === "Task")) {
      const anchor = call.anchor ?? pendingAnchors.get(toolUseId);
      if (anchor) {
        updateSubagentAnchor(anchor, {
          status: "completed",
          report_summary: summarizeReport(notificationSummary(rawText)),
        });
      }
      if (current) current.ended_at = timestamp;
      return true;
    }
    if (current) {
      current.parts.push(buildAbsorbedProtocolPart({
        adapterPrefix: "claude-code",
        tag: "task-notification",
        plane: "agent_tool",
        text: notificationSummary(rawText),
        metadata: {
          tool_use_id: toolUseId,
          ...(call?.name ? { tool_name: call.name } : {}),
        },
      }));
      current.ended_at = timestamp;
    }
    return true;
  };

  const lines = Array.isArray(text) ? text : String(text ?? "").split(/\r?\n/);
  for (const line of lines) {
    if (!line.trim()) continue;
    let value;
    try {
      value = JSON.parse(line);
    } catch {
      continue;
    }
    const payload = eventPayload(value);
    projectPath ??= projectPathFromValue(value) ?? projectPathFromValue(payload);
    const timestamp = stringField(value, ["timestamp", "created_at", "updated_at"]);
    const role = roleOf(payload) ?? roleOf(value);
    const recordType = stringField(payload, ["type"]) ?? stringField(value, ["type"]) ?? "";
    const userText = realUserText(value, payload, role, recordType);

    // 0. 内联子代理流：缓存到独立桶，稍后产出隐藏子会话
    if (value?.isSidechain === true && collectSidechain && !ignoreSidechain) {
      const agentId = stringField(value, ["agentId", "agent_id"]) ?? "inline";
      let bucket = sidechain.get(agentId);
      if (!bucket) {
        bucket = { rows: [], anchor: null, turn: current, insertAt: current?.parts.length ?? 0 };
        sidechain.set(agentId, bucket);
      }
      if (!bucket.anchor && pendingInlineAnchor) {
        bucket.anchor = pendingInlineAnchor;
        pendingInlineAnchor = null;
        updateSubagentAnchor(bucket.anchor, {
          child_external_id: parentExternalId
            ? subagentExternalId(parentExternalId, agentId)
            : agentId,
        });
      }
      bucket.rows.push(line);
      continue;
    }
    if (value?.isSidechain === true && !ignoreSidechain) continue;

    // 1. 真实人类提问 / 协议帧（Wire 优先；但携带 isSynthetic/isMeta 的通知帧仍先解析 tool-use-id 回填锚点）
    if (userText) {
      const wire = wireFlagsFromRecord(value);
      const fsmState = fsmStateOf(current);
      const classification = classifyPromptText(userText, wire, fsmState);
      if (classification.dropped) continue;
      const notificationCandidate = (classification.tag === "task-notification" || classification.tag === "subagent_notification")
        ? classification
        : (/<(?:task-notification|subagent_notification)\b/i.test(userText)
          ? classifyPromptText(userText, {}, fsmState)
          : null);
      if (notificationCandidate && (notificationCandidate.tag === "task-notification" || notificationCandidate.tag === "subagent_notification")) {
        if (handleNotificationFrame(notificationCandidate, userText, timestamp)) continue;
      }
      if (wire.isMeta || wire.isSynthetic || wire.isCompactSummary) {
        const part = buildContextPart(classification, userText, wire);
        if (current) {
          current.parts.push(part);
          current.ended_at = timestamp;
        } else {
          pendingLeadingParts.push(part);
        }
        continue;
      }
      if (classification.tag === "request interrupted by user") {
        if (current) {
          current.parts.push(buildAbsorbedProtocolPart({
            adapterPrefix: "claude-code",
            tag: "request interrupted by user",
            plane: "harness",
            text: userText,
            metadata: { interrupted: true, route: "interrupt" },
          }));
          current.ended_at = timestamp;
        }
        continue;
      }
      if (classification.disposition === "AttachToSession" || classification.disposition === "AbsorbIntoActiveTurn") {
        const part = buildContextPart(classification, userText, wire, { route: "process_card" });
        if (current) {
          current.parts.push(part);
          current.ended_at = timestamp;
        } else {
          pendingLeadingParts.push(part);
        }
        continue;
      }
      if (current && (hasSubstantiveTurnOutput(current)
        || (current.prompt_kind !== "system" && Boolean(String(current.user_text ?? "").trim())))) {
        turns.push(current);
      }
      const envelope = promptEnvelopePart(classification.envelope);
      const leadingParts = pendingLeadingParts.splice(0);
      current = {
        external_id: stringField(payload, ["id", "uuid"]) ?? stringField(value, ["id", "uuid"]) ?? `turn-${turns.length}`,
        turn_index: turns.length,
        user_text: classification.prompt,
        title: classification.title,
        started_at: timestamp,
        ended_at: null,
        model: null,
        parts: [...leadingParts, ...(envelope ? [envelope] : [])],
        ...(classification.promptKind
          ? { prompt_kind: classification.promptKind, prompt_tag: classification.promptTag }
          : {}),
      };
      pendingSubagentCallId = null;
      pendingInlineAnchor = null;
      continue;
    }

    // 2. 派发子代理的工具结果：回填锚点，不再额外落一份结果零件
    if (current) accumulateTurnUsage(current, value);
    if (pendingSubagentCallId && isUserToolResultMessage(payload)) {
      const toolResults = contentItemsOfType(payload, "tool_result");
      const matched = toolResults.find(
        (item) => item.tool_use_id === pendingSubagentCallId || item.id === pendingSubagentCallId,
      );
      if (matched) {
        const outputText = toolText(matched)
          || (typeof matched?.content === "string" ? matched.content : "")
          || extractText(matched)
          || "";
        updateSubagentAnchor(pendingAnchors.get(pendingSubagentCallId), {
          status: "completed",
          report_summary: summarizeReport(outputText),
        });
        pendingAnchors.delete(pendingSubagentCallId);
        pendingSubagentCallId = null;
        if (current) current.ended_at = timestamp;
        continue;
      }
    }

    if (!current) continue;

    if (isUserToolResultMessage(payload)) {
      const resultParts = contentItemsOfType(payload, "tool_result").flatMap((item) => toolResultPart(item, value));
      current.parts.push(...resultParts);
      current.ended_at = timestamp;
      continue;
    }

    if (role === "assistant") {
      const contentItems = Array.isArray(payload?.content) ? payload.content : [];
      for (const item of contentItems) {
        if (item?.type === "tool_use" && item.id) {
          toolCalls.set(item.id, { name: item.name ?? null, anchor: null });
        }
      }
      const agentTool = contentItems.find(
        (item) => item?.type === "tool_use" && (item.name === "Agent" || item.name === "Task"),
      );

      if (agentTool) {
        const preItems = payload.content.filter((item) => item !== agentTool);
        if (preItems.length > 0) {
          current.parts.push(...assistantMessageParts({ ...payload, content: preItems }, value));
        }
        const spawnAnchor = agentTool.id ?? null;
        const inputObj = agentTool.input || {};
        const meta = spawnAnchor ? subagentMetaByToolUseId.get(spawnAnchor) : null;
        const agentId = meta?.agentId ?? spawnAnchor ?? `subagent-${current.parts.length}`;
        const childExternalId = parentExternalId
          ? subagentExternalId(parentExternalId, agentId)
          : String(agentId);
        const title = meta?.description
          ?? inputObj.description
          ?? inputObj.subagent_type
          ?? inputObj.role
          ?? agentTool.name;
        const anchor = subagentAnchorPart({
          childExternalId,
          spawnAnchor,
          agentRole: meta?.agentType ?? inputObj.subagent_type ?? inputObj.role ?? agentTool.name,
          title,
          status: "running",
        });
        current.parts.push(anchor);
        if (spawnAnchor) {
          pendingAnchors.set(spawnAnchor, anchor);
          pendingSubagentCallId = spawnAnchor;
          toolCalls.set(spawnAnchor, { name: agentTool.name, anchor });
        }
        // 没有 meta.json 时子代理身份只能从随后的内联流里得知
        if (!meta) pendingInlineAnchor = anchor;
        current.ended_at = timestamp;
        continue;
      }

      current.parts.push(...assistantMessageParts(payload, value));
      current.ended_at = timestamp;
      if (!current.model) {
        current.model = stringField(payload?.message, ["model"]) ?? stringField(payload, ["model"]) ?? stringField(value?.message, ["model"]) ?? stringField(value, ["model"]) ?? null;
      }
      continue;
    }

    if (recordType.includes("tool") || recordType.includes("shell") || recordType === "patch") {
      current.parts.push(...toolPart(payload));
      current.ended_at = timestamp;
    }
  }
  if (current && (hasSubstantiveTurnOutput(current)
    || (current.prompt_kind !== "system" && Boolean(String(current.user_text ?? "").trim())))) {
    turns.push(current);
  }

  // 没有对应 Agent 工具调用的内联子代理：在它出现的位置补一个锚点，
  // 保证"派发必有锚点"这一契约在纯内联宿主数据上也成立。
  for (const [agentId, bucket] of sidechain) {
    if (bucket.anchor || !bucket.turn) continue;
    const promptText = bucket.rows
      .map((raw) => {
        try {
          const parsed = JSON.parse(raw);
          return realUserText(parsed, eventPayload(parsed), roleOf(eventPayload(parsed)) ?? roleOf(parsed), "user");
        } catch {
          return null;
        }
      })
      .find(Boolean);
    const anchor = subagentAnchorPart({
      childExternalId: parentExternalId ? subagentExternalId(parentExternalId, agentId) : agentId,
      spawnAnchor: null,
      agentRole: "Sidechain Subagent",
      title: promptText ? sanitizeSessionShortTitle(promptText) : "Sidechain Subagent",
      status: "completed",
    });
    bucket.turn.parts.splice(Math.min(bucket.insertAt, bucket.turn.parts.length), 0, anchor);
    bucket.anchor = anchor;
  }

  for (let i = 0; i < turns.length; i++) {
    turns[i].turn_index = i;
    // 只在有 token 的轮次兜底 model，保证「有 usage 就有 model」用于算费归属。
    if (turns[i].usage && !turns[i].model) turns[i].model = FALLBACK_USAGE_MODEL;
  }
  return { turns, projectPath, sidechain };
}
