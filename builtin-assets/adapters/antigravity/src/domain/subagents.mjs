import { existsSync, readFileSync, readdirSync } from "node:fs";
import path from "node:path";
import { collapseWhitespace, compactObject, firstNonEmptyString } from "../lib/protocol.mjs";
import { isUuidDir } from "../lib/paths.mjs";
import { extractUserRequestText } from "../raw/transcript-parser.mjs";

export const SUBAGENT_REGISTRY_DIR = path.join(".system_generated", "subagents");
export const SUBAGENT_PROMPT_FALLBACK = "Subagent execution";
const SUBAGENT_REPORT_SUMMARY_MAX = 240;
const INJECTED_PROMPT_BLOCK =
  /^\s*<(?:SYSTEM_MESSAGE|system_message|system_information|environment_context|user_instructions|additional_metadata|context|plugins?|plugin_list|plugin_inventory|available_plugins|rules|repository_context|INSTRUCTIONS)\b/i;

export function isSubagentCall(call) {
  return call?.name === "invoke_subagent" || call?.name === "call_subagent";
}

export function subagentItemsFromCall(call) {
  let argsObj = call?.args;
  if (typeof argsObj === "string") {
    try {
      argsObj = JSON.parse(argsObj);
    } catch {
      argsObj = null;
    }
  }
  const argsObject = argsObj && typeof argsObj === "object" ? argsObj : {};
  const rawItems = Array.isArray(argsObject.Subagents) && argsObject.Subagents.length > 0
    ? argsObject.Subagents
    : (argsObject.Prompt || argsObject.prompt || argsObject.task || argsObject.Role || argsObject.role ? [argsObject] : []);
  const items = [];
  for (const raw of rawItems) {
    if (!raw || typeof raw !== "object") continue;
    items.push({
      role: firstNonEmptyString(raw.Role, raw.role, argsObject.Role, argsObject.role),
      typeName: firstNonEmptyString(raw.TypeName, raw.typeName, argsObject.TypeName, argsObject.typeName),
      prompt: firstNonEmptyString(raw.Prompt, raw.prompt, raw.task, argsObject.Prompt, argsObject.prompt, argsObject.task),
      model: firstNonEmptyString(raw.Model, raw.model),
    });
  }
  return items;
}

export function summarizeReport(text, max = SUBAGENT_REPORT_SUMMARY_MAX) {
  const trimmed = String(text ?? "").trim();
  if (!trimmed) return null;
  if (trimmed.length <= max) return trimmed;
  return `${trimmed.slice(0, max).trim()}...`;
}

function anchorText(title, summary) {
  const head = collapseWhitespace(title) || "子代理任务";
  return summary ? `[委派任务] ${head}\n[汇报结论] ${summary}` : `[委派任务] ${head}`;
}

function parseMetadataObject(part) {
  try {
    const parsed = JSON.parse(part?.metadata_json ?? "{}");
    return parsed && typeof parsed === "object" && !Array.isArray(parsed) ? parsed : {};
  } catch {
    return {};
  }
}

export function updateSubagentAnchor(part, patch) {
  if (!part) return;
  const metadata = { ...parseMetadataObject(part), ...patch };
  for (const key of Object.keys(metadata)) {
    if (metadata[key] === null || metadata[key] === undefined) delete metadata[key];
  }
  part.metadata_json = JSON.stringify(metadata);
  part.text = anchorText(metadata.title, metadata.report_summary);
  if (metadata.status) part.status = metadata.status;
}

export function subagentAnchorPart({ childExternalId, spawnAnchor, agentRole, title, status = "running" }) {
  const normalizedTitle = collapseWhitespace(title) || null;
  return {
    role: "assistant",
    kind: "subagent",
    text: anchorText(normalizedTitle, null),
    language: null,
    command: null,
    cwd: null,
    status,
    exit_code: null,
    source_execution_id: spawnAnchor ?? null,
    metadata_json: JSON.stringify(compactObject({
      child_external_id: childExternalId ?? null,
      agent_role: agentRole ?? null,
      title: normalizedTitle,
      status,
      spawn_anchor: spawnAnchor ?? null,
    })),
  };
}

