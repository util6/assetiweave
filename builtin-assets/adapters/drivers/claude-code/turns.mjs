/**
 * @file Stateful JSONL event-stream parser for Claude Code.
 * Handles wire-first classification driven by `protocol-profile.json`, notification-to-anchor
 * backfill, inline sidechain capture, local command dropping, and turn usage accumulation.
 */
import profile from "./protocol-profile.json" with { type: "json" };
import {
  compactObject,
  contentItemsOfType,
  eventPayload,
  extractText,
  isUserToolResultMessage,
  projectPathFromValue,
  realUserText,
  roleOf,
  sanitizeSessionShortTitle,
  stringField,
  toolText,
  wireFlagsFromRecord,
} from "./fields.mjs";
import { accumulateTurnUsage, FALLBACK_USAGE_MODEL } from "./usage.mjs";
import {
  subagentAnchorPart,
  subagentExternalId,
  summarizeReport,
  updateSubagentAnchor,
} from "./subagents.mjs";
import { assistantMessageParts, toolPart, toolResultPart } from "./tool-parts.mjs";

const ENVELOPE_TAGS = new Set((profile.envelopeTags || []).map((t) => t.toLowerCase()));
const SYSTEM_TAGS = new Set((profile.systemTags || []).map((t) => t.toLowerCase()));
const REQUEST_TAGS = new Set((profile.requestTags || []).map((t) => t.toLowerCase()));
const BRACKET_MARKERS = (profile.bracketMarkers || []).map((m) => m.toLowerCase());
const LOCAL_CMD_PREFIXES = (profile.localCommandPrefixes || []).map((p) => p.toLowerCase());
const ACCORDION_HARNESS_TAGS = new Set([
  "cb_summary",
  "context_summary",
  "conversation_history_summary",
  "t3_code_instructions",
  "t3_code_orchestration_instructions",
]);

function innerTagText(text, tag) {
  const match = String(text ?? "").match(new RegExp(`<${tag}[^>]*>([\\s\\S]*?)<\\/${tag}>`, "i"));
  return match ? match[1].trim() : null;
}

function parseTagAttrs(rawAttrText) {
  const attrs = {};
  const attrRe = /([a-zA-Z_][\w-]*)\s*=\s*(?:"([^"]*)"|'([^']*)')/g;
  let match;
  while ((match = attrRe.exec(rawAttrText || ""))) {
    attrs[match[1]] = match[2] ?? match[3] ?? "";
  }
  return attrs;
}

function matchWireRule(wire) {
  for (const rule of profile.wireRules || []) {
    const entries = Object.entries(rule.match || {});
    const matched = entries.every(([key, expected]) => {
      if (key === "origin.kind") return wire?.origin?.kind === expected;
      return wire?.[key] === expected;
    });
    if (matched) return rule;
  }
  return null;
}

function dispositionFor(rule, fsmState) {
  if (!rule) return null;
  if (fsmState === "idle") return rule.whenIdle ?? null;
  if (fsmState === "active_unanswered") return rule.whenUnanswered ?? null;
  return rule.whenAnswered ?? null;
}

function stripTagsBySet(raw, tagSet) {
  const kept = [];
  const extracted = [];
  let cursor = 0;
  const openRe = /<([a-zA-Z][\w-]*)(\s[^>]*)?>/g;
  while (cursor < raw.length) {
    openRe.lastIndex = cursor;
    const match = openRe.exec(raw);
    if (!match) {
      kept.push(raw.slice(cursor));
      break;
    }
    const tag = match[1].toLowerCase();
    const closeToken = `</${match[1]}>`;
    const closeIdx = raw.toLowerCase().indexOf(closeToken.toLowerCase(), openRe.lastIndex);
    if (closeIdx < 0) {
      kept.push(raw.slice(cursor, openRe.lastIndex));
      cursor = openRe.lastIndex;
      continue;
    }
    const endIdx = closeIdx + closeToken.length;
    if (tagSet.has(tag)) {
      kept.push(raw.slice(cursor, match.index));
      extracted.push({
        tag,
        attrs: parseTagAttrs(match[2]),
        raw: raw.slice(match.index, endIdx),
        inner: raw.slice(openRe.lastIndex, closeIdx).trim(),
      });
      cursor = endIdx;
    } else {
      kept.push(raw.slice(cursor, openRe.lastIndex));
      cursor = openRe.lastIndex;
    }
  }
  return { remainder: kept.join("").trim(), extracted };
}

function isLocalCommandPrefix(text) {
  const trimmed = String(text ?? "").trim().toLowerCase();
  if (!trimmed) return false;
  return LOCAL_CMD_PREFIXES.some((prefix) => {
    if (trimmed === prefix) return true;
    if (!trimmed.startsWith(prefix)) return false;
    const next = trimmed[prefix.length];
    return /\s/.test(next);
  });
}

