import { PAYLOAD_POLICY_VERSION, parseMetadata } from "./diff-and-meta.mjs";
import { loadContinuationPolicy, validateSafeRegexPattern } from "./turn-continuation-policy.mjs";

const STRATEGY_PROTOCOL = "ProtocolResume";
const STRATEGY_DUPLICATE = "DuplicateDeadTurn";
const STRATEGY_EXACT = "ExactPhrase";
const STRATEGY_REGEX = "SafeRegex";

const TOKEN_USAGE_FIELDS = ["input_tokens", "cache_read_tokens", "cache_write_tokens", "reasoning_tokens", "output_tokens"];
const TRAILING_PUNCTUATION = new Set([".", "!", "！", "。", "?", "？", "…", "~", "～"]);
const INTERACTIVE_TOOL_KEYS = new Set([
  "askquestion", "question", "askuser", "askuserquestion", "askuserinput", "requestuserinput",
]);
const AWAITING_FLAG_KEYS = [
  "awaiting_user_input", "awaitingUserInput", "pending_user_input", "pendingUserInput",
  "requires_user_input", "requiresUserInput", "requires_human_input", "requiresHumanInput",
  "waiting_for_user_input", "waitingForUserInput", "awaiting_human_decision", "awaitingHumanDecision", "awaiting",
];
const AWAITING_STATUS_VALUES = new Set([
  "awaiting_user_input", "awaiting_input", "waiting_for_user_input", "waiting_for_input",
  "pending_user_input", "requires_user_input", "requires_human_input", "awaiting_human_decision",
]);

const isPlainObject = (value) => Boolean(value) && typeof value === "object" && !Array.isArray(value);
const hasNonEmptyString = (value) => typeof value === "string" && value.trim().length > 0;
const stringList = (value) => (
  Array.isArray(value) ? value.filter((entry) => typeof entry === "string" && entry.length > 0) : []
);
const collapseWhitespace = (text) => String(text ?? "").replace(/\s+/g, " ").trim();
const normalizePhrase = (text) => stripTrailingPunctuation(text).toLowerCase();
const normalizeSemanticKey = (value) => String(value ?? "").trim().toLowerCase().replace(/[\s_-]+/g, "_");
const normalizeToolKey = (value) => String(value ?? "").trim().toLowerCase().replace(/[^a-z0-9]+/g, "");

function stripTrailingPunctuation(text) {
  let output = String(text ?? "").trim();
  while (output.length > 0 && TRAILING_PUNCTUATION.has(output[output.length - 1])) {
    output = output.slice(0, -1).trimEnd();
  }
  return output;
}

function contentCardOf(part, metadata) {
  const card = part?.content_card ?? metadata?.content_card ?? metadata?.contentCard;
  return isPlainObject(card) ? card : null;
}

function cardKindOf(part, metadata) {
  const card = contentCardOf(part, metadata);
  if (!card) return null;
  if (hasNonEmptyString(card.kind)) return card.kind.trim();
  return hasNonEmptyString(card.type) ? card.type.trim() : null;
}

function cardLeafKey(kind) {
  if (typeof kind !== "string") return "";
  const dot = kind.lastIndexOf(".");
  const leaf = dot >= 0 ? kind.slice(dot + 1) : kind;
  return leaf.trim().toLowerCase().replace(/[-_]+/g, "");
}

function semanticRoleKey(part, metadata) {
  const card = contentCardOf(part, metadata);
  return normalizeSemanticKey(card?.semantic_role ?? card?.semanticRole ?? part?.semantic_role);
}

function isUserPart(part, metadata = parseMetadata(part?.metadata_json)) {
  if (!part || typeof part !== "object") return false;
  if (String(part.role ?? "").toLowerCase() === "user") return true;
  return cardLeafKey(cardKindOf(part, metadata)) === "user";
}

