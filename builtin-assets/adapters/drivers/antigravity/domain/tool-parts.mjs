/**
 * @file Antigravity tool call & result part builders (zero node:* imports).
 */
import { compactObject, firstString, metadata } from "../lib/helpers.mjs";
import { hasConcreteDiff, materializeFileChangeText } from "./file-diff.mjs";
import {
  formatAskQuestionPart,
  formatEnterPlanModePart,
  formatExitPlanModePart,
  formatUpdateStepsPart,
  stripEnvelopeText,
} from "./plan-and-question.mjs";
import {
  formatAmbientToolLine,
  skillContentFromViewFile,
  viewFilePath,
} from "./tool-formatting.mjs";
import {
  COMMAND_EXITED_RE,
  isSupportedAntigravityTool,
  stripTruncationBanner,
} from "./tool-matching.mjs";

const EDIT_LARGE_ARG_KEYS = new Set([
  "content",
  "codecontent",
  "target",
  "replacement",
  "targetcontent",
  "replacementcontent",
]);
const MAX_EDIT_ARG_PREVIEW_CHARS = 400;

function stripAnsiBasic(value) {
  return String(value ?? "")
    .replace(/\r\n/g, "\n")
    .replace(/\u001B\][^\u0007]*(?:\u0007|\u001B\\)/g, "")
    .replace(/\u001B\[[0-?]*[ -/]*[@-~]/g, "")
    .replace(/[\u0000\u0008\u000B\u000C\u000E-\u001F\u007F]/g, "")
    .trim();
}

export function toolCallExecutionId(call, turnId, toolIndex) {
  for (const key of ["id", "call_id", "callId", "execution_id", "executionId"]) {
    const value = call?.[key];
    if (typeof value === "string" && value.trim()) return value.trim();
  }
  const toolName = call?.name === "run_command" ? "run-command" : (call?.name || "tool");
  return `${turnId}:${toolName}:${toolIndex}`;
}

