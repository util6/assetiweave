const T3CODE_WRAPPER_RULES = [
  /<t3_code_instructions>[\s\S]*?<\/t3_code_instructions>/gi,
  /<t3_code_orchestration_instructions>[\s\S]*?<\/t3_code_orchestration_instructions>/gi,
  /<runtime_info>[\s\S]*?<\/runtime_info>/gi,
  /<ADDITIONAL_METADATA>[\s\S]*?<\/ADDITIONAL_METADATA>/gi,
  /<USER_SETTINGS_CHANGE>[\s\S]*?<\/USER_SETTINGS_CHANGE>/gi,
  /<t3_[a-z0-9_]+>[\s\S]*?<\/t3_[a-z0-9_]+>/gi,
];

/** 剥离 T3 注入的指令/编排/运行时包装块，优先取 `<user_request>` 内文。 */
export function unwrapT3CodePromptText(rawText) {
  if (!rawText || typeof rawText !== "string") return null;
  const innerMatch = rawText.match(/<user_request>([\s\S]*?)<\/user_request>/i);
  if (innerMatch) {
    const inner = innerMatch[1].trim();
    if (inner) return inner;
  }
  let cleaned = rawText;
  for (const pattern of T3CODE_WRAPPER_RULES) cleaned = cleaned.replace(pattern, "");
  cleaned = cleaned.replace(/<\/?(?:USER_REQUEST|user_request)[^>]*>/gi, "");
  return cleaned.trim() || null;
}

/**
 * 干净用户原话回填：优先按 `nodeId` / `runId` 精确匹配；跨 Provider 场景严禁盲目下标回填，
 * 仅当轮次数量与原话数量完全相等时才允许下标兜底。
 * 返回已被回填（精确匹配或下标兜底）的轮次下标集合，调用方据此决定是否继续剥壳。
 */
export function alignCleanUserMessages(turns, turnMeta, userMessages) {
  const matched = new Set();
  if (!Array.isArray(turns) || turns.length === 0) return matched;
  if (!Array.isArray(userMessages) || userMessages.length === 0) return matched;

  const byNodeId = new Map();
  const byRunId = new Map();
  for (const msg of userMessages) {
    if (msg.nodeId && !byNodeId.has(msg.nodeId)) byNodeId.set(msg.nodeId, msg.text);
    if (msg.runId && !byRunId.has(msg.runId)) byRunId.set(msg.runId, msg.text);
  }

  for (let i = 0; i < turns.length; i += 1) {
    const meta = turnMeta[i];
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