function classifyRecordPrompt(rawText, wire, fsmState) {
  const raw = String(rawText ?? "");
  const trimmed = raw.trim();
  const base = {
    prompt: trimmed,
    promptKind: null,
    promptTag: null,
    envelope: null,
    title: null,
    disposition: "StripAndOpenHumanTurn",
    plane: "human",
    source: "text",
    tag: null,
    attrs: {},
    dropped: false,
  };
  if (!trimmed) return base;

  const wireRule = matchWireRule(wire);
  if (wireRule) {
    const disposition = dispositionFor(wireRule, fsmState) || "AbsorbIntoActiveTurn";
    return {
      ...base,
      disposition,
      plane: wireRule.plane || "harness",
      source: "wire",
      dropped: disposition === "Drop",
    };
  }

  if (isLocalCommandPrefix(trimmed)) {
    return { ...base, disposition: "Drop", plane: "harness", source: "profile", dropped: true };
  }

  const lower = trimmed.toLowerCase();
  for (const marker of BRACKET_MARKERS) {
    if (lower === `[${marker}]` || lower.startsWith(`[${marker}]`)) {
      const rule = profile.tagDispositions?.[marker];
      const disposition = dispositionFor(rule, fsmState) || "AbsorbIntoActiveTurn";
      return {
        ...base,
        disposition,
        plane: rule?.plane || "harness",
        source: "profile",
        tag: marker,
        dropped: disposition === "Drop",
      };
    }
  }

  // Check explicit request wrapper tag (<user_request>) first.
  for (const reqTag of REQUEST_TAGS) {
    const match = trimmed.match(new RegExp(`<${reqTag}(?:\\s[^>]*)?>([\\s\\S]*?)<\\/${reqTag}>`, "i"));
    if (match?.[1]?.trim()) {
      const env = stripTagsBySet(trimmed, ENVELOPE_TAGS);
      const envelopeText = env.extracted.map((e) => e.raw).join("\n\n").trim() || null;
      return {
        ...base,
        prompt: match[1].trim(),
        envelope: envelopeText,
        source: "profile",
      };
    }
  }

  // Strip envelope/system tags and determine whether real human text remains.
  const allKnownTags = new Set([...ENVELOPE_TAGS, ...SYSTEM_TAGS]);
  const parsed = stripTagsBySet(trimmed, allKnownTags);
  const firstTag = parsed.extracted[0] ?? null;

  if (!parsed.remainder && firstTag) {
    const tagRule = profile.tagDispositions?.[firstTag.tag];
    if (tagRule) {
      const disposition = dispositionFor(tagRule, fsmState) || "AbsorbIntoActiveTurn";
      return {
        ...base,
        disposition,
        plane: tagRule.plane || "harness",
        source: "profile",
        tag: firstTag.tag,
        attrs: firstTag.attrs,
        dropped: disposition === "Drop",
        promptKind: disposition === "OpenSystemTurn" ? "system" : null,
        promptTag: disposition === "OpenSystemTurn" ? firstTag.tag : null,
      };
    }
    if (firstTag.tag === "task-notification" || firstTag.tag === "subagent_notification") {
      return {
        ...base,
        disposition: "AbsorbIntoActiveTurn",
        plane: firstTag.tag === "subagent_notification" ? "subagent" : "agent_tool",
        source: "profile",
        tag: firstTag.tag,
        attrs: firstTag.attrs,
      };
    }
    if (ENVELOPE_TAGS.has(firstTag.tag)) {
      const disposition = fsmState === "idle" ? "AttachToSession" : "AbsorbIntoActiveTurn";
      return {
        ...base,
        disposition,
        plane: "harness",
        source: "profile",
        tag: firstTag.tag,
        attrs: firstTag.attrs,
      };
    }
    if (SYSTEM_TAGS.has(firstTag.tag)) {
      return {
        ...base,
        disposition: "OpenSystemTurn",
        plane: "harness",
        source: "profile",
        tag: firstTag.tag,
        attrs: firstTag.attrs,
        promptKind: "system",
        promptTag: firstTag.tag,
        title: sanitizeSessionShortTitle(firstTag.inner || firstTag.raw),
      };
    }
  }

  if (parsed.extracted.length > 0 && parsed.remainder) {
    const envelopeText = parsed.extracted
      .filter((e) => ENVELOPE_TAGS.has(e.tag))
      .map((e) => e.raw)
      .join("\n\n")
      .trim() || null;
    return {
      ...base,
      prompt: parsed.remainder,
      envelope: envelopeText,
      source: "profile",
    };
  }

  return base;
}

function buildPromptEnvelopePart(text) {
  if (!text || !String(text).trim()) return null;
  return {
    role: "system",
    kind: "metadata",
    text: String(text).trim(),
    language: null,
    command: null,
    cwd: null,
    status: null,
    exit_code: null,
    command_label: "宿主上下文",
    metadata_json: null,
    content_card: {
      schema_version: 1,
      kind: "prompt_envelope",
      semantic_role: "ambient",
      renderer: "accordion",
    },
  };
}