function isCommandPart(part, metadata = parseMetadata(part?.metadata_json)) {
  if (!part || typeof part !== "object") return false;
  if (String(part.kind ?? "").toLowerCase() === "command") return true;
  if (semanticRoleKey(part, metadata) === "command") return true;
  if (cardLeafKey(cardKindOf(part, metadata)) === "command") return true;
  return part.command != null && String(part.command).trim() !== "";
}

function isResultPart(part, metadata = parseMetadata(part?.metadata_json)) {
  if (!part || typeof part !== "object") return false;
  if (semanticRoleKey(part, metadata) === "result") return true;
  const cardKind = cardKindOf(part, metadata);
  if (cardKind) {
    const lowerCard = cardKind.toLowerCase();
    if (lowerCard === "result" || lowerCard.endsWith(".result")) return true;
    if (lowerCard.includes(".") || lowerCard === "file_change" || lowerCard === "file-change") return false;
  }
  const kind = String(part.kind ?? "").toLowerCase();
  if (kind === "result") return true;
  if (kind === "file_change") return false;
  const metadataType = String(metadata?.type ?? "").toUpperCase();
  if (metadataType === "RESULT" || metadataType === "RUN_COMMAND" || metadataType === "TOOL_RESULT") return true;
  return String(part.role ?? "").toLowerCase() === "tool"
    && (part.command == null || String(part.command).trim() === "")
    && hasNonEmptyString(part.source_execution_id);
}

function hasPartText(part) {
  return Boolean(part) && typeof part === "object"
    && (hasNonEmptyString(part.text) || hasNonEmptyString(part.command));
}

function isAnswerCandidate(part, metadata = parseMetadata(part?.metadata_json)) {
  if (!part || typeof part !== "object") return false;
  if (isUserPart(part, metadata) || isCommandPart(part, metadata) || isResultPart(part, metadata)) return false;
  const cardKind = cardKindOf(part, metadata);
  if (cardKind) {
    const lowerCard = cardKind.toLowerCase();
    return lowerCard === "answer" || lowerCard.endsWith(".answer");
  }
  if (String(part.role ?? "").toLowerCase() !== "assistant") return false;
  const kind = String(part.kind ?? "").toLowerCase();
  if (!["", "text", "code", "code_block", "codeblock", "markdown"].includes(kind)) return false;
  const text = String(part.text ?? "").trim();
  return !text.startsWith('{"queries":') && !text.startsWith('{"query":');
}

export function turnHasAnswer(turn) {
  if (!turn || typeof turn !== "object") return false;
  if (hasNonEmptyString(turn.response)) return true;
  const parts = Array.isArray(turn.parts) ? turn.parts : [];
  const entries = [];
  let lastToolIndex = -1;
  for (let index = 0; index < parts.length; index += 1) {
    const part = parts[index];
    if (!part || typeof part !== "object") continue;
    const metadata = parseMetadata(part.metadata_json);
    if (isUserPart(part, metadata)) continue;
    if (isCommandPart(part, metadata) || isResultPart(part, metadata)) lastToolIndex = index;
    entries.push({ index, part, metadata });
  }
  for (let cursor = entries.length - 1; cursor >= 0; cursor -= 1) {
    const { part, metadata } = entries[cursor];
    if (metadata?.is_final_answer === true && hasPartText(part)) return true;
  }
  for (let cursor = entries.length - 1; cursor >= 0; cursor -= 1) {
    const { index, part, metadata } = entries[cursor];
    if (!isAnswerCandidate(part, metadata)) continue;
    if (lastToolIndex >= 0 && index <= lastToolIndex) break;
    if (hasPartText(part)) return true;
  }
  return false;
}

function hasAwaitingMarker(object) {
  if (!isPlainObject(object)) return false;
  if (AWAITING_FLAG_KEYS.some((key) => object[key] === true)) return true;
  return ["status", "state"].some((key) => (
    typeof object[key] === "string" && AWAITING_STATUS_VALUES.has(object[key].trim().toLowerCase())
  ));
}