export function toolCallParts(toolCalls, turnId) {
  if (!Array.isArray(toolCalls)) return [];
  const parts = [];
  let toolIndex = 0;
  for (const call of toolCalls) {
    const toolName = call?.name;
    if (!toolName || !isSupportedAntigravityTool(toolName)) continue;
    toolIndex += 1;
    const executionId = call.execution_id ?? toolCallExecutionId(call, turnId, toolIndex);
    const args = call?.args;
    const argsObj = args && typeof args === "object" ? args : null;

    if (toolName === "run_command") {
      const rawCmd = argsObj?.CommandLine;
      const command = typeof rawCmd === "string" ? rawCmd.replace(/^"|"$/g, "") : null;
      const rawCwd = argsObj?.Cwd;
      const cwd = typeof rawCwd === "string" ? rawCwd.replace(/^"|"$/g, "") : null;
      const rawSummary = typeof argsObj?.toolSummary === "string" ? argsObj.toolSummary.replace(/^"|"$/g, "").trim() : null;
      const rawAction = typeof argsObj?.toolAction === "string" ? argsObj.toolAction.replace(/^"|"$/g, "").trim() : null;
      const commandLabel = rawSummary || rawAction || null;
      if (command?.trim()) {
        parts.push({
          role: "tool",
          kind: "command",
          text: null,
          language: null,
          command: command.trim(),
          cwd,
          status: null,
          exit_code: null,
          source_execution_id: executionId,
          command_label: commandLabel,
          metadata_json: metadata(
            compactObject({ type: "command", cwd, source_execution_id: executionId, tool_name: toolName, command_label: commandLabel }),
            { name: toolName, tool_name: toolName, tool_input: argsObj, command_label: commandLabel },
          ),
        });
      }
      continue;
    }

    if (toolName === "invoke_subagent" || toolName === "call_subagent") {
      continue;
    }
    if (toolName === "update_steps") {
      parts.push(formatUpdateStepsPart(call, executionId));
      continue;
    }
    if (toolName === "exit_plan_mode") {
      parts.push(formatExitPlanModePart(call, executionId));
      continue;
    }
    if (toolName === "enter_plan_mode") {
      parts.push(formatEnterPlanModePart(call, executionId));
      continue;
    }
    if (toolName === "ask_question") {
      parts.push(formatAskQuestionPart(call, executionId));
      continue;
    }

    const summary = typeof argsObj?.toolSummary === "string"
      ? argsObj.toolSummary.replace(/^"|"$/g, "").trim()
      : null;
    const action = typeof argsObj?.toolAction === "string"
      ? argsObj.toolAction.replace(/^"|"$/g, "").trim()
      : null;
    const toolLabel = summary || action || null;
    const displayName = toolLabel || toolName;

    const isRead = /^(view_file|read_file|view_file_outline|view_code_item|read_url_content|list_dir|list_directory|read_dir|read_resource|list_resources)$/i.test(toolName);
    const isSearch = /^(grep_search|search_web|search_docs|find_by_name|find_files)$/i.test(toolName);
    const executionKind = isRead ? "read" : isSearch ? "search" : null;
    const isSkillFileCall = argsObj?.IsSkillFile === true
      || String(argsObj?.IsSkillFile ?? "").toLowerCase() === "true"
      || argsObj?.isSkillFile === true;

    let targetLocation = argsObj?.AbsolutePath
      ?? argsObj?.TargetFile
      ?? argsObj?.Path
      ?? argsObj?.path
      ?? argsObj?.DirectoryPath
      ?? argsObj?.SearchPath
      ?? argsObj?.SearchDirectory
      ?? argsObj?.Url
      ?? argsObj?.url
      ?? argsObj?.Uri
      ?? argsObj?.uri
      ?? null;
    if (typeof targetLocation === "string") {
      targetLocation = targetLocation.replace(/^"|"$/g, "");
    }

    const explicitStart = Number(argsObj?.StartLine ?? argsObj?.startLine ?? argsObj?.start_line);
    const isContinuationRead = Number.isInteger(explicitStart) && explicitStart > 1;
    const isSkillTarget = !isContinuationRead && (
      isSkillFileCall
      || /(?:^|[\\/])skill\.md$/i.test(String(targetLocation || argsObj?.AbsolutePath || argsObj?.TargetFile || argsObj?.Path || argsObj?.path || argsObj?.SearchPath || ""))
    );
    if (!isSkillTarget && executionKind) {
      const ambientLine = formatAmbientToolLine(toolName, argsObj, targetLocation);
      parts.push({
        role: "tool",
        kind: "tool",
        text: ambientLine,
        language: null,
        command: null,
        cwd: null,
        status: null,
        exit_code: null,
        source_execution_id: executionId,
        command_label: null,
        content_card: {
          schema_version: 1,
          kind: "antigravity.ambient",
          semantic_role: "ambient",
          renderer: "compact_action",
        },
        metadata_json: metadata(
          compactObject({
            type: "ambient",
            format: "plain",
            tool_name: toolName,
            execution_kind: executionKind,
            signal: "ambient",
            file_path: targetLocation,
            source_execution_id: executionId,
          }),
          {
            name: toolName,
            tool_name: toolName,
            execution_kind: executionKind,
            signal: "ambient",
          },
        ),
      });
      continue;
    }

    const argEntries = argsObj
      ? Object.entries(argsObj)
          .filter(([k]) => !["toolAction", "toolSummary"].includes(k))
          .map(([k, v]) => {
            if (typeof v === "string") {
              const cleaned = v.replace(/^"|"$/g, "");
              if (EDIT_LARGE_ARG_KEYS.has(k.toLowerCase()) && cleaned.length > MAX_EDIT_ARG_PREVIEW_CHARS) {
                return `${k}: ${cleaned.slice(0, MAX_EDIT_ARG_PREVIEW_CHARS).trimEnd()}... [truncated ${cleaned.length} chars]`;
              }
              return `${k}: ${cleaned}`;
            }
            if (v != null && typeof v === "object") {
              try {
                return `${k}: ${JSON.stringify(v)}`;
              } catch {
                return `${k}: ${String(v)}`;
              }
            }
            return `${k}: ${v}`;
          })
      : [];
    const text = argEntries.length
      ? `Tool: ${displayName}\n\n${argEntries.join("\n")}`
      : `Tool: ${displayName}`;

    parts.push({
      role: "tool",
      kind: "tool",
      text,
      language: null,
      command: null,
      cwd: null,
      status: null,
      exit_code: null,
      source_execution_id: executionId,
      command_label: toolLabel,
      metadata_json: metadata(
        compactObject({
          type: "tool",
          format: "plain",
          tool_name: toolName,
          execution_kind: executionKind,
          signal: executionKind ? "ambient" : undefined,
          file_path: targetLocation,
          source_execution_id: executionId,
          command_label: toolLabel,
        }),
        {
          name: toolName,
          tool_name: toolName,
          tool_input: argsObj,
          execution_kind: executionKind,
          signal: executionKind ? "ambient" : undefined,
          command_label: toolLabel,
        },
      ),
    });
  }
  return parts;
}

