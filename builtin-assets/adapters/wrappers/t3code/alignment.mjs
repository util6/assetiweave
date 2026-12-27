/**
 * @file Shared T3 Code alignment & prompt unwrapping utilities (single source of truth).
 * Pure JS, zero host/node dependencies.
 */

const T3CODE_WRAPPER_RULES = [
  /<t3_code_instructions>[\s\S]*?<\/t3_code_instructions>/gi,
  /<t3_code_orchestration_instructions>[\s\S]*?<\/t3_code_orchestration_instructions>/gi,
  /<runtime_info>[\s\S]*?<\/runtime_info>/gi,
  /<ADDITIONAL_METADATA>[\s\S]*?<\/ADDITIONAL_METADATA>/gi,
  /<USER_SETTINGS_CHANGE>[\s\S]*?<\/USER_SETTINGS_CHANGE>/gi,
  /<t3_[a-z0-9_]+>[\s\S]*?<\/t3_[a-z0-9_]+>/gi,
];

function parseTimestampMs(value) {
  if (typeof value === "number" && Number.isFinite(value)) return value;
  if (typeof value !== "string" || !value.trim()) return Number.NaN;
  const parsed = Date.parse(value);
  return Number.isFinite(parsed) ? parsed : Number.NaN;
}

/**
 * Extract global run ordinal (`:ordinal:N`) from runId / nodeId.
 * `provider_turns.ordinal` resets across provider_thread_id switches.
 */
export function extractRunOrdinal(turn) {
  if (Number.isInteger(turn?.runOrdinal)) return turn.runOrdinal;
  for (const candidate of [turn?.runId, turn?.nodeId]) {
    if (typeof candidate !== "string" || !candidate) continue;
    const match = candidate.match(/(?:^|:)ordinal:(\d+)\b/i);
    if (match) return parseInt(match[1], 10);
  }
  return null;
}

export function compareProviderTurns(a, b) {
  const runOrdA = extractRunOrdinal(a);
  const runOrdB = extractRunOrdinal(b);
  if (runOrdA !== null && runOrdB !== null && runOrdA !== runOrdB) {
    return runOrdA - runOrdB;
  }

  const startA = parseTimestampMs(a?.startedAt);
  const startB = parseTimestampMs(b?.startedAt);
  if (Number.isFinite(startA) && Number.isFinite(startB) && startA !== startB) {
    return startA - startB;
  }

  const ordA = Number.isInteger(a?.ordinal) ? a.ordinal : Number.MAX_SAFE_INTEGER;
  const ordB = Number.isInteger(b?.ordinal) ? b.ordinal : Number.MAX_SAFE_INTEGER;
  if (ordA !== ordB) return ordA - ordB;

  const endA = parseTimestampMs(a?.completedAt);
  const endB = parseTimestampMs(b?.completedAt);
  if (Number.isFinite(endA) && Number.isFinite(endB) && endA !== endB) {
    return endA - endB;
  }
  return 0;
}

export function sortProviderTurns(turns) {
  return Array.isArray(turns) ? [...turns].sort(compareProviderTurns) : [];
}

function selectMonotonicTimestampMatches(smallTimes, largeTimes) {
  const sLen = smallTimes.length;
  const lLen = largeTimes.length;
  if (sLen === 0 || lLen === 0 || sLen > lLen) return [];

  if (sLen * lLen <= 4096) {
    const stride = lLen + 1;
    const dp = new Float64Array((sLen + 1) * stride).fill(Number.POSITIVE_INFINITY);
    const take = new Uint8Array((sLen + 1) * stride);
    for (let j = 0; j <= lLen; j += 1) dp[j] = 0;

    for (let i = 1; i <= sLen; i += 1) {
      for (let j = i; j <= lLen; j += 1) {
        const skip = dp[i * stride + (j - 1)];
        const prev = dp[(i - 1) * stride + (j - 1)];
        const cost = Number.isFinite(prev)
          ? prev + Math.abs(smallTimes[i - 1] - largeTimes[j - 1])
          : Number.POSITIVE_INFINITY;
        if (cost < skip) {
          dp[i * stride + j] = cost;
          take[i * stride + j] = 1;
        } else {
          dp[i * stride + j] = skip;
        }
      }
    }

    const pairs = new Array(sLen);
    let i = sLen;
    let j = lLen;
    while (i > 0 && j > 0) {
      if (take[i * stride + j]) {
        pairs[i - 1] = j - 1;
        i -= 1;
        j -= 1;
      } else {
        j -= 1;
      }
    }
    return pairs;
  }

  const pairs = new Array(sLen);
  let cursor = 0;
  for (let i = 0; i < sLen; i += 1) {
    const remainingNeeded = sLen - i - 1;
    const maxJ = lLen - remainingNeeded - 1;
    let bestJ = cursor;
    let bestDiff = Math.abs(smallTimes[i] - largeTimes[bestJ]);
    while (bestJ + 1 <= maxJ) {
      const nextDiff = Math.abs(smallTimes[i] - largeTimes[bestJ + 1]);
      if (nextDiff < bestDiff) {
        bestDiff = nextDiff;
        bestJ += 1;
      } else {
        break;
      }
    }
    pairs[i] = bestJ;
    cursor = bestJ + 1;
  }
  return pairs;
}

