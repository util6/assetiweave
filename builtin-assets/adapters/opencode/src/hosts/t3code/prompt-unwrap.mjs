const T3CODE_WRAPPER_RULES = [
  /<t3_code_instructions>[\s\S]*?<\/t3_code_instructions>/gi,
  /<t3_code_orchestration_instructions>[\s\S]*?<\/t3_code_orchestration_instructions>/gi,
  /<runtime_info>[\s\S]*?<\/runtime_info>/gi,
  /<ADDITIONAL_METADATA>[\s\S]*?<\/ADDITIONAL_METADATA>/gi,
  /<USER_SETTINGS_CHANGE>[\s\S]*?<\/USER_SETTINGS_CHANGE>/gi,
  /<t3_[a-z0-9_]+>[\s\S]*?<\/t3_[a-z0-9_]+>/gi,
];

export function unwrapT3CodePromptText(rawText) {
  if (!rawText || typeof rawText !== "string") return null;
  const innerMatch = rawText.match(/<user_request>([\s\S]*?)<\/user_request>/i);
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

/**
 * 干净原话回填：优先按轮次的 runId / nodeId 精确匹配（跨 Provider 场景绝不按下标盲贴），
 * 仅当"轮次数量与原话数量相等"时才允许数组下标兜底。
 * 返回已经被精确命中的轮次下标集合，供调用方决定是否对剩余轮次剥壳。
 */
export function alignCleanUserMessages(turns, segmentTurnMeta, userMessages) {
  const matched = new Set();
  if (!Array.isArray(turns) || turns.length === 0 || !Array.isArray(userMessages) || userMessages.length === 0) {
    return matched;
  }

  const byNodeId = new Map();
  const byRunId = new Map();
  for (const message of userMessages) {
    if (message.nodeId && !byNodeId.has(message.nodeId)) byNodeId.set(message.nodeId, message.text);
    if (message.runId && !byRunId.has(message.runId)) byRunId.set(message.runId, message.text);
  }

  for (let i = 0; i < turns.length; i += 1) {
    const meta = segmentTurnMeta[i];
    const exact = (meta?.nodeId && byNodeId.get(meta.nodeId))
      || (meta?.runId && byRunId.get(meta.runId))
      || null;
    if (exact && exact.trim()) {
      turns[i].user_text = exact.trim();
      matched.add(i);
    }
  }

  if (matched.size < turns.length && turns.length === userMessages.length) {
    for (let i = 0; i < turns.length; i += 1) {
      if (matched.has(i)) continue;
      const fallbackText = userMessages[i]?.text?.trim();
      if (fallbackText) {
        turns[i].user_text = fallbackText;
        matched.add(i);
      }
    }
  }
  return matched;
}