function isInteractiveToolPart(part, metadata) {
  const candidates = [
    part?.tool_name, part?.toolName, part?.name, part?.tool,
    metadata?.tool_name, metadata?.toolName, metadata?.name, metadata?.tool,
    metadata?.tool?.name, metadata?.tool_call?.name, metadata?.toolCall?.name, metadata?.function?.name,
    part?.content_card?.tool_name, metadata?.content_card?.tool_name,
  ];
  if (candidates.some((candidate) => (
    typeof candidate === "string" && INTERACTIVE_TOOL_KEYS.has(normalizeToolKey(candidate))
  ))) return true;
  if (INTERACTIVE_TOOL_KEYS.has(cardLeafKey(cardKindOf(part, metadata)))) return true;
  if (INTERACTIVE_TOOL_KEYS.has(normalizeToolKey(part?.kind))) return true;
  const typeKey = normalizeToolKey(metadata?.type);
  return Boolean(typeKey) && INTERACTIVE_TOOL_KEYS.has(typeKey);
}

export function turnAwaitsUserInput(turn) {
  if (!turn || typeof turn !== "object") return false;
  if (hasAwaitingMarker(turn) || hasAwaitingMarker(parseMetadata(turn.metadata_json))) return true;
  const parts = Array.isArray(turn.parts) ? turn.parts : [];
  for (const part of parts) {
    if (!part || typeof part !== "object") continue;
    if (hasAwaitingMarker(part)) return true;
    const metadata = parseMetadata(part.metadata_json);
    if (hasAwaitingMarker(metadata)) return true;
    if (isInteractiveToolPart(part, metadata)) return true;
  }
  return false;
}

function promptTextOf(turn) {
  if (!turn || typeof turn !== "object") return "";
  if (hasNonEmptyString(turn.user_text)) return turn.user_text;
  if (hasNonEmptyString(turn.prompt)) return turn.prompt;
  if (typeof turn.user_text === "string") return turn.user_text;
  if (typeof turn.prompt === "string") return turn.prompt;
  return typeof turn.prompt_text === "string" ? turn.prompt_text : "";
}

const isSystemTurn = (turn) => turn?.prompt_kind === "system";

function isSubagentTurn(turn) {
  if (!turn || typeof turn !== "object") return false;
  const turnKind = String(turn.turn_kind ?? "").toLowerCase();
  if (turnKind === "subagent" || turnKind === "agent") return true;
  return turn.parent_turn_id != null && String(turn.parent_turn_id).trim() !== "";
}

function parsePurpose(value) {
  if (isPlainObject(value)) return value;
  if (typeof value !== "string" || !value.trim()) return null;
  try {
    const parsed = JSON.parse(value);
    return isPlainObject(parsed) ? parsed : null;
  } catch {
    return null;
  }
}

function isChildSession(session) {
  if (!session || typeof session !== "object") return false;
  if (session.execution_origin === "subagent" || session.user_visible === false) return true;
  if (session.is_subagent === true || session.isSubagent === true) return true;
  if (hasNonEmptyString(session.parent_session_id) || hasNonEmptyString(session.parent_external_id)) return true;
  const purpose = parsePurpose(session.execution_purpose);
  if (!purpose) return false;
  const kind = String(purpose.kind ?? purpose.type ?? "").toLowerCase();
  return kind === "delegate_task" || kind === "subagent";
}

function resolveAdapterPrefix(adapterPrefix, session) {
  if (hasNonEmptyString(adapterPrefix)) return adapterPrefix.trim();
  if (hasNonEmptyString(session?.adapter_id)) return session.adapter_id.trim();
  for (const turn of Array.isArray(session?.turns) ? session.turns : []) {
    for (const part of Array.isArray(turn?.parts) ? turn.parts : []) {
      const kind = part?.content_card?.kind;
      if (typeof kind === "string" && kind.includes(".")) return kind.slice(0, kind.indexOf("."));
    }
  }
  return "agent";
}