function buildAbsorbedPart({ tag, plane, text, metadata }) {
  const lowered = String(tag ?? "").toLowerCase();
  const body = String(text ?? "").trim();
  const useAccordion = plane === "harness" && (
    ACCORDION_HARNESS_TAGS.has(lowered) || body.length > 240 || body.includes("\n")
  );
  const commandLabel = useAccordion
    ? (ACCORDION_HARNESS_TAGS.has(lowered)
      ? (lowered.includes("summary") ? "上下文摘要" : "宿主上下文")
      : tag)
    : null;
  return {
    role: "system",
    kind: "metadata",
    text: body,
    language: null,
    command: null,
    cwd: null,
    status: null,
    exit_code: null,
    command_label: commandLabel,
    metadata_json: JSON.stringify(compactObject({
      ...metadata,
      type: "protocol_frame",
      tag: tag || "protocol",
      plane: plane || "harness",
    })),
    content_card: {
      schema_version: 1,
      kind: "claude-code.ambient",
      semantic_role: "ambient",
      renderer: useAccordion ? "accordion" : "compact_action",
    },
  };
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

function turnHasAnswer(turn) {
  if (!turn || !Array.isArray(turn.parts)) return false;
  return turn.parts.some((part) => (
    part?.role === "assistant"
    && (part.kind === "text" || part.kind === "code")
    && part.content_card?.semantic_role !== "reasoning"
    && Boolean(String(part.text ?? "").trim())
  ));
}

function notificationSummary(text) {
  return innerTagText(text, "summary") ?? innerTagText(text, "result") ?? String(text ?? "").trim();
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
    try {
      const meta = JSON.parse(anchor?.metadata_json ?? "{}");
      const childId = String(meta.child_external_id ?? "");
      return childId === teammateId || childId.endsWith(`:${teammateId}`) || meta.spawn_anchor === teammateId;
    } catch {
      return false;
    }
  }) ?? null;
}

export function parseJsonl(host, lines, options = {}) {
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

  const buildContextPart = (classification, userText, wire, metadata = {}) => buildAbsorbedPart({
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
      current.parts.push(buildAbsorbedPart({
        tag: "subagent_notification",
        plane: "subagent",
        text: rawText,
        metadata: { route: "subagent_anchor", ...(teammateId ? { teammate_id: teammateId } : {}) },
      }));
      current.ended_at = timestamp;
      return true;
    }
    const toolUseId = innerTagText(rawText, "tool-use-id");
    if (!toolUseId) {
      if (!current) return false;
      current.parts.push(buildAbsorbedPart({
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
      current.parts.push(buildAbsorbedPart({
        tag: "task-notification",
        plane: "agent_tool",
        text: notificationSummary(rawText),
        metadata: { tool_use_id: toolUseId, ...(call?.name ? { tool_name: call.name } : {}) },
      }));
      current.ended_at = timestamp;
    }
    return true;
  };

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
          child_external_id: parentExternalId ? subagentExternalId(parentExternalId, agentId) : agentId,
        });
      }
      bucket.rows.push(line);
      continue;
    }
    if (value?.isSidechain === true && !ignoreSidechain) continue;

    if (userText) {
      const wire = wireFlagsFromRecord(value);
      const fsmState = fsmStateOf(current);
      const classification = classifyRecordPrompt(userText, wire, fsmState);
      if (classification.dropped) continue;
      const notificationCandidate = (classification.tag === "task-notification" || classification.tag === "subagent_notification")
        ? classification
        : (/<(?:task-notification|subagent_notification)\b/i.test(userText)
          ? classifyRecordPrompt(userText, {}, fsmState)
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
          current.parts.push(buildAbsorbedPart({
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
      if (current && (isSubstantiveOutput(current)
        || (current.prompt_kind !== "system" && Boolean(String(current.user_text ?? "").trim())))) {
        turns.push(current);
      }
      const envelope = buildPromptEnvelopePart(classification.envelope);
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
        _protocol_classified: true,
        ...(classification.promptKind
          ? { prompt_kind: classification.promptKind, prompt_tag: classification.promptTag }
          : {}),
      };
      pendingSubagentCallId = null;
      pendingInlineAnchor = null;
      continue;
    }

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
        const childExternalId = parentExternalId ? subagentExternalId(parentExternalId, agentId) : String(agentId);
        const title = meta?.description ?? inputObj.description ?? inputObj.subagent_type ?? inputObj.role ?? agentTool.name;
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
        if (!meta) pendingInlineAnchor = anchor;
        current.ended_at = timestamp;
        continue;
      }

      current.parts.push(...assistantMessageParts(payload, value));
      current.ended_at = timestamp;
      if (!current.model) {
        current.model = stringField(payload?.message, ["model"])
          ?? stringField(payload, ["model"])
          ?? stringField(value?.message, ["model"])
          ?? stringField(value, ["model"])
          ?? null;
      }
      continue;
    }

    if (recordType.includes("tool") || recordType.includes("shell") || recordType === "patch") {
      current.parts.push(...toolPart(host, payload));
      current.ended_at = timestamp;
    }
  }

  if (current && (isSubstantiveOutput(current)
    || (current.prompt_kind !== "system" && Boolean(String(current.user_text ?? "").trim())))) {
    turns.push(current);
  }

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

  for (let i = 0; i < turns.length; i += 1) {
    turns[i].turn_index = i;
    if (turns[i].usage && !turns[i].model) turns[i].model = FALLBACK_USAGE_MODEL;
  }
  return { turns, projectPath, sidechain };
}
