/**
 * @file Codex subagent metadata extraction and lightweight anchor part builder (ADR-0022).
 */
import { collapseWhitespace, compactObject } from "./rollout/json-text.mjs";

export const SUBAGENT_INJECTION_TAGS = [
  "recommended_plugins",
  "environment_context",
  "user_instructions",
  "system_information",
  "additional_metadata",
  "turn_aborted",
];

export const SUBAGENT_PLACEHOLDER_PROMPT = "Subagent execution";
export const SUBAGENT_REPORT_SUMMARY_MAX = 240;

export function stripSubagentInjectionBlocks(text) {
  let cleaned = String(text ?? "");
  cleaned = cleaned.replace(/<user_request\b[^>]*>([\s\S]*?)<\/user_request>/gi, "$1");
  for (const tag of SUBAGENT_INJECTION_TAGS) {
    cleaned = cleaned.replace(new RegExp(`<${tag}\\b[^>]*>[\\s\\S]*?<\\/${tag}>`, "gi"), "\n");
    cleaned = cleaned.replace(new RegExp(`<${tag}\\b[^>]*/>`, "gi"), "\n");
  }
  return cleaned.replace(/[ \t]+\n/g, "\n").replace(/\n{3,}/g, "\n\n").trim();
}

export function subagentTaskPrompt(turns) {
  for (const turn of turns ?? []) {
    if (turn?.prompt_kind === "system") continue;
    const raw = typeof turn?.user_text === "string" && turn.user_text !== "User prompt" ? turn.user_text : "";
    const cleaned = stripSubagentInjectionBlocks(raw);
    if (cleaned) return cleaned;
  }
  return null;
}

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

export function subagentRoleFromSpawn(spawn) {
  const agentPath = typeof spawn?.agent_path === "string" ? spawn.agent_path.trim() : "";
  if (agentPath) {
    const leaf = agentPath.split("/").filter(Boolean).at(-1);
    if (leaf) return leaf;
  }
  const declared = typeof spawn?.agent_role === "string" ? spawn.agent_role.trim() : "";
  return declared || null;
}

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