function createMatcher(rules) {
  const protocolPrefixes = stringList(rules.protocol_resume_prefixes)
    .map((prefix) => prefix.trim().toLowerCase()).filter(Boolean);
  const exactPhrases = new Set(stringList(rules.exact_phrases).map(normalizePhrase).filter(Boolean));
  const rejectTokens = stringList(rules.reject_if_contains).map((token) => token.toLowerCase());
  const maxPromptChars = Number.isInteger(rules.max_prompt_chars) && rules.max_prompt_chars >= 0
    ? rules.max_prompt_chars
    : 48;
  const duplicateRules = isPlainObject(rules.duplicate_dead_turn) ? rules.duplicate_dead_turn : {};
  const compiledPatterns = [];
  for (const pattern of stringList(rules.safe_regex_patterns)) {
    if (!validateSafeRegexPattern(pattern)) continue;
    try {
      compiledPatterns.push(new RegExp(pattern));
    } catch {
      // Single invalid patterns are skipped so reads never crash.
    }
  }
  return {
    matchesProtocolResume(text) {
      const lower = text.toLowerCase();
      return protocolPrefixes.some((prefix) => lower.startsWith(prefix));
    },
    matchesDuplicate(prev, prevText, nextText) {
      if (duplicateRules.enabled === false) return false;
      if (duplicateRules.require_zero_answer !== false && turnHasAnswer(prev)) return false;
      const normalize = duplicateRules.normalize_whitespace !== false
        ? collapseWhitespace
        : (value) => String(value ?? "").trim();
      const left = normalize(prevText);
      return Boolean(left) && left === normalize(nextText);
    },
    matchesExactPhrase(text) {
      return exactPhrases.has(normalizePhrase(text));
    },
    matchesSafeRegex(text) {
      const trimmed = String(text ?? "").trim();
      if (!trimmed || trimmed.length > maxPromptChars || compiledPatterns.length === 0) return false;
      const lower = trimmed.toLowerCase();
      if (rejectTokens.some((token) => lower.includes(token))) return false;
      const normalized = normalizePhrase(trimmed);
      const candidates = normalized && normalized !== trimmed ? [trimmed, normalized] : [trimmed];
      return compiledPatterns.some((pattern) => candidates.some((candidate) => {
        const match = pattern.exec(candidate);
        return match != null && match[0] === candidate;
      }));
    },
  };
}

function matchContinuation(prev, next, matcher) {
  if (!prev || !next || typeof prev !== "object" || typeof next !== "object") return null;
  if (isSubagentTurn(prev) || isSubagentTurn(next)) return null;
  if (turnHasAnswer(prev) || turnAwaitsUserInput(prev)) return null;
  const nextText = promptTextOf(next);
  if (!nextText || !nextText.trim()) return null;
  const trimmedNext = nextText.trim();
  let strategy = null;
  if (matcher.matchesProtocolResume(trimmedNext)) strategy = STRATEGY_PROTOCOL;
  else if (matcher.matchesDuplicate(prev, promptTextOf(prev), nextText)) strategy = STRATEGY_DUPLICATE;
  else if (matcher.matchesExactPhrase(trimmedNext)) strategy = STRATEGY_EXACT;
  else if (matcher.matchesSafeRegex(trimmedNext)) strategy = STRATEGY_REGEX;
  if (!strategy) return null;
  if (strategy !== STRATEGY_PROTOCOL && (isSystemTurn(prev) || isSystemTurn(next))) return null;
  return strategy;
}

function buildPromptPreview(text) {
  const collapsed = collapseWhitespace(text);
  return collapsed.length <= 80 ? collapsed : `${collapsed.slice(0, 77).trimEnd()}...`;
}

