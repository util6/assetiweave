/**
 * @file Claude Code JSONL 事件流解析（轮次切分与内联子代理捕获）
 */
import { stringField } from "../lib/json.mjs";
import { sanitizeSessionShortTitle } from "../lib/text.mjs";
import {
  subagentAnchorPart,
  subagentExternalId,
  summarizeReport,
  updateSubagentAnchor,
} from "../domain/subagents.mjs";
import {
  contentItemsOfType,
  eventPayload,
  extractText,
  isUserToolResultMessage,
  projectPathFromValue,
  realUserText,
  roleOf,
  toolText,
} from "./payload-fields.mjs";
import { assistantMessageParts, toolPart, toolResultPart } from "./tool-parts.mjs";
import { accumulateTurnUsage, FALLBACK_USAGE_MODEL } from "./turn-usage.mjs";
import { classifyPromptText, promptEnvelopePart } from "../domain/prompt-classification.mjs";

/**
 * 解析一段会话事件流为交互轮次。
 *
 * 与 ADR-0022 之前的实现相比：派发子代理不再切分轮次，也不再生成
 * `continuation` 续接伪轮次；Agent/Task 工具调用处只落一个锚点 Part，
 * 主代理在子代理返回后的所有动作都留在同一个父轮次里。
 * @param {string} text - 事件流行文本
 * @param {object} [options]
 * @param {string|null} [options.parentExternalId] - 父会话 external_id（用于锚点 id）
 * @param {Map<string, object>} [options.subagentMetaByToolUseId] - toolUseId → 子代理元数据
 * @param {string[]} [options.inlineAgentIds] - 内联子代理流标识（按出现顺序）
 * @returns {{turns: object[], projectPath: string|null, sidechain: Map<string, object>}}
 */