export function subagentStatusFromRegistryState(state) {
  const normalized = String(state ?? "").toUpperCase();
  if (!normalized) return "completed";
  if (/ALIVE|RUNNING|ACTIVE|PENDING|IN_PROGRESS/.test(normalized)) return "running";
  return "completed";
}

export function readSubagentRegistry(conversationDir) {
  if (!conversationDir) return [];
  const registryDir = path.join(conversationDir, SUBAGENT_REGISTRY_DIR);
  if (!existsSync(registryDir)) return [];
  let names = [];
  try {
    names = readdirSync(registryDir).filter((name) => name.endsWith(".json")).sort();
  } catch {
    return [];
  }
  const entries = [];
  for (const name of names) {
    let raw = null;
    try {
      raw = JSON.parse(readFileSync(path.join(registryDir, name), "utf8"));
    } catch {
      continue;
    }
    const conversationId = firstNonEmptyString(raw?.conversationId);
    if (!conversationId) continue;
    const descriptor = raw?.subagentDescriptor && typeof raw.subagentDescriptor === "object"
      ? raw.subagentDescriptor
      : {};
    entries.push({
      conversationId,
      role: firstNonEmptyString(descriptor.role),
      typeName: firstNonEmptyString(descriptor.typeName),
      state: firstNonEmptyString(raw?.state),
      spawnStepIndex: Number.isInteger(raw?.spawnStepIndex) ? raw.spawnStepIndex : null,
    });
  }
  entries.sort(
    (a, b) =>
      (a.spawnStepIndex ?? Number.MAX_SAFE_INTEGER) - (b.spawnStepIndex ?? Number.MAX_SAFE_INTEGER)
      || a.conversationId.localeCompare(b.conversationId),
  );
  return entries;
}

export function isInjectedPromptText(text) {
  const trimmed = String(text ?? "").trim();
  if (!trimmed) return true;
  return INJECTED_PROMPT_BLOCK.test(trimmed);
}

export function firstRealUserInputFromSteps(steps) {
  for (const step of steps) {
    if (!step || step.type !== "USER_INPUT" || step.source !== "USER_EXPLICIT") continue;
    const text = extractUserRequestText(step.content);
    if (!text || isInjectedPromptText(text)) continue;
    return text;
  }
  return null;
}

export function resolveTurnForStep(stepIndex, stepIndexTurns, turns) {
  if (!Number.isInteger(stepIndex)) return turns.at(-1) ?? null;
  const exact = stepIndexTurns.get(stepIndex);
  if (exact) return exact;
  let bestIndex = -Infinity;
  let bestTurn = null;
  for (const [index, turn] of stepIndexTurns) {
    if (index <= stepIndex && index > bestIndex) {
      bestIndex = index;
      bestTurn = turn;
    }
  }
  return bestTurn ?? turns.at(-1) ?? null;
}

export function summarizeChildSession(turns) {
  let stepCount = 0;
  let reportSummary = null;
  let model = null;
  for (const turn of turns) {
    model ??= turn?.model ?? null;
    for (const part of turn?.parts ?? []) {
      if (part.kind === "command" || part.kind === "tool" || part.kind === "file_change") stepCount += 1;
      if (part.role === "assistant" && (part.kind === "text" || part.kind === "code") && part.text?.trim()) {
        reportSummary = part.text.trim();
      }
    }
  }
  return { stepCount, model, reportSummary: summarizeReport(reportSummary) };
}

const subagentRegistryIndexCache = new Map();

export function subagentRegistryIndex(brainDir) {
  const key = path.resolve(brainDir);
  const cached = subagentRegistryIndexCache.get(key);
  if (cached) return cached;
  const index = new Map();
  try {
    for (const entry of readdirSync(brainDir, { withFileTypes: true })) {
      if (!entry.isDirectory() || !isUuidDir(entry.name)) continue;
      for (const registered of readSubagentRegistry(path.join(brainDir, entry.name))) {
        if (index.has(registered.conversationId)) continue;
        index.set(registered.conversationId, { parentId: entry.name, entry: registered });
      }
    }
  } catch {}
  subagentRegistryIndexCache.set(key, index);
  return index;
}

export function subagentLinkFor(conversationDir) {
  if (!conversationDir) return null;
  return subagentRegistryIndex(path.dirname(conversationDir)).get(path.basename(conversationDir)) ?? null;
}