function createContinuationSeparator({ adapterPrefix, strategy, promptText, startedAt }) {
  const preview = buildPromptPreview(promptText);
  const metadata = {
    type: "ambient",
    signal: "ambient",
    payload_policy_version: PAYLOAD_POLICY_VERSION,
    continuation_merged: true,
    continuation_strategy: strategy,
    merged_prompt_preview: preview,
    merged_started_at: startedAt ?? null,
  };
  return {
    role: "assistant",
    kind: "text",
    text: preview,
    language: null,
    command: null,
    cwd: null,
    status: null,
    exit_code: null,
    source_execution_id: null,
    content_card: {
      schema_version: 1,
      kind: `${adapterPrefix}.ambient`,
      semantic_role: "ambient",
      renderer: "compact_action",
    },
    metadata_json: JSON.stringify(metadata),
  };
}

function hasTimestamp(value) {
  if (value == null) return false;
  return typeof value !== "string" || value.trim().length > 0;
}

function timestampComparable(value) {
  if (typeof value === "number" && Number.isFinite(value)) return value;
  if (typeof value === "string") {
    const parsed = Date.parse(value);
    if (Number.isFinite(parsed)) return parsed;
  }
  return null;
}

function pickLatestTimestamp(first, second) {
  const candidates = [first, second].filter((value) => hasTimestamp(value));
  if (candidates.length === 0) return null;
  const timed = candidates
    .map((value) => ({ value, score: timestampComparable(value) }))
    .filter((entry) => entry.score != null);
  if (timed.length > 0) return timed.reduce((best, entry) => (entry.score > best.score ? entry : best)).value;
  return candidates.reduce((best, candidate) => (String(candidate) > String(best) ? candidate : best));
}

const numericOrZero = (value) => (typeof value === "number" && Number.isFinite(value) ? value : 0);
const numericOrNull = (value) => (typeof value === "number" && Number.isFinite(value) ? value : null);
const roundCost = (value) => (Number.isFinite(value) ? Math.round(value * 1e9) / 1e9 : value);

function usageHasSubstance(usage) {
  if (TOKEN_USAGE_FIELDS.some((field) => numericOrNull(usage[field]) != null && usage[field] !== 0)) return true;
  const cost = numericOrNull(usage.host_reported_cost);
  return cost != null && cost !== 0;
}

function mergeTurnUsage(prevUsage, nextUsage) {
  const left = isPlainObject(prevUsage) ? prevUsage : null;
  const right = isPlainObject(nextUsage) ? nextUsage : null;
  if (!left && !right) return null;
  if (!left) return usageHasSubstance(right) ? { ...right } : null;
  if (!right) return usageHasSubstance(left) ? { ...left } : null;
  const merged = {};
  for (const field of TOKEN_USAGE_FIELDS) {
    merged[field] = numericOrZero(left[field]) + numericOrZero(right[field]);
  }
  const leftCost = numericOrNull(left.host_reported_cost);
  const rightCost = numericOrNull(right.host_reported_cost);
  if (leftCost != null || rightCost != null) {
    merged.host_reported_cost = roundCost((leftCost ?? 0) + (rightCost ?? 0));
  }
  for (const field of ["provider", "host_reported_currency"]) {
    if (hasNonEmptyString(left[field])) merged[field] = left[field];
    else if (hasNonEmptyString(right[field])) merged[field] = right[field];
  }
  return usageHasSubstance(merged) ? merged : null;
}

