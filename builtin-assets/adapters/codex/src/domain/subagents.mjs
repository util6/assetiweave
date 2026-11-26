import { collapseWhitespace, compactObject } from "../lib/protocol.mjs";

/** 子代理 rollout 首条用户消息常以环境注入块开头，派发提示词必须跳过这些整块内容 */
export const SUBAGENT_INJECTION_TAGS = [
  "recommended_plugins",
  "environment_context",
  "user_instructions",
  "system_information",
  "additional_metadata",
  "turn_aborted",
];

/** 子代理缺少可读任务文本时使用的占位提示词 */
export const SUBAGENT_PLACEHOLDER_PROMPT = "Subagent execution";

/** 子代理汇报摘要上限：完整内容保留在子会话里，锚点只带结论提要 */
export const SUBAGENT_REPORT_SUMMARY_MAX = 240;

/**
 * 剥离子代理消息中的系统注入块（插件清单、环境上下文、用户指令等 XML 包裹内容），
 * 保留真实任务文本；`<USER_REQUEST>` 仅解包不丢弃。
 * @param {string} text - 原始消息文本
 * @returns {string} 剥离后的任务文本，可能为空串
 */
export function stripSubagentInjectionBlocks(text) {
  let cleaned = String(text ?? "");
  cleaned = cleaned.replace(/<user_request\b[^>]*>([\s\S]*?)<\/user_request>/gi, "$1");
  for (const tag of SUBAGENT_INJECTION_TAGS) {
    cleaned = cleaned.replace(new RegExp(`<${tag}\\b[^>]*>[\\s\\S]*?<\\/${tag}>`, "gi"), "\n");
    cleaned = cleaned.replace(new RegExp(`<${tag}\\b[^>]*/>`, "gi"), "\n");
  }
  return cleaned.replace(/[ \t]+\n/g, "\n").replace(/\n{3,}/g, "\n\n").trim();
}

/**
 * 从子代理自身逐轮记录中提取父代理派发的真实任务文本
 * @param {Array<object>} turns - 子代理 rollout 解析出的 Turn 列表
 * @returns {string|null} 首个非注入任务文本，取不到返回 null
 */
export function subagentTaskPrompt(turns) {
  for (const turn of turns ?? []) {
    const raw = typeof turn?.user_text === "string" && turn.user_text !== "User prompt" ? turn.user_text : "";
    const cleaned = stripSubagentInjectionBlocks(raw);
    if (cleaned) return cleaned;
  }
  return null;
}

/**
 * 解码 threads.source 中的子代理登记信息，兼容 `{"subagent":{"thread_spawn":{...}}}` 结构
 * @param {string|object|null} sourceText - 线程 source 列原始值
 * @returns {object|null} thread_spawn 元数据对象
 */
export function parseSubagentSpawn(sourceText) {
  if (!sourceText) return null;
  let source = sourceText;
  if (typeof source === "string") {
    try {
      source = JSON.parse(sourceText);
    } catch {
      return null;
    }
  }
  if (!source || typeof source !== "object") return null;
  const spawn = source.subagent?.thread_spawn ?? source.thread_spawn ?? source.subagent;
  return spawn && typeof spawn === "object" ? spawn : null;
}

/**
 * 解析子代理语义角色：优先取 agent_path 末段（如 `/root/guard_audit` -> `guard_audit`），
 * 其次回退到 agent_role 字段；都缺失时返回 null，绝不伪造常量角色。
 * @param {object|null} spawn - thread_spawn 元数据
 * @returns {string|null} 语义角色名
 */
export function subagentRoleFromSpawn(spawn) {
  const agentPath = typeof spawn?.agent_path === "string" ? spawn.agent_path.trim() : "";
  if (agentPath) {
    const leaf = agentPath.split("/").filter(Boolean).at(-1);
    if (leaf) return leaf;
  }
  const declared = typeof spawn?.agent_role === "string" ? spawn.agent_role.trim() : "";
  return declared || null;
}

/**
 * 提取子代理昵称，作为该 Turn 的 title
 * @param {object|null} spawn - thread_spawn 元数据
 * @returns {string|null} 昵称
 */
