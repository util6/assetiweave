import { createHash } from "node:crypto";
import { contentText } from "../lib/json-text.mjs";
import { compactObject, metadata, smallMetadata, sourceExecutionId } from "../lib/protocol.mjs";
import { resolvePrompt, textPart } from "../lib/text-budget.mjs";
import {
  appendDetectedSkill,
  appendSkillParts,
  parseUserMessage,
  skillDocumentFromOutput,
  skillPathFromCommand,
} from "../domain/skills.mjs";
import { classifyPromptText, hasSubstantiveTurnOutput, promptEnvelopePart } from "../domain/protocol-runtime.mjs";
import { buildAbsorbedProtocolPart } from "../../protocol-frames/index.mjs";
import { turnHasAnswer } from "../../payload-policy.mjs";
import { codexWireFromPayload, isAgentToolNotificationText } from "./wire-signals.mjs";
import { recordTurnAbort, routeSubagentNotification } from "./turn-routing.mjs";
import { patchExecutionsFromRollout } from "./patch-executions.mjs";
import {
  commandFromPayload,
  cwdFromPayload,
  exitCodeFromPayload,
  isToolResultPayload,
  outputTextFromPayload,
  statusFromPayload,
  toolDisplayText,
  toolNameFromPayload,
} from "./payload-fields.mjs";
import {
  extractExecSandboxAction,
  extractPlanMetadata,
  formatPlanMarkdown,
  isLowSignalControlTool,
  isPlanTool,
  isToolEvent,
  parsePlanArguments,
} from "./tool-events.mjs";
import { accumulateTurnUsage, DEFAULT_USAGE_PROVIDER } from "./turn-usage.mjs";

/**
 * 【JSONL 会话日志解析核心引擎】：
 * 1. 逐行读取与解析 Codex `rollout.jsonl` 中的日志条目；
 * 2. 识别并匹配 `user` 提问、完整的 `assistant` Markdown 回复以及 `tool` / `exec` 指令执行事件；
 * 3. 解析 Skill 注入依赖、对齐异步 Tool 执行结果并提取项目工作目录 CWD；
 * 4. 组装并返回标准化 Turn 列表以及推导出的项目路径。
 *
 * @param {string} text - JSONL 日志文件的完整文本内容
 * @returns {{ turns: Array<object>, projectPath: string|null }} 解析后的 Turn 数组与项目路径
 */