export function toolResultPart(step, fileOperation = null, sourceExecutionId = null, matchedCall = null) {
  const type = step.type ?? "";
  const content = String(step.content ?? "").trim();
  const errorContent = typeof step.error === "string" ? step.error.trim() : "";
  if (!content && !errorContent) return [];
  const toolName = String(matchedCall?.name ?? "").toLowerCase();

  const skillContent = skillContentFromViewFile(step, content, matchedCall);
  if (skillContent) {
    return [{
      role: "tool",
      kind: "metadata",
      text: skillContent.body,
      language: null,
      command: null,
      cwd: null,
      status: "success",
      exit_code: 0,
      source_execution_id: sourceExecutionId,
      content_card: {
        schema_version: 1,
        kind: "antigravity.skill-content",
        semantic_role: "skill",
        renderer: "markdown",
      },
      metadata_json: metadata(
        compactObject({ type: "skill-content", format: "markdown", status: "success" }),
        { source_type: type, skill_path: skillContent.path, detected_from_view_file: true },
      ),
    }];
  }

  const resultBodyForRunCheck = stripTruncationBanner(content);
  const isRunCommand = type === "RUN_COMMAND"
    || toolName === "run_command"
    || (!toolName && type === "GENERIC" && COMMAND_EXITED_RE.test(resultBodyForRunCheck));

  if (isRunCommand) {
    let exitCode = null;
    const exitMatch = resultBodyForRunCheck.match(COMMAND_EXITED_RE);
    if (exitMatch) {
      exitCode = parseInt(exitMatch[1], 10);
    }
    const derivedStatus = exitCode !== null
      ? (exitCode === 0 ? "success" : "failed")
      : (step.status === "ERROR" ? "error" : "success");

    const cleanText = stripAnsiBasic(stripEnvelopeText(resultBodyForRunCheck));
    if (derivedStatus === "success" && !cleanText.trim()) {
      return [];
    }

    return [{
      role: "tool",
      kind: "tool",
      text: cleanText || content || errorContent,
      language: null,
      command: null,
      cwd: null,
      status: derivedStatus,
      exit_code: exitCode,
      source_execution_id: sourceExecutionId,
      content_card: {
        schema_version: 1,
        kind: "antigravity.result",
        semantic_role: "result",
        renderer: "terminal_output",
      },
      metadata_json: metadata(
        compactObject({
          type: "result",
          format: "plain",
          status: derivedStatus,
          exit_code: exitCode,
          source_execution_id: sourceExecutionId,
        }),
        { source_type: type, tool_name: "run_command" },
      ),
    }];
  }

  if (type === "ERROR_MESSAGE" || step.status === "ERROR") {
    const errorText = step.error ?? content;
    return [{
      role: "tool",
      kind: "tool",
      text: String(errorText).trim(),
      language: null,
      command: null,
      cwd: null,
      status: "error",
      exit_code: 1,
      source_execution_id: sourceExecutionId,
      metadata_json: metadata(
        compactObject({ type: "result", format: "plain", status: "error", exit_code: 1, source_execution_id: sourceExecutionId }),
        { source_type: type, tool_name: toolName || undefined },
      ),
    }];
  }

  const isCodeAction = type === "CODE_ACTION"
    || ["write_to_file", "write_file", "replace_file_content", "edit_file", "apply_patch"].includes(toolName)
    || (matchedCall && /write|replace|edit|patch/i.test(matchedCall.name));

  if (isCodeAction) {
    const diffText = materializeFileChangeText(content, fileOperation);
    if (hasConcreteDiff(diffText)) {
      return [{
        role: "tool",
        kind: "file_change",
        text: diffText,
        language: null,
        command: null,
        cwd: null,
        status: "success",
        exit_code: 0,
        source_execution_id: sourceExecutionId,
        content_card: {
          schema_version: 1,
          kind: "antigravity.file-change",
          semantic_role: "file-change",
          renderer: "diff",
        },
        metadata_json: metadata(
          compactObject({
            type: "result",
            format: "plain",
            status: "success",
            execution_kind: "file_change",
            source_execution_id: sourceExecutionId,
          }),
          { source_type: type, tool_name: toolName || "code_action" },
        ),
      }];
    }
  }

  const isViewFile = type === "VIEW_FILE"
    || ["view_file", "read_file", "read_url_content"].includes(toolName);

  if (isViewFile) {
    const filePath = viewFilePath(content) || firstString(matchedCall?.args?.AbsolutePath, matchedCall?.args?.TargetFile, matchedCall?.args?.Path, matchedCall?.args?.path, matchedCall?.args?.Url);
    return [{
      role: "tool",
      kind: "tool",
      text: content,
      language: null,
      command: null,
      cwd: null,
      status: "success",
      exit_code: 0,
      source_execution_id: sourceExecutionId,
      content_card: {
        schema_version: 1,
        kind: "antigravity.result",
        semantic_role: "result",
        renderer: "terminal_output",
      },
      metadata_json: metadata(
        compactObject({
          type: "result",
          format: "plain",
          status: "success",
          execution_kind: "read",
          signal: "ambient",
          file_path: filePath,
          source_execution_id: sourceExecutionId,
        }),
        { source_type: type, tool_name: toolName || "view_file", file_path: filePath, signal: "ambient", execution_kind: "read" },
      ),
    }];
  }

  const isSearch = type === "GREP_SEARCH"
    || ["grep_search", "search_web", "search_docs", "find_files"].includes(toolName);

  if (isSearch) {
    return [{
      role: "tool",
      kind: "tool",
      text: content,
      language: null,
      command: null,
      cwd: null,
      status: "success",
      exit_code: 0,
      source_execution_id: sourceExecutionId,
      content_card: {
        schema_version: 1,
        kind: "antigravity.result",
        semantic_role: "result",
        renderer: "terminal_output",
      },
      metadata_json: metadata(
        compactObject({
          type: "result",
          format: "plain",
          status: "success",
          execution_kind: "search",
          signal: "ambient",
          source_execution_id: sourceExecutionId,
        }),
        { source_type: type, tool_name: toolName || "search", signal: "ambient", execution_kind: "search" },
      ),
    }];
  }

  const status = step.status === "DONE" ? "success" : (step.status === "ERROR" ? "error" : "success");
  return [{
    role: "tool",
    kind: "tool",
    text: content,
    language: null,
    command: null,
    cwd: null,
    status,
    exit_code: null,
    source_execution_id: sourceExecutionId,
    metadata_json: metadata(
      compactObject({ type: "result", format: "plain", status, source_execution_id: sourceExecutionId }),
      { source_type: type, tool_name: toolName || undefined },
    ),
  }];
}
