import { hasConcreteDiff } from "./file-diff.mjs";
import { isAskQuestionTool } from "./plan-and-question.mjs";

export const COMMAND_EXITED_RE = /(?:(?:The\s+)?command|Process)\s+exited\s+with\s+code\s+(-?\d+)/i;

export const CODE_ACTION_FAILURE_RE = /(?:permission check failed for (?:write_file|write_to_file|edit_file|replace_file_content|multi_replace_file_content|apply_patch)|files must be written to the correct artifact directory|target content not found|tool call denied by pre-tool hook:.*(?:write_file|write_to_file|edit_file|replace_file_content|multi_replace_file_content|apply_patch))/i;

const CODE_ACTION_SUCCESS_RE = /^(?:(?:Created|Overwrote|Updated|Appended to)\s+file(?:\s+\S+.*)?\.?|The following changes were made\b)/i;
const EDIT_REPLACEMENT_RE = /^Made\s+\d+\s+replacement(?:\(s\)|s)?\s+in\s+(.+?)(?:\s+starting at line|\.)/i;
const NO_OUTPUT_COMMAND_RE = /^No output from the command\.?$/i;
const TRUNCATION_BANNER_RE = /^The tool's output was truncated due to being too long\.\s*You can find the full output in a file at [^\n]+\n*(?:Here is a preview[^\n]*:\n*)?/i;
const EDIT_TOOL_NAME_RE = /write|replace|edit|patch|delete_file|move_file/i;
const IGNORED_RESULT_RE = /^(?:Task:\s+[a-z0-9-]+|You have \d+ (?:active subagent|background task)|Message sent|Sent message|No running)/i;

export const SUPPORTED_ANTIGRAVITY_TOOLS = new Set([
  // Command
  "run_command",
  // File change (Diff)
  "write_file",
  "write_to_file",
  "edit_file",
  "replace_file_content",
  "multi_replace_file_content",
  "apply_patch",
  "delete_file",
  "move_file",
  // Ambient / Skill read & search
  "read_file",
  "view_file",
  "view_file_outline",
  "view_code_item",
  "list_dir",
  "list_directory",
  "read_dir",
  "read_url_content",
  "read_resource",
  "grep_search",
  "find_by_name",
  "find_files",
  "search_web",
  "search_docs",
  "list_resources",
  // Plan & Question
  "update_steps",
  "exit_plan_mode",
  "enter_plan_mode",
  "ask_question",
  // Subagent
  "invoke_subagent",
  "call_subagent",
]);

export function isSupportedAntigravityTool(name) {
  return SUPPORTED_ANTIGRAVITY_TOOLS.has(String(name ?? "").trim().toLowerCase());
}

export function stripTruncationBanner(value) {
  return String(value ?? "").trim().replace(TRUNCATION_BANNER_RE, "").trim();
}

export function isCodeActionFailureText(value) {
  return CODE_ACTION_FAILURE_RE.test(String(value ?? ""));
}

function callTargetPathLower(call) {
  const args = call?.args;
  if (!args || typeof args !== "object") return null;
  for (const key of ["TargetFile", "targetFile", "Path", "path", "AbsolutePath", "absolutePath", "file_path", "FilePath"]) {
    if (typeof args[key] === "string" && args[key].trim()) {
      return args[key].trim().toLowerCase();
    }
  }
  return null;
}

function findCodeActionCallIndex(pendingToolCalls, body) {
  const lowerBody = String(body ?? "").toLowerCase();
  const pathMatched = pendingToolCalls.findIndex((c) => {
    if (!EDIT_TOOL_NAME_RE.test(c.name)) return false;
    const target = callTargetPathLower(c);
    return target && (lowerBody.includes(target) || lowerBody.includes(encodeURI(target)));
  });
  if (pathMatched >= 0) return pathMatched;
  return pendingToolCalls.findIndex((c) => EDIT_TOOL_NAME_RE.test(c.name));
}