export function parseJsonl(text, options = {}) {
  const parentExternalId = options.parentExternalId ?? null;
  const subagentMetaByToolUseId = options.subagentMetaByToolUseId ?? new Map();
  const collectSidechain = options.collectSidechain === true;
  const ignoreSidechain = options.ignoreSidechain === true;
  const turns = [];
  let current = null;
  let projectPath = null;
  let pendingSubagentCallId = null;
  let pendingInlineAnchor = null;
  const pendingAnchors = new Map();
  const sidechain = new Map();

  for (const line of String(text ?? "").split(/\r?\n/)) {
    if (!line.trim()) continue;
    let value;
    try {
      value = JSON.parse(line);
    } catch {
      continue;
    }
    const payload = eventPayload(value);
    projectPath ??= projectPathFromValue(value) ?? projectPathFromValue(payload);
    const timestamp = stringField(value, ["timestamp", "created_at", "updated_at"]);
    const role = roleOf(payload) ?? roleOf(value);
    const recordType = stringField(payload, ["type"]) ?? stringField(value, ["type"]) ?? "";
    const userText = realUserText(value, payload, role, recordType);

    // 0. 内联子代理流：缓存到独立桶，稍后产出隐藏子会话
    if (value?.isSidechain === true && collectSidechain && !ignoreSidechain) {
      const agentId = stringField(value, ["agentId", "agent_id"]) ?? "inline";
      let bucket = sidechain.get(agentId);
      if (!bucket) {
        bucket = { rows: [], anchor: null, turn: current, insertAt: current?.parts.length ?? 0 };
        sidechain.set(agentId, bucket);
      }
      if (!bucket.anchor && pendingInlineAnchor) {
        bucket.anchor = pendingInlineAnchor;
        pendingInlineAnchor = null;
        updateSubagentAnchor(bucket.anchor, {
          child_external_id: parentExternalId
            ? subagentExternalId(parentExternalId, agentId)
            : agentId,
        });
      }
      bucket.rows.push(line);
      continue;
    }
    if (value?.isSidechain === true && !ignoreSidechain) continue;

    // 1. 真实人类提问或系统触发 = 轮次边界
    if (userText) {
      if (current && (current.parts.length > 0 || current.prompt_kind === "system")) turns.push(current);
      const classification = classifyPromptText(userText);
      const envelope = promptEnvelopePart(classification.envelope);
      current = {
        external_id: stringField(payload, ["id", "uuid"]) ?? stringField(value, ["id", "uuid"]) ?? `turn-${turns.length}`,
        turn_index: turns.length,
        user_text: classification.prompt,
        title: classification.title,
        started_at: timestamp,
        ended_at: null,
        model: null,
        parts: envelope ? [envelope] : [],
        ...(classification.promptKind
          ? { prompt_kind: classification.promptKind, prompt_tag: classification.promptTag }
          : {}),
      };
      pendingSubagentCallId = null;
      pendingInlineAnchor = null;
      continue;
    }

    // 2. 派发子代理的工具结果：回填锚点，不再额外落一份结果零件
    if (current) accumulateTurnUsage(current, value);
    if (pendingSubagentCallId && isUserToolResultMessage(payload)) {
      const toolResults = contentItemsOfType(payload, "tool_result");
      const matched = toolResults.find(
        (item) => item.tool_use_id === pendingSubagentCallId || item.id === pendingSubagentCallId,
      );
      if (matched) {
        const outputText = toolText(matched)
          || (typeof matched?.content === "string" ? matched.content : "")
          || extractText(matched)
          || "";
        updateSubagentAnchor(pendingAnchors.get(pendingSubagentCallId), {
          status: "completed",
          report_summary: summarizeReport(outputText),
        });
        pendingAnchors.delete(pendingSubagentCallId);
        pendingSubagentCallId = null;
        if (current) current.ended_at = timestamp;
        continue;
      }
    }

    if (!current) continue;

    if (isUserToolResultMessage(payload)) {
      const resultParts = contentItemsOfType(payload, "tool_result").flatMap((item) => toolResultPart(item, value));
      current.parts.push(...resultParts);
      current.ended_at = timestamp;
      continue;
    }

    if (role === "assistant") {
      const agentTool = Array.isArray(payload?.content)
        ? payload.content.find((item) => item?.type === "tool_use" && (item.name === "Agent" || item.name === "Task"))
        : null;

      if (agentTool) {
        const preItems = payload.content.filter((item) => item !== agentTool);
        if (preItems.length > 0) {
          current.parts.push(...assistantMessageParts({ ...payload, content: preItems }, value));
        }
        const spawnAnchor = agentTool.id ?? null;
        const inputObj = agentTool.input || {};
        const meta = spawnAnchor ? subagentMetaByToolUseId.get(spawnAnchor) : null;
        const agentId = meta?.agentId ?? spawnAnchor ?? `subagent-${current.parts.length}`;
        const childExternalId = parentExternalId
          ? subagentExternalId(parentExternalId, agentId)
          : String(agentId);
        const title = meta?.description
          ?? inputObj.description
          ?? inputObj.subagent_type
          ?? inputObj.role
          ?? agentTool.name;
        const anchor = subagentAnchorPart({
          childExternalId,
          spawnAnchor,
          agentRole: meta?.agentType ?? inputObj.subagent_type ?? inputObj.role ?? agentTool.name,
          title,
          status: "running",
        });
        current.parts.push(anchor);
        if (spawnAnchor) {
          pendingAnchors.set(spawnAnchor, anchor);
          pendingSubagentCallId = spawnAnchor;
        }
        // 没有 meta.json 时子代理身份只能从随后的内联流里得知
        if (!meta) pendingInlineAnchor = anchor;
        current.ended_at = timestamp;
        continue;
      }

      current.parts.push(...assistantMessageParts(payload, value));
      current.ended_at = timestamp;
      if (!current.model) {
        current.model = stringField(payload?.message, ["model"]) ?? stringField(payload, ["model"]) ?? stringField(value?.message, ["model"]) ?? stringField(value, ["model"]) ?? null;
      }
      continue;
    }

    if (recordType.includes("tool") || recordType.includes("shell") || recordType === "patch") {
      current.parts.push(...toolPart(payload));
      current.ended_at = timestamp;
    }
  }
  if (current && current.parts.length > 0) turns.push(current);

  // 没有对应 Agent 工具调用的内联子代理：在它出现的位置补一个锚点，
  // 保证"派发必有锚点"这一契约在纯内联宿主数据上也成立。
  for (const [agentId, bucket] of sidechain) {
    if (bucket.anchor || !bucket.turn) continue;
    const promptText = bucket.rows
      .map((raw) => {
        try {
          const parsed = JSON.parse(raw);
          return realUserText(parsed, eventPayload(parsed), roleOf(eventPayload(parsed)) ?? roleOf(parsed), "user");
        } catch {
          return null;
        }
      })
      .find(Boolean);
    const anchor = subagentAnchorPart({
      childExternalId: parentExternalId ? subagentExternalId(parentExternalId, agentId) : agentId,
      spawnAnchor: null,
      agentRole: "Sidechain Subagent",
      title: promptText ? sanitizeSessionShortTitle(promptText) : "Sidechain Subagent",
      status: "completed",
    });
    bucket.turn.parts.splice(Math.min(bucket.insertAt, bucket.turn.parts.length), 0, anchor);
    bucket.anchor = anchor;
  }

  for (let i = 0; i < turns.length; i++) {
    turns[i].turn_index = i;
    // 只在有 token 的轮次兜底 model，保证「有 usage 就有 model」用于算费归属。
    if (turns[i].usage && !turns[i].model) turns[i].model = FALLBACK_USAGE_MODEL;
  }
  return { turns, projectPath, sidechain };
}