export function normalizeTurns(text) {
  const turns = [];
  let current = null;
  const patchExecutions = patchExecutionsFromRollout(text);
  let projectPath = patchExecutions.projectPath;
  let pendingSkillRead = null;
  const planCallIds = new Set();
  const ambientCallIds = new Set();
  const droppedControlCallIds = new Set();
  let currentModel = null;
  let currentProvider = DEFAULT_USAGE_PROVIDER;
  let pendingWireEchoText = null;
  let currentCompleted = false;
  const pendingLeadingParts = [];
  const fsmStateOf = (turn) => (!turn ? "idle" : (turnHasAnswer(turn) ? "active_answered" : "active_unanswered"));
  for (const line of text.split(/\r?\n/)) {
    if (!line.trim()) continue;
    let parsed;
    try {
      parsed = JSON.parse(line);
    } catch {
      continue;
    }
    const payload = parsed.payload ?? parsed;
    projectPath ??= cwdFromPayload(parsed) ?? cwdFromPayload(payload);
    const role = payload.role;
    const type = payload.type;
    if (parsed.type === "turn_context" || payload.type === "turn_context") {
      const model = payload.model || parsed.model;
      if (model) {
        currentModel = String(model);
        if (current && !current.model) current.model = currentModel;
      }
    } else if (parsed.type === "session_meta" || payload.type === "session_meta") {
      const model = payload.model || parsed.model;
      if (model) currentModel = String(model);
      const provider = payload.model_provider || parsed.model_provider;
      if (provider) currentProvider = String(provider);
    }
    if (parsed.type === "event_msg") {
      const eventType = String(payload?.type ?? "");
      if (eventType === "token_count") {
        accumulateTurnUsage(current, payload.info?.last_token_usage, currentProvider);
        continue;
      }
      if (eventType === "user_message") {
        const rawMessage = typeof payload.message === "string"
          ? payload.message
          : (typeof payload.text === "string" ? payload.text : contentText(payload.content));
        const trimmed = String(rawMessage ?? "").trim();
        if (!trimmed) continue;
        // 旧 rollout：event_msg.user_message 是真实人类提问标志；若同文本当前轮已建立则不重复开轮。
        if (current && !hasSubstantiveTurnOutput(current)
          && (current.user_text === resolvePrompt(trimmed, "User prompt") || pendingWireEchoText === trimmed)) {
          pendingWireEchoText = null;
          continue;
        }
        const classification = classifyPromptText(trimmed, {}, fsmStateOf(current));
        if (classification.dropped) continue;
        if (current) turns.push(current);
        currentCompleted = false;
        const envelope = promptEnvelopePart(classification.envelope);
        const leadingParts = pendingLeadingParts.splice(0);
        current = {
          external_id: payload.id ?? `turn-${turns.length + 1}`,
          turn_index: turns.length,
          user_text: resolvePrompt(classification.prompt, "User prompt"),
          title: classification.title,
          started_at: parsed.timestamp ?? payload.timestamp ?? null,
          ended_at: null,
          model: currentModel,
          parts: [...leadingParts, ...(envelope ? [envelope] : [])],
          ...(classification.promptKind
            ? { prompt_kind: classification.promptKind, prompt_tag: classification.promptTag }
            : {}),
        };
        pendingWireEchoText = trimmed;
        continue;
      }
      if (eventType === "turn_aborted") {
        const abortText = payload.reason ?? payload.message ?? payload.content;
        recordTurnAbort({
          current,
          text: typeof abortText === "string" ? abortText : contentText(abortText),
          timestamp: parsed.timestamp ?? payload.timestamp ?? null,
        });
        continue;
      }
      if (eventType === "task_started") {
        if (current) {
          current.started_at = current.started_at ?? parsed.timestamp ?? payload.timestamp ?? null;
          currentCompleted = false;
        }
        continue;
      }
      if (eventType === "task_complete") {
        if (current) {
          current.ended_at = parsed.timestamp ?? payload.timestamp ?? current.ended_at;
          currentCompleted = true;
        }
        continue;
      }
      continue;
    }
    if (type === "turn_aborted") {
      recordTurnAbort({
        current,
        text: payload.reason ?? payload.message ?? contentText(payload.content),
        timestamp: parsed.timestamp ?? payload.timestamp ?? null,
      });
      continue;
    }
    if (type === "message" && (role === "developer" || role === "system")) {
      const rawText = contentText(payload.content);
      if (!rawText.trim()) continue;
      const wire = codexWireFromPayload(payload);
      const classification = classifyPromptText(rawText, wire, fsmStateOf(current));
      if (classification.dropped) continue;
      const part = buildAbsorbedProtocolPart({
        adapterPrefix: "codex",
        tag: classification.tag ?? (role === "developer" ? "developer" : "system"),
        plane: "harness",
        text: rawText.trim(),
        metadata: {
          role,
          source: "wire",
          ...(wire.provenanceTypes.length ? { provenance_types: wire.provenanceTypes } : {}),
        },
      });
      if (current) {
        current.parts.push(part);
        current.ended_at = parsed.timestamp ?? payload.timestamp ?? current.ended_at;
      } else {
        pendingLeadingParts.push(part);
      }
      continue;
    }
    if (type === "message" && role === "user") {
      const userText = contentText(payload.content);
      const trimmedUserText = String(userText ?? "").trim();
      const wire = codexWireFromPayload(payload);
      if (pendingWireEchoText && trimmedUserText === pendingWireEchoText
        && current && !hasSubstantiveTurnOutput(current)) {
        pendingWireEchoText = null;
        continue;
      }
      pendingWireEchoText = null;
      if (wire.protocolProvenance) {
        const classification = classifyPromptText(userText, wire, fsmStateOf(current));
        if (classification.dropped) continue;
        const part = buildAbsorbedProtocolPart({
          adapterPrefix: "codex",
          tag: classification.tag ?? "provenance-frame",
          plane: "harness",
          text: trimmedUserText,
          metadata: { role: "user", source: "wire", provenance_types: wire.provenanceTypes },
        });
        if (current) {
          current.parts.push(part);
          current.ended_at = parsed.timestamp ?? payload.timestamp ?? current.ended_at;
        } else {
          pendingLeadingParts.push(part);
        }
        continue;
      }
      const userMessage = parseUserMessage(userText);
      if (userMessage.skillOnly) {
        if (current) appendSkillParts(current, userMessage.skills);
        continue;
      }
      const effectiveSource = userMessage.text ?? "";
      const classification = effectiveSource
        ? classifyPromptText(effectiveSource, wire, fsmStateOf(current))
        : { prompt: "", promptKind: null, promptTag: null, envelope: null, title: null, tag: null, plane: "human", disposition: "StripAndOpenHumanTurn", dropped: false };
      if (classification.dropped) continue;
      if (classification.tag === "subagent_notification" || classification.plane === "subagent") {
        if (routeSubagentNotification({
          current,
          parentCompleted: currentCompleted,
          classification,
          text: effectiveSource || userText,
          timestamp: parsed.timestamp ?? payload.timestamp ?? null,
        })) continue;
      } else if (classification.tag === "turn_aborted") {
        recordTurnAbort({
          current,
          text: effectiveSource || userText,
          timestamp: parsed.timestamp ?? payload.timestamp ?? null,
        });
        continue;
      } else if (classification.tag === "task-notification" && isAgentToolNotificationText(effectiveSource || userText)) {
        if (current) {
          current.parts.push(buildAbsorbedProtocolPart({
            adapterPrefix: "codex",
            tag: "task-notification",
            plane: "agent_tool",
            text: (effectiveSource || userText).trim(),
            metadata: { route: "process_card" },
          }));
          current.ended_at = parsed.timestamp ?? payload.timestamp ?? current.ended_at;
        }
        continue;
      }
      if (current) turns.push(current);
      currentCompleted = false;
      const effectiveText = resolvePrompt(classification.prompt, "User prompt");
      const envelope = promptEnvelopePart(classification.envelope);
      const isSubagentAssociated = classification.plane === "subagent" || classification.tag === "subagent_notification";
      const leadingParts = pendingLeadingParts.splice(0);
      current = {
        external_id: payload.id ?? `turn-${turns.length + 1}`,
        turn_index: turns.length,
        user_text: effectiveText,
        title: classification.title,
        started_at: parsed.timestamp ?? payload.timestamp ?? null,
        ended_at: null,
        model: currentModel,
        parts: [...leadingParts, ...(envelope ? [envelope] : [])],
        ...(classification.promptKind
          ? { prompt_kind: classification.promptKind, prompt_tag: classification.promptTag }
          : {}),
        ...(isSubagentAssociated ? { subagent_associated: true } : {}),
      };
      appendSkillParts(current, userMessage.skills);
    } else if (current && type === "message" && role === "assistant") {
      const text = contentText(payload.content);
      if (text.trim()) {
        const answer = textPart("assistant", text);
        if (answer) current.parts.push(answer);
      }
      current.ended_at = parsed.timestamp ?? payload.timestamp ?? current.ended_at;
    } else if (current && isToolEvent(payload)) {
      const sourceId = sourceExecutionId(payload);
      const patchExecution = sourceId ? patchExecutions.records.get(sourceId) : null;
      const patchTool = String(toolNameFromPayload(payload) ?? "").toLowerCase() === "apply_patch";
      const nestedPatchTool = sourceId
        && String(toolNameFromPayload(payload) ?? "").toLowerCase() === "exec"
        && patchExecutions.nestedPatchCallIds.has(sourceId);
      const patchInvocation = patchExecution && !isToolResultPayload(payload) && (patchTool || nestedPatchTool);
      const rawCommand = patchInvocation
        ? patchExecution.files.join("\n")
        : commandFromPayload(payload);
      const sandboxAction = (!rawCommand?.trim() && !patchInvocation && !patchTool && !nestedPatchTool && !isToolResultPayload(payload))
        ? extractExecSandboxAction(payload)
        : null;
      const command = rawCommand?.trim()
        ? rawCommand
        : sandboxAction?.kind === "command"
          ? sandboxAction.command
          : null;
      const cwd = patchExecution ? projectPath : cwdFromPayload(payload);
      const text = patchExecution && isToolResultPayload(payload)
        ? patchExecution.diff
        : outputTextFromPayload(payload);
      const status = statusFromPayload(payload) ?? (patchExecution && isToolResultPayload(payload) ? patchExecution.status : null);
      const exitCode = exitCodeFromPayload(payload) ?? (patchExecution && isToolResultPayload(payload) ? patchExecution.exitCode : null);
      const isFailureResult = /^(error|failed|cancelled|canceled)$/i.test(String(status ?? ""))
        || (typeof exitCode === "number" && exitCode !== 0);
      if (isToolResultPayload(payload) && sourceId && (
        (droppedControlCallIds.has(sourceId) && !isFailureResult)
        || (ambientCallIds.has(sourceId) && !isFailureResult)
      )) {
        current.ended_at = parsed.timestamp ?? payload.timestamp ?? current.ended_at;
        continue;
      }
      const executionId = sourceId ?? (
        command?.trim() && text.trim()
          ? `inline-${createHash("sha256").update(JSON.stringify(payload)).digest("hex").slice(0, 24)}`
          : null
      );
      const readSkillPath = command ? skillPathFromCommand(command) : pendingSkillRead?.path ?? null;
      const skillDocument = skillDocumentFromOutput(text);
      const skillPath = readSkillPath ?? skillDocument?.path ?? null;
      const skillRead = Boolean(skillDocument && skillPath);
      if (command?.trim()) {
        current.parts.push({
          role: "tool",
          kind: "command",
          text: null,
          language: null,
          command,
          cwd,
          status: null,
          exit_code: null,
          source_execution_id: executionId,
          command_label: patchInvocation ? "Edit" : toolNameFromPayload(payload),
          metadata_json: metadata(
            compactObject({ type: "command", cwd }),
            compactObject({ ...smallMetadata(payload), execution_kind: patchInvocation ? "file_change" : undefined }),
          ),
        });
      }
      if (command?.trim() && skillRead) {
        appendDetectedSkill(current, skillDocument, skillPath);
        pendingSkillRead = null;
      } else if (command?.trim() && text.trim()) {
        current.parts.push({
          role: "tool",
          kind: "tool",
          text: text.trim(),
          language: null,
          command: null,
          cwd: null,
          status,
          exit_code: exitCode,
          source_execution_id: executionId,
          metadata_json: metadata(
            compactObject({ type: "result", format: "plain", status, exit_code: exitCode }),
            smallMetadata(payload),
          ),
        });
      }
      if (!command?.trim()) {
        const displayText = toolDisplayText(payload, text);
        const planCall = isPlanTool(payload) && !isToolResultPayload(payload);
        const planData = planCall ? parsePlanArguments(payload) : null;
        const planMarkdown = planCall ? formatPlanMarkdown(planData) : "";
        const planMeta = planCall && planMarkdown ? extractPlanMetadata(planData) : null;
        if (planCall && executionId) planCallIds.add(executionId);
        if (skillRead) {
          appendDetectedSkill(current, skillDocument, skillPath);
          pendingSkillRead = null;
        } else if (sandboxAction?.kind === "ambient") {
          if (sourceId) ambientCallIds.add(sourceId);
          current.parts.push({
            role: "tool",
            kind: "tool",
            text: sandboxAction.lines.join("\n"),
            language: null,
            command: null,
            cwd: null,
            status: null,
            exit_code: null,
            source_execution_id: executionId,
            content_card: {
              schema_version: 1,
              kind: "codex.ambient",
              semantic_role: "ambient",
              renderer: "compact_action",
            },
            metadata_json: metadata(
              compactObject({
                type: "ambient",
                format: "plain",
                tool_name: toolNameFromPayload(payload),
                execution_kind: sandboxAction.executionKind,
                signal: "ambient",
                source_execution_id: executionId,
              }),
              compactObject({
                ...smallMetadata(payload),
                execution_kind: sandboxAction.executionKind,
                signal: "ambient",
              }),
            ),
          });
        } else if (sandboxAction?.kind === "drop" || isLowSignalControlTool(payload)) {
          // 低信号控制/空工具调用直接丢弃，不写入数据库
          if (sourceId) droppedControlCallIds.add(sourceId);
        } else if (planCall && planMarkdown) {
          current.parts.push({
            role: "tool",
            kind: "tool",
            text: planMarkdown,
            language: null,
            command: null,
            cwd: null,
            status: "completed",
            exit_code: 0,
            source_execution_id: executionId,
            command_label: planMeta?.commandLabel ?? null,
            metadata_json: metadata(
              compactObject({
                type: "plan",
                format: "markdown",
                status: "completed",
                exit_code: 0,
                command_label: planMeta?.commandLabel,
              }),
              compactObject({
                ...smallMetadata(payload),
                execution_kind: "plan",
                plan_source: "update_plan",
                _plan_step_titles: planMeta?.stepTitles,
                _plan_done_count: planMeta?.doneCount,
                _plan_total_count: planMeta?.totalCount,
              }),
            ),
          });
        } else if (displayText) {
          const result = isToolResultPayload(payload);
          current.parts.push({
            role: "tool",
            kind: "tool",
            text: displayText,
            language: null,
            command: null,
            cwd: null,
            status: result ? status : null,
            exit_code: result ? exitCode : null,
            source_execution_id: result ? executionId : null,
            metadata_json: metadata(
              compactObject({
                type: result ? "result" : "tool",
                format: result ? "plain" : undefined,
                status: result ? status : null,
                exit_code: result ? exitCode : null,
              }),
              compactObject({
                ...smallMetadata(payload),
                execution_kind: (isPlanTool(payload) && isToolResultPayload(payload)) ? "plan" : undefined,
              }),
            ),
          });
        }
      }
      if (command?.trim() && !skillRead) {
        pendingSkillRead = readSkillPath ? { path: readSkillPath } : null;
      } else if (!command?.trim() && !skillRead && isToolResultPayload(payload)) {
        pendingSkillRead = null;
      }
      current.ended_at = parsed.timestamp ?? payload.timestamp ?? current.ended_at;
    }
  }
  if (current) turns.push(current);
  return { turns, projectPath };
}