/**
 * Align native segment turns with provider_turn metadata without ever falling back to turnMeta[0].
 * System turns (`prompt_kind === "system"`) always map to `null`.
 */
export function matchSegmentTurnMeta(segTurns, turnMetaList) {
  if (!Array.isArray(segTurns) || segTurns.length === 0) return [];
  const aligned = new Array(segTurns.length).fill(null);
  if (!Array.isArray(turnMetaList) || turnMetaList.length === 0) return aligned;

  const humanIndices = [];
  for (let i = 0; i < segTurns.length; i += 1) {
    if (segTurns[i]?.prompt_kind !== "system") humanIndices.push(i);
  }
  if (humanIndices.length === 0) return aligned;

  if (humanIndices.length === turnMetaList.length) {
    for (let k = 0; k < humanIndices.length; k += 1) {
      aligned[humanIndices[k]] = turnMetaList[k];
    }
    return aligned;
  }

  const turnTimes = humanIndices.map((idx) => parseTimestampMs(segTurns[idx]?.started_at));
  const metaTimes = turnMetaList.map((meta) => parseTimestampMs(meta?.startedAt ?? meta?.completedAt));
  if (turnTimes.every(Number.isFinite) && metaTimes.every(Number.isFinite)) {
    if (humanIndices.length >= turnMetaList.length) {
      const pickedTurns = selectMonotonicTimestampMatches(metaTimes, turnTimes);
      for (let mIdx = 0; mIdx < pickedTurns.length; mIdx += 1) {
        const hPos = pickedTurns[mIdx];
        if (hPos != null) aligned[humanIndices[hPos]] = turnMetaList[mIdx];
      }
    } else {
      const pickedMetas = selectMonotonicTimestampMatches(turnTimes, metaTimes);
      for (let hPos = 0; hPos < pickedMetas.length; hPos += 1) {
        const mIdx = pickedMetas[hPos];
        if (mIdx != null) aligned[humanIndices[hPos]] = turnMetaList[mIdx];
      }
    }
    return aligned;
  }

  const pairCount = Math.min(humanIndices.length, turnMetaList.length);
  for (let k = 0; k < pairCount; k += 1) {
    aligned[humanIndices[k]] = turnMetaList[k];
  }
  return aligned;
}

/** Strip T3 instruction wrapper tags; prefer `<user_request>` inner content. */
export function unwrapT3CodePromptText(rawText) {
  if (!rawText || typeof rawText !== "string") return null;
  const innerMatch = rawText.match(/<user_request>([\s\S]*?)<\/user_request>/);
  if (innerMatch) {
    const inner = innerMatch[1].trim();
    if (inner) return inner;
  }
  let cleaned = rawText;
  for (const pattern of T3CODE_WRAPPER_RULES) {
    cleaned = cleaned.replace(pattern, "");
  }
  cleaned = cleaned.replace(/<\/?(?:USER_REQUEST|user_request)[^>]*>/gi, "");
  return cleaned.trim() || null;
}

function takeNextUnused(queue, usedIndices) {
  if (!Array.isArray(queue)) return -1;
  for (const idx of queue) {
    if (!usedIndices.has(idx)) return idx;
  }
  return -1;
}

/**
 * Safely backfill clean DB user messages onto turns:
 * - skips system turns
 * - each DB message is consumed at most once
 * - unmatched human turns try exact unwrapped text match (for inline steer)
 * - positional fallback only when total and remaining counts both match exactly
 */