export function subagentNicknameFromSpawn(spawn) {
  const nickname = typeof spawn?.agent_nickname === "string" ? spawn.agent_nickname.trim() : "";
  return nickname || null;
}

export function summarizeReport(text, max = SUBAGENT_REPORT_SUMMARY_MAX) {
  const trimmed = String(text ?? "").trim();
  if (!trimmed) return null;
  if (trimmed.length <= max) return trimmed;
  return `${trimmed.slice(0, max).trim()}...`;
}

export function anchorText(title, summary) {
  const head = collapseWhitespace(title) || "子代理任务";
  return summary ? `[委派任务] ${head}\n[汇报结论] ${summary}` : `[委派任务] ${head}`;
}

export function parseMetadataObject(part) {
  try {
    const parsed = JSON.parse(part?.metadata_json ?? "{}");
    return parsed && typeof parsed === "object" && !Array.isArray(parsed) ? parsed : {};
  } catch {
    return {};
  }
}

/**
 * 构造父轮次里的轻量委派锚点 Part（ADR-0022）。
 *
 * 不复制子代理执行过程，也不设置 `content_card`：子代理深度内容全部留在
 * 独立子会话里，锚点只保存确定性 `child_external_id` 与结论摘要。
 */
export function subagentAnchorPart({ childExternalId, spawnAnchor, agentRole, title, reportSummary, model, stepCount }) {
  const normalizedTitle = collapseWhitespace(title) || null;
  const summary = summarizeReport(reportSummary);
  return {
    role: "assistant",
    kind: "subagent",
    text: anchorText(normalizedTitle, summary),
    language: null,
    command: null,
    cwd: null,
    status: "completed",
    exit_code: null,
    source_execution_id: spawnAnchor ?? null,
    metadata_json: JSON.stringify({
      child_external_id: childExternalId,
      agent_role: agentRole ?? null,
      title: normalizedTitle,
      status: "completed",
      model: model ?? null,
      step_count: stepCount ?? 0,
      report_summary: summary,
      spawn_anchor: spawnAnchor ?? null,
    }),
  };
}

/**
 * 汇总子会话的执行事实：工具步骤数、最终汇报与模型。
 * 汇报只取子代理自己的最后一条 assistant 正文，绝不拿父侧工具回执顶替。
 * @param {object[]} turns - 子会话轮次
 * @returns {{ stepCount: number, reportSummary: string|null, model: string|null }}
 */
export function summarizeChildSession(turns) {
  let stepCount = 0;
  let reportSummary = null;
  let model = null;
  for (const turn of Array.isArray(turns) ? turns : []) {
    if (!model && turn?.model) model = turn.model;
    for (const part of Array.isArray(turn?.parts) ? turn.parts : []) {
      if (part?.kind === "command" || part?.kind === "tool" || part?.kind === "file_change") stepCount += 1;
      if (part?.role === "assistant" && (part.kind === "text" || part.kind === "code") && part.text?.trim()) {
        reportSummary = part.text.trim();
      }
    }
  }
  return { stepCount, reportSummary: summarizeReport(reportSummary), model };
}

export function rowIsSubagent(row) {
  if (row?.is_subagent === 1 || row?.is_subagent === true || row?.is_subagent === "1") return true;
  if (String(row?.thread_source ?? "").trim().toLowerCase() === "subagent") return true;
  if (typeof row?.source === "string" && /"subagent"/i.test(row.source)) return true;
  return Boolean(parseSubagentSpawn(row?.source));
}

export function rowTitleOf(row, spawn) {
  const nickname = subagentNicknameFromSpawn(spawn);
  const title = row?.title == null ? "" : String(row.title).trim();
  return nickname || title || null;
}

export function subagentPurpose({ parentExternalId, parentTurnIndex, agentRole, spawnAnchor }) {
  return JSON.stringify(compactObject({
    parent_external_id: parentExternalId ?? null,
    parent_turn_index: parentTurnIndex ?? null,
    agent_role: agentRole ?? null,
    spawn_anchor: spawnAnchor ?? null,
  }));
}
