/**
 * @file T3 Code 指令壳剥离与干净用户原话按 runId/nodeId 精确对齐。
 */
const T3CODE_WRAPPER_RULES = [
  /<t3_code_instructions>[\s\S]*?<\/t3_code_instructions>/gi,
  /<t3_code_orchestration_instructions>[\s\S]*?<\/t3_code_orchestration_instructions>/gi,
  /<runtime_info>[\s\S]*?<\/runtime_info>/gi,
  /<ADDITIONAL_METADATA>[\s\S]*?<\/ADDITIONAL_METADATA>/gi,
  /<USER_SETTINGS_CHANGE>[\s\S]*?<\/USER_SETTINGS_CHANGE>/gi,
  /<t3_[a-z0-9_]+>[\s\S]*?<\/t3_[a-z0-9_]+>/gi,
];

/** 剥离 T3 注入在原生 prompt 外层的指令包装壳；优先取 `<user_request>` 内文。 */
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

/**
 * 以轮次的 runId / nodeId 精确回填数据库侧干净原话，返回命中下标集合。
 * 仅在「轮次数量与原话数量相等」时才允许数组下标兜底，绝不在跨 Provider 场景盲贴。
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

  for (let index = 0; index < turns.length; index += 1) {
    const meta = segmentTurnMeta[index];
    const exact = (meta?.nodeId && byNodeId.get(meta.nodeId))
      || (meta?.runId && byRunId.get(meta.runId))
      || null;
    if (exact && exact.trim()) {
      turns[index].user_text = exact.trim();
      matched.add(index);
    }
  }

  if (matched.size < turns.length && turns.length === userMessages.length) {
    for (let index = 0; index < turns.length; index += 1) {
      if (matched.has(index)) continue;
      const fallbackText = userMessages[index]?.text?.trim();
      if (fallbackText) {
        turns[index].user_text = fallbackText;
        matched.add(index);
      }
    }
  }
  return matched;
}