export function alignCleanUserMessages(turns, segmentTurnMeta, userMessages) {
  const matched = new Set();
  if (!Array.isArray(turns) || turns.length === 0 || !Array.isArray(userMessages) || userMessages.length === 0) {
    return matched;
  }

  const humanIndices = [];
  for (let i = 0; i < turns.length; i += 1) {
    if (turns[i]?.prompt_kind !== "system") humanIndices.push(i);
  }
  if (humanIndices.length === 0) return matched;

  const msgs = [];
  const byNodeId = new Map();
  const byRunId = new Map();
  for (const message of userMessages) {
    if (typeof message?.text !== "string" || !message.text.trim()) continue;
    const msgIndex = msgs.length;
    msgs.push({ ...message, trimmedText: message.text.trim() });
    if (message.nodeId) {
      const queue = byNodeId.get(message.nodeId) ?? [];
      queue.push(msgIndex);
      byNodeId.set(message.nodeId, queue);
    }
    if (message.runId) {
      const queue = byRunId.get(message.runId) ?? [];
      queue.push(msgIndex);
      byRunId.set(message.runId, queue);
    }
  }
  if (msgs.length === 0) return matched;

  const usedMsgIndices = new Set();

  for (const turnIndex of humanIndices) {
    const meta = Array.isArray(segmentTurnMeta) ? segmentTurnMeta[turnIndex] : null;
    let msgIndex = meta?.nodeId ? takeNextUnused(byNodeId.get(meta.nodeId), usedMsgIndices) : -1;
    if (msgIndex < 0 && meta?.runId) {
      msgIndex = takeNextUnused(byRunId.get(meta.runId), usedMsgIndices);
    }
    if (msgIndex >= 0) {
      usedMsgIndices.add(msgIndex);
      turns[turnIndex].user_text = msgs[msgIndex].trimmedText;
      matched.add(turnIndex);
    }
  }

  for (const turnIndex of humanIndices) {
    if (matched.has(turnIndex)) continue;
    const rawPrompt = String(turns[turnIndex]?.user_text ?? "");
    const candidate = (unwrapT3CodePromptText(rawPrompt) ?? rawPrompt).trim();
    if (!candidate) continue;
    const msgIndex = msgs.findIndex((msg, idx) => !usedMsgIndices.has(idx) && msg.trimmedText === candidate);
    if (msgIndex >= 0) {
      usedMsgIndices.add(msgIndex);
      turns[turnIndex].user_text = msgs[msgIndex].trimmedText;
      matched.add(turnIndex);
    }
  }

  const remainingHuman = humanIndices.filter((idx) => !matched.has(idx));
  const remainingMsgs = [];
  for (let idx = 0; idx < msgs.length; idx += 1) {
    if (!usedMsgIndices.has(idx)) remainingMsgs.push(idx);
  }
  if (
    remainingHuman.length > 0 &&
    humanIndices.length === msgs.length &&
    remainingHuman.length === remainingMsgs.length
  ) {
    for (let k = 0; k < remainingHuman.length; k += 1) {
      const turnIndex = remainingHuman[k];
      const msgIndex = remainingMsgs[k];
      usedMsgIndices.add(msgIndex);
      turns[turnIndex].user_text = msgs[msgIndex].trimmedText;
      matched.add(turnIndex);
    }
  }

  return matched;
}

/**
 * Build canonical `execution_purpose` for delegated T3 Code threads.
 * User-initiated `fork` threads without `delegatedFrom` return `null`.
 */
export function buildT3CodeDelegatePurpose(lineage, makeExternalId) {
  if (!lineage || typeof lineage !== "object") return null;
  const parentThreadId = typeof lineage.parentThreadId === "string" && lineage.parentThreadId.trim()
    ? lineage.parentThreadId.trim()
    : null;
  const delegatedFrom = typeof lineage.delegatedFrom === "string" && lineage.delegatedFrom.trim()
    ? lineage.delegatedFrom.trim()
    : null;
  const relationship = typeof lineage.relationshipToParent === "string" && lineage.relationshipToParent.trim()
    ? lineage.relationshipToParent.trim()
    : null;
  const creationSource = typeof lineage.creationSource === "string" && lineage.creationSource.trim()
    ? lineage.creationSource.trim()
    : null;
  if (relationship === "fork" && !delegatedFrom) {
    return null;
  }
  const isDelegated = Boolean(parentThreadId || delegatedFrom) ||
    (relationship === "subagent" && creationSource !== "provider");
  if (!isDelegated) return null;
  return JSON.stringify({
    kind: "delegate_task",
    parent_external_id: parentThreadId ? makeExternalId(parentThreadId) : null,
    parent_turn_index: null,
    agent_role: null,
    spawn_anchor: null,
    delegated_from: delegatedFrom,
    parent_thread_id: parentThreadId,
    relationship_to_parent: relationship,
  });
}

export function t3CodeLineageVersionParts(lineage) {
  if (!lineage || typeof lineage !== "object") return [];
  const parentThreadId = typeof lineage.parentThreadId === "string" ? lineage.parentThreadId.trim() : "";
  const delegatedFrom = typeof lineage.delegatedFrom === "string" ? lineage.delegatedFrom.trim() : "";
  const relationship = typeof lineage.relationshipToParent === "string" ? lineage.relationshipToParent.trim() : "";
  if (!parentThreadId && !delegatedFrom && !relationship) return [];
  return [`lineage:${relationship}:${parentThreadId}:${delegatedFrom}`];
}