/**
 * 为工具结果步骤匹配对应的待完成 tool_call 下标：
 * 1. 优先用 call_id 精确命中；
 * 2. 先剥离外层截断提示和 Created At 信封后再做强特征匹配，杜绝截断文案中的 "find" 误抢；
 * 3. 对未知 MCP / 调度类工具结果优先落到队列中首个被忽略调用以便安静丢弃。
 */
export function findMatchingToolCallIndex(pendingToolCalls, step, stripEnvelopeFn) {
  if (!Array.isArray(pendingToolCalls) || pendingToolCalls.length === 0) return -1;

  const callId = step?.call_id ?? step?.callId ?? null;
  if (typeof callId === "string" && callId.trim()) {
    const exactIndex = pendingToolCalls.findIndex((c) => c.executionId === callId.trim());
    if (exactIndex >= 0) return exactIndex;
  }
  const explicitTool = String(step?.tool_name ?? "").trim().toLowerCase();
  if (explicitTool) {
    const namedIndex = pendingToolCalls.findIndex((c) => String(c.name ?? "").toLowerCase() === explicitTool);
    if (namedIndex >= 0) return namedIndex;
  }

  const type = step?.type ?? "";
  const rawContent = String(step?.content ?? "");
  const stripped = type === "GENERIC"
    ? stripEnvelopeFn(stripTruncationBanner(stripEnvelopeFn(rawContent)))
    : stripEnvelopeFn(rawContent);

  let matchedIndex = -1;
  if (
    type === "VIEW_FILE"
    || (type === "GENERIC" && /^(?:File Path:\s*`|Showing lines\s+\d+)/i.test(stripped))
  ) {
    matchedIndex = pendingToolCalls.findIndex((c) => /view_file|read_file|read_url/i.test(c.name));
  } else if (
    type === "RUN_COMMAND"
    || (type === "GENERIC" && (COMMAND_EXITED_RE.test(stripped) || NO_OUTPUT_COMMAND_RE.test(stripped)))
  ) {
    matchedIndex = pendingToolCalls.findIndex((c) => c.name === "run_command");
  } else if (type === "GENERIC" && /^A\d+:/m.test(stripped)) {
    matchedIndex = pendingToolCalls.findIndex((c) => isAskQuestionTool(c.name));
  } else if (type === "GENERIC" && /^(?:ok|done|success|steps updated\.?)$/i.test(stripped)) {
    matchedIndex = pendingToolCalls.findIndex((c) => c.name === "update_steps");
  } else if (type === "GENERIC" && /^Plan mode is (?:on|off)\.?$/i.test(stripped)) {
    matchedIndex = pendingToolCalls.findIndex((c) => c.name === "exit_plan_mode" || c.name === "enter_plan_mode");
  } else if (
    type === "CODE_ACTION"
    || CODE_ACTION_SUCCESS_RE.test(stripped)
    || EDIT_REPLACEMENT_RE.test(stripped)
    || CODE_ACTION_FAILURE_RE.test(stripped)
    || hasConcreteDiff(stripped)
  ) {
    matchedIndex = findCodeActionCallIndex(pendingToolCalls, stripped);
  } else if (type === "GREP_SEARCH") {
    matchedIndex = pendingToolCalls.findIndex((c) => /grep|search|find/i.test(c.name));
  } else if (type === "LIST_DIRECTORY") {
    matchedIndex = pendingToolCalls.findIndex((c) => /list_dir|list_directory/i.test(c.name));
  } else if (
    type === "GENERIC"
    && (stripped.startsWith("{") || stripped.startsWith("[") || IGNORED_RESULT_RE.test(stripped))
  ) {
    matchedIndex = pendingToolCalls.findIndex((c) => c.ignored === true);
  }

  if (matchedIndex < 0) {
    matchedIndex = 0;
  }
  return matchedIndex;
}
