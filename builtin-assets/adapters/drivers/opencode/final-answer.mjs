/**
 * @file OpenCode explicit final-answer marker convergence (driver-local hook).
 *
 * When a turn's last substantive assistant text answer is followed only by
 * interactive question tools (`question` / `ask_question`), command invocations,
 * or interrupted tool results, mark that answer with `metadata_json.is_final_answer = true`.
 */

const INTERACTIVE_QUESTION_TOOLS = new Set(["question", "ask_question"]);

function parseMetadataObject(part) {
  if (!part?.metadata_json) return {};
  if (typeof part.metadata_json === "object") return { ...part.metadata_json };
  try {
    const parsed = JSON.parse(part.metadata_json);
    return parsed && typeof parsed === "object" && !Array.isArray(parsed) ? parsed : {};
  } catch {
    return {};
  }
}

function toolNamesOf(part, metadata) {
  const names = new Set();
  for (const value of [part?.tool_name, metadata.tool_name, metadata.tool]) {
    if (typeof value === "string" && value.trim()) names.add(value.trim().toLowerCase());
  }
  return names;
}

function isInteractiveQuestionPart(part) {
  if (!part) return false;
  const metadata = parseMetadataObject(part);
  const names = toolNamesOf(part, metadata);
  for (const name of INTERACTIVE_QUESTION_TOOLS) {
    if (names.has(name)) return true;
  }
  const cardType = part.content_card?.kind ?? metadata.content_card?.type ?? "";
  const looksLikeTool = part.role === "tool"
    || part.kind === "tool"
    || part.kind === "command"
    || part.role === "assistant"
    || String(cardType).includes("tool");
  if (!looksLikeTool) return false;
  const text = String(part.text ?? "").trim();
  return /^(?:question|ask_question)\b/i.test(text);
}

function isInterruptedToolResultPart(part) {
  if (!part) return false;
  const metadata = parseMetadataObject(part);
  const roleLikeTool = part.role === "tool"
    || part.kind === "tool"
    || part.kind === "command"
    || part.role === "assistant";
  if (!roleLikeTool) return false;
  const text = String(part.text ?? "");
  if (/Tool execution interrupted/i.test(text)) return true;
  if (/interrupted|aborted/i.test(String(metadata.status ?? part.status ?? ""))) return true;
  const error = metadata.error;
  if (error && typeof error === "object" && /interrupted|aborted/i.test(String(error.message ?? error.type ?? ""))) {
    return true;
  }
  return false;
}

function isReasoningPart(part, metadata) {
  if (metadata.type === "reasoning") return true;
  if (part.content_card?.semantic_role === "reasoning") return true;
  const kind = String(part.content_card?.kind ?? metadata.content_card?.kind ?? "");
  return kind.endsWith(".reasoning") || kind.endsWith(".thought");
}

function isAssistantTextAnswer(part) {
  if (!part || part.role !== "assistant") return false;
  if (part.kind !== "text" && part.kind !== "code") return false;
  const text = String(part.text ?? "").trim();
  if (!text) return false;
  const metadata = parseMetadataObject(part);
  return !isReasoningPart(part, metadata);
}

export function markExplicitFinalAnswers(turn) {
  if (!turn || !Array.isArray(turn.parts) || turn.parts.length === 0) return false;
  let lastAnswerIndex = -1;
  for (let index = 0; index < turn.parts.length; index += 1) {
    if (isAssistantTextAnswer(turn.parts[index])) lastAnswerIndex = index;
  }
  if (lastAnswerIndex < 0) return false;
  const tail = turn.parts
    .slice(lastAnswerIndex + 1)
    .filter((part) => parseMetadataObject(part).type !== "protocol_frame");
  if (tail.length === 0) return false;
  const isCommandInvocation = (part) => part?.kind === "command";
  const hasTrigger = tail.some((part) => isInteractiveQuestionPart(part) || isInterruptedToolResultPart(part));
  if (!hasTrigger) return false;
  const onlyTriggers = tail.every((part) => (
    isCommandInvocation(part)
    || isInteractiveQuestionPart(part)
    || isInterruptedToolResultPart(part)
  ));
  if (!onlyTriggers) return false;
  const answer = turn.parts[lastAnswerIndex];
  const metadata = parseMetadataObject(answer);
  metadata.is_final_answer = true;
  answer.metadata_json = JSON.stringify(metadata);
  return true;
}
