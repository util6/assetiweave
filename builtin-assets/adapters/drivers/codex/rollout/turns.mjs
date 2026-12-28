/**
 * @file Codex JSONL rollout event-stream parser producing Card Contract v1 `RawSession` turns.
 * Uses `host.sha256` for inline execution IDs; zero `node:*` imports.
 */
import {
  appendSkillHints,
  parseUserMessage,
  skillDocumentFromOutput,
  skillPathFromCommand,
} from "../skills.mjs";
import {
  compactObject,
  contentText,
  resolvePrompt,
  smallMetadata,
  sourceExecutionId,
  textPart,
} from "./json-text.mjs";
import { createPatchExecutionTracker } from "./patch-executions.mjs";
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
  buildAbsorbedProtocolPart,
  classifyPromptText,
  hasSubstantiveTurnOutput,
  promptEnvelopePart,
  turnHasAnswer,
} from "./protocol-runtime.mjs";
import {
  extractExecSandboxAction,
  extractPlanMetadata,
  formatPlanMarkdown,
  isLowSignalControlTool,
  isPlanTool,
  isToolEvent,
  parsePlanArguments,
} from "./tool-events.mjs";
import { recordTurnAbort, routeSubagentNotification } from "./turn-routing.mjs";
import { accumulateTurnUsage, DEFAULT_USAGE_PROVIDER } from "../usage.mjs";
import { codexWireFromPayload, isAgentToolNotificationText } from "./wire-signals.mjs";

function applyPatchRecordToParts(_callId, record, refs, projectPath) {
  if (!record || !refs) return;
  if (refs.commandPart && refs.isPatchTool) {
    refs.commandPart.command = record.files.join("\n");
    refs.commandPart.cwd = projectPath;
    refs.commandPart.command_label = "Edit";
    try {
      const meta = JSON.parse(refs.commandPart.metadata_json || "{}");
      meta.cwd = projectPath;
      meta.execution_kind = "file_change";
      refs.commandPart.metadata_json = JSON.stringify(compactObject(meta));
    } catch {}
  } else if (!refs.commandPart && refs.isPatchTool && refs.turn && record.files.length > 0) {
    const cmdPart = {
      role: "tool",
      kind: "command",
      text: null,
      language: null,
      command: record.files.join("\n"),
      cwd: projectPath,
      status: null,
      exit_code: null,
      source_execution_id: refs.executionId ?? null,
      command_label: "Edit",
      content_card: {
        schema_version: 1,
        kind: "codex.command",
        semantic_role: "command",
        renderer: "command",
      },
      metadata_json: JSON.stringify(compactObject({
        ...(refs.smallMeta ?? {}),
        cwd: projectPath,
        execution_kind: "file_change",
      })),
    };
    const resIdx = refs.resultPart ? refs.turn.parts.indexOf(refs.resultPart) : -1;
    const insertAt = resIdx >= 0 ? resIdx : Math.min(refs.insertIndex ?? refs.turn.parts.length, refs.turn.parts.length);
    refs.turn.parts.splice(insertAt, 0, cmdPart);
    refs.commandPart = cmdPart;
  }
  if (refs.resultPart) {
    refs.resultPart.kind = "file_change";
    refs.resultPart.text = record.diff.trim();
    refs.resultPart.status = refs.resultPart.status ?? record.status;
    refs.resultPart.exit_code = refs.resultPart.exit_code ?? record.exitCode;
    refs.resultPart.content_card = {
      schema_version: 1,
      kind: "codex.file-change",
      semantic_role: "file-change",
      renderer: "diff",
    };
    try {
      const meta = JSON.parse(refs.resultPart.metadata_json || "{}");
      meta.execution_kind = "file_change";
      refs.resultPart.metadata_json = JSON.stringify(compactObject(meta));
    } catch {}
  }
}

const FAST_SKIP_HEAD_RE =
  /^\{"(?:timestamp":"[^"]*",|ordinal":\d+,)*"type":"(?:(?:compacted|world_state|token_usage_record)"|event_msg","payload":\{"type":"(?:item_completed|thread_goal_updated|thread_settings_applied|agent_message_delta|agent_reasoning_delta|exec_command_output_delta|reasoning_content_delta)"|response_item","payload":\{"type":"reasoning")/;