function foldTurns(prev, next, strategy, rules, adapterPrefix) {
  const prevParts = Array.isArray(prev.parts) ? prev.parts : [];
  const nextParts = Array.isArray(next.parts) ? next.parts : [];
  const mergedParts = [...prevParts];
  if (rules.separator_mode !== "silent") {
    mergedParts.push(createContinuationSeparator({
      adapterPrefix,
      strategy,
      promptText: promptTextOf(next),
      startedAt: next.started_at ?? prev.started_at ?? null,
    }));
  }
  mergedParts.push(...nextParts);
  const merged = { ...prev, parts: mergedParts };
  if (!hasTimestamp(prev.started_at) && hasTimestamp(next.started_at)) merged.started_at = next.started_at;
  const latestEnd = pickLatestTimestamp(prev.ended_at, next.ended_at);
  if (latestEnd != null) merged.ended_at = latestEnd;
  if (!hasNonEmptyString(prev.model) && hasNonEmptyString(next.model)) merged.model = next.model;
  const mergedUsage = mergeTurnUsage(prev.usage, next.usage);
  if (mergedUsage) merged.usage = mergedUsage;
  else delete merged.usage;
  return merged;
}

export function mergeInterruptedTurns(session, options = {}) {
  if (!session || typeof session !== "object" || !Array.isArray(session.turns)) return session;
  if (isChildSession(session)) return session;
  const policyInput = options && typeof options === "object" ? options.policy : undefined;
  const rawRules = !policyInput
    ? loadContinuationPolicy().rules
    : (isPlainObject(policyInput.rules) ? policyInput.rules : policyInput);
  if (!isPlainObject(rawRules) || rawRules.enabled === false) return session;
  if (session.turns.length < 2) return session;
  const adapterPrefix = resolveAdapterPrefix(options?.adapterPrefix, session);
  const matcher = createMatcher(rawRules);
  const folded = [];
  let mergeCount = 0;
  for (const turn of session.turns) {
    if (!turn || typeof turn !== "object") {
      folded.push(turn);
      continue;
    }
    const prev = folded[folded.length - 1];
    const strategy = matchContinuation(prev, turn, matcher);
    if (strategy) {
      folded[folded.length - 1] = foldTurns(prev, turn, strategy, rawRules, adapterPrefix);
      mergeCount += 1;
      continue;
    }
    folded.push(turn);
  }
  if (mergeCount === 0) return session;
  session.turns = folded.map((turn, index) => (
    turn && typeof turn === "object" ? { ...turn, turn_index: index } : turn
  ));
  return session;
}

/**
 * 在父会话完成跨轮续接合并与 turn_index 重排后，同步回写子会话
 * `execution_purpose.parent_turn_index`，防止派发锚点指向过期轮次序号。
 * @param {Array<object>} sessions
 * @returns {Array<object>}
 */
export function syncChildParentTurnIndices(sessions) {
  if (!Array.isArray(sessions) || sessions.length === 0) return sessions;
  const childAnchors = new Map();
  for (const session of sessions) {
    if (!session || typeof session !== "object" || !Array.isArray(session.turns)) continue;
    for (const turn of session.turns) {
      if (!turn || typeof turn !== "object" || !Array.isArray(turn.parts)) continue;
      for (const part of turn.parts) {
        if (!part || part.kind !== "subagent") continue;
        const metadata = parseMetadata(part.metadata_json);
        const childExternalId = metadata?.child_external_id;
        if (!hasNonEmptyString(childExternalId)) continue;
        childAnchors.set(childExternalId.trim(), {
          parentExternalId: session.external_id ?? null,
          parentTurnIndex: turn.turn_index,
        });
      }
    }
  }
  if (childAnchors.size === 0) return sessions;
  for (const session of sessions) {
    if (!isChildSession(session) || !hasNonEmptyString(session.external_id)) continue;
    const entry = childAnchors.get(session.external_id.trim());
    if (!entry) continue;
    const purpose = parsePurpose(session.execution_purpose);
    if (!purpose) continue;
    if (purpose.parent_external_id && entry.parentExternalId && purpose.parent_external_id !== entry.parentExternalId) {
      continue;
    }
    if (purpose.parent_turn_index === entry.parentTurnIndex) continue;
    purpose.parent_turn_index = entry.parentTurnIndex;
    session.execution_purpose = JSON.stringify(purpose);
  }
  return sessions;
}