export function createRolloutTurnParser(host) {
  const turns = [];
  let current = null;
  const patchTracker = createPatchExecutionTracker();
  const patchPartRefs = new Map();
  let projectPath = null;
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

  const pushLine = (line) => {
    if (!line || !line.trim()) return;
    if (projectPath != null && FAST_SKIP_HEAD_RE.test(line.slice(0, 220))) return;
    let parsed;
    try {
      parsed = JSON.parse(line);
    } catch {
      return;
    }
    const updatedPatchCallId = patchTracker.onParsed(parsed);
    projectPath ??= patchTracker.projectPath;
    if (updatedPatchCallId) {
      applyPatchRecordToParts(
        updatedPatchCallId,
        patchTracker.records.get(updatedPatchCallId),
        patchPartRefs.get(updatedPatchCallId),
        projectPath,
      );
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
        return;
      }
      if (eventType === "user_message") {
        const rawMessage = typeof payload.message === "string"
          ? payload.message
          : (typeof payload.text === "string" ? payload.text : contentText(payload.content));
        const trimmed = String(rawMessage ?? "").trim();
        if (!trimmed) return;
        if (current && !hasSubstantiveTurnOutput(current)
          && (current.user_text === resolvePrompt(trimmed, "User prompt") || pendingWireEchoText === trimmed)) {
          pendingWireEchoText = null;
          return;
        }
        const classification = classifyPromptText(trimmed, {}, fsmStateOf(current));
        if (classification.dropped) return;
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
          _protocol_classified: true,
          ...(classification.promptKind
            ? { prompt_kind: classification.promptKind, prompt_tag: classification.promptTag }
            : {}),
        };
        pendingWireEchoText = trimmed;
        return;
      }
      if (eventType === "turn_aborted") {
        const abortText = payload.reason ?? payload.message ?? payload.content;
        recordTurnAbort({
          current,
          text: typeof abortText === "string" ? abortText : contentText(abortText),
          timestamp: parsed.timestamp ?? payload.timestamp ?? null,
        });
        return;
      }
      if (eventType === "task_started") {
        if (current) {
          current.started_at = current.started_at ?? parsed.timestamp ?? payload.timestamp ?? null;
          currentCompleted = false;
        }
        return;
      }
      if (eventType === "task_complete") {
        if (current) {
          current.ended_at = parsed.timestamp ?? payload.timestamp ?? current.ended_at;
          currentCompleted = true;
        }
        return;
      }
      return;
    }

    if (type === "turn_aborted") {
      recordTurnAbort({
        current,
        text: payload.reason ?? payload.message ?? contentText(payload.content),
        timestamp: parsed.timestamp ?? payload.timestamp ?? null,
      });
      return;
    }

    if (type === "message" && (role === "developer" || role === "system")) {
      const rawText = contentText(payload.content);
      if (!rawText.trim()) return;
      const wire = codexWireFromPayload(payload);
      const classification = classifyPromptText(rawText, wire, fsmStateOf(current));
      if (classification.dropped) return;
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
      return;
    }

    if (type === "message" && role === "user") {
      const userText = contentText(payload.content);
      const trimmedUserText = String(userText ?? "").trim();
      const wire = codexWireFromPayload(payload);
      if (pendingWireEchoText && trimmedUserText === pendingWireEchoText
        && current && !hasSubstantiveTurnOutput(current)) {
        pendingWireEchoText = null;
        return;
      }
      pendingWireEchoText = null;
      if (wire.protocolProvenance) {
        const classification = classifyPromptText(userText, wire, fsmStateOf(current));
        if (classification.dropped) return;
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
        return;
      }
      const userMessage = parseUserMessage(userText);
      if (userMessage.skillOnly) {
        if (current) appendSkillHints(current, userMessage.skills);
        return;
      }
      const effectiveSource = userMessage.text ?? "";
      const classification = effectiveSource
        ? classifyPromptText(effectiveSource, wire, fsmStateOf(current))
        : { prompt: "", promptKind: null, promptTag: null, envelope: null, title: null, tag: null, plane: "human", disposition: "StripAndOpenHumanTurn", dropped: false };
      if (classification.dropped) return;
      if (classification.tag === "subagent_notification" || classification.plane === "subagent") {
        if (routeSubagentNotification({
          current,
          parentCompleted: currentCompleted,
          classification,
          text: effectiveSource || userText,
          timestamp: parsed.timestamp ?? payload.timestamp ?? null,
        })) return;
      } else if (classification.tag === "turn_aborted") {
        recordTurnAbort({
          current,
          text: effectiveSource || userText,
          timestamp: parsed.timestamp ?? payload.timestamp ?? null,
        });
        return;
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
        return;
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
        _protocol_classified: true,
        ...(classification.promptKind
          ? { prompt_kind: classification.promptKind, prompt_tag: classification.promptTag }
          : {}),
        ...(isSubagentAssociated ? { subagent_associated: true } : {}),
      };
      appendSkillHints(current, userMessage.skills);
    } else if (current && type === "message" && role === "assistant") {
      const text = contentText(payload.content);
      if (text.trim()) {
        const answer = textPart("assistant", text);
        if (answer) current.parts.push(answer);
      }
      current.ended_at = parsed.timestamp ?? payload.timestamp ?? current.ended_at;
    } else if (current && isToolEvent(payload)) {
      const sourceId = sourceExecutionId(payload);
      const isResult = isToolResultPayload(payload);
      const isBareOutput = isResult && (type === "function_call_output" || type === "custom_tool_call_output");
      const patchExecution = sourceId ? patchTracker.records.get(sourceId) : null;
      const patchTool = String(toolNameFromPayload(payload) ?? "").toLowerCase() === "apply_patch";
      const nestedPatchTool = sourceId
        && String(toolNameFromPayload(payload) ?? "").toLowerCase() === "exec"
        && patchTracker.nestedPatchCallIds.has(sourceId);
      const patchInvocation = patchExecution && !isResult && (patchTool || nestedPatchTool);
      const rawCommand = patchInvocation
        ? patchExecution.files.join("\n")
        : (isBareOutput ? null : commandFromPayload(payload));
      const sandboxAction = (!rawCommand?.trim() && !patchInvocation && !patchTool && !nestedPatchTool && !isResult)
        ? extractExecSandboxAction(payload)
        : null;
      const command = rawCommand?.trim()
        ? rawCommand
        : sandboxAction?.kind === "command"
          ? sandboxAction.command
          : null;
      const cwd = patchExecution ? projectPath : (isBareOutput ? null : cwdFromPayload(payload));
      const text = patchExecution && isResult
        ? patchExecution.diff
        : outputTextFromPayload(payload);
      const status = statusFromPayload(payload) ?? (patchExecution && isResult ? patchExecution.status : null);
      const exitCode = exitCodeFromPayload(payload) ?? (patchExecution && isResult ? patchExecution.exitCode : null);
      const isFailureResult = /^(error|failed|cancelled|canceled)$/i.test(String(status ?? ""))
        || (typeof exitCode === "number" && exitCode !== 0);
      if (isResult && sourceId && (
        (droppedControlCallIds.has(sourceId) && !isFailureResult)
        || (ambientCallIds.has(sourceId) && !isFailureResult)
      )) {
        current.ended_at = parsed.timestamp ?? payload.timestamp ?? current.ended_at;
        return;
      }
      const executionId = sourceId ?? (
        command?.trim() && text.trim()
          ? `inline-${host.sha256(JSON.stringify(payload)).slice(0, 24)}`
          : null
      );
      const readSkillPath = command ? skillPathFromCommand(command) : pendingSkillRead?.path ?? null;
      const skillDocument = (readSkillPath != null || (typeof text === "string" && /<skill\b/i.test(text)))
        ? skillDocumentFromOutput(text)
        : null;
      const skillPath = readSkillPath ?? skillDocument?.path ?? null;
      const skillRead = Boolean(skillDocument && skillPath);

      const isTrackedPatch = Boolean(
        sourceId && (patchTool || nestedPatchTool || patchPartRefs.has(sourceId) || patchTracker.isTrackedPatchCall(sourceId)),
      );
      const trackRef = (isCmd, partObj) => {
        if (!sourceId || !isTrackedPatch) return;
        const ref = patchPartRefs.get(sourceId) ?? {
          turn: current,
          insertIndex: current.parts.length,
          executionId,
          smallMeta: smallMetadata(payload),
          commandPart: null,
          resultPart: null,
          isPatchTool: Boolean(patchTool || nestedPatchTool),
        };
        if (isCmd) {
          ref.commandPart = partObj;
          ref.isPatchTool = true;
        } else {
          ref.resultPart = partObj;
        }
        patchPartRefs.set(sourceId, ref);
      };
      if (!isResult && !command?.trim() && sourceId && (patchTool || nestedPatchTool) && !patchExecution) {
        patchPartRefs.set(sourceId, {
          turn: current,
          insertIndex: current.parts.length,
          executionId,
          smallMeta: smallMetadata(payload),
          commandPart: null,
          resultPart: null,
          isPatchTool: true,
        });
      }

      if (command?.trim()) {
        const cmdPart = {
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
          content_card: {
            schema_version: 1,
            kind: "codex.command",
            semantic_role: "command",
            renderer: "command",
          },
          metadata_json: JSON.stringify(compactObject({
            ...smallMetadata(payload),
            cwd,
            execution_kind: patchInvocation ? "file_change" : undefined,
          })),
        };
        trackRef(true, cmdPart);
        current.parts.push(cmdPart);
      }
      if (command?.trim() && skillRead) {
        pendingSkillRead = null;
      } else if (command?.trim() && text.trim()) {
        const isDiffResult = Boolean(patchExecution && isResult);
        const resPart = {
          role: "tool",
          kind: isDiffResult ? "file_change" : "tool",
          text: text.trim(),
          language: null,
          command: null,
          cwd: null,
          status,
          exit_code: exitCode,
          source_execution_id: executionId,
          content_card: isDiffResult
            ? {
                schema_version: 1,
                kind: "codex.file-change",
                semantic_role: "file-change",
                renderer: "diff",
              }
            : {
                schema_version: 1,
                kind: "codex.result",
                semantic_role: "result",
                renderer: "terminal_output",
              },
          metadata_json: JSON.stringify(compactObject({
            ...smallMetadata(payload),
            execution_kind: isDiffResult ? "file_change" : undefined,
          })),
        };
        if (isResult) trackRef(false, resPart);
        current.parts.push(resPart);
      }
      if (!command?.trim()) {
        const displayText = toolDisplayText(payload, text);
        const planCall = isPlanTool(payload) && !isResult;
        const planData = planCall ? parsePlanArguments(payload) : null;
        const planMarkdown = planCall ? formatPlanMarkdown(planData) : "";
        const planMeta = planCall && planMarkdown ? extractPlanMetadata(planData) : null;
        if (planCall && executionId) planCallIds.add(executionId);
        if (skillRead) {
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
            metadata_json: JSON.stringify(compactObject({
              ...smallMetadata(payload),
              tool_name: toolNameFromPayload(payload),
              execution_kind: sandboxAction.executionKind,
              signal: "ambient",
              source_execution_id: executionId,
            })),
          });
        } else if (sandboxAction?.kind === "drop" || isLowSignalControlTool(payload)) {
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
            content_card: {
              schema_version: 1,
              kind: "codex.plan",
              semantic_role: "plan",
              renderer: "markdown",
            },
            metadata_json: JSON.stringify(compactObject({
              ...smallMetadata(payload),
              command_label: planMeta?.commandLabel,
              execution_kind: "plan",
              plan_source: "update_plan",
              _plan_step_titles: planMeta?.stepTitles,
              _plan_done_count: planMeta?.doneCount,
              _plan_total_count: planMeta?.totalCount,
            })),
          });
        } else if (displayText) {
          const result = isResult;
          const isDiffResult = Boolean(patchExecution && result);
          const partObj = {
            role: "tool",
            kind: isDiffResult ? "file_change" : "tool",
            text: displayText,
            language: null,
            command: null,
            cwd: null,
            status: result ? status : null,
            exit_code: result ? exitCode : null,
            source_execution_id: result ? executionId : null,
            content_card: isDiffResult
              ? {
                  schema_version: 1,
                  kind: "codex.file-change",
                  semantic_role: "file-change",
                  renderer: "diff",
                }
              : result
                ? {
                    schema_version: 1,
                    kind: "codex.result",
                    semantic_role: "result",
                    renderer: "terminal_output",
                  }
                : {
                    schema_version: 1,
                    kind: "codex.tool",
                    semantic_role: "tool",
                    renderer: "plain",
                  },
            metadata_json: JSON.stringify(compactObject({
              ...smallMetadata(payload),
              execution_kind: isDiffResult
                ? "file_change"
                : ((isPlanTool(payload) || (executionId && planCallIds.has(executionId))) && result) ? "plan" : undefined,
            })),
          };
          if (result) trackRef(false, partObj);
          current.parts.push(partObj);
        }
      }
      if (command?.trim() && !skillRead) {
        pendingSkillRead = readSkillPath ? { path: readSkillPath } : null;
      } else if (!command?.trim() && !skillRead && isResult) {
        pendingSkillRead = null;
      }
      current.ended_at = parsed.timestamp ?? payload.timestamp ?? current.ended_at;
    }
  };

  const finish = () => {
    const finalizedIds = patchTracker.finalize();
    for (const callId of finalizedIds) {
      applyPatchRecordToParts(
        callId,
        patchTracker.records.get(callId),
        patchPartRefs.get(callId),
        projectPath,
      );
    }
    if (current) turns.push(current);
    return { turns, projectPath };
  };

  return { pushLine, finish };
}

export function normalizeTurns(host, input) {
  const parser = createRolloutTurnParser(host);
  const lines = Array.isArray(input) ? input : String(input ?? "").split(/\r?\n/);
  for (const line of lines) {
    parser.pushLine(line);
  }
  return parser.finish();
}
