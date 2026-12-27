/**
 * @file Subagent file discovery, internal session ID lookup, and anchor lifecycle for CodeBuddy.
 * Zero `node:*` imports.
 */
import {
  basenameOf,
  collapseWhitespace,
  compactObject,
  dirnameOf,
  joinPath,
  readFirstFileLines,
  safeListDir,
  safeStat,
} from "./message-extractors.mjs";

export const SUBAGENT_EXTERNAL_ID_SEPARATOR = ":subagent:";
export const SUBAGENT_REPORT_SUMMARY_MAX = 240;

export function isSubagentSessionPath(filePath) {
  if (!filePath) return false;
  const norm = String(filePath).replace(/\\/g, "/");
  return (
    norm.includes("/subagents/") ||
    norm.includes("/subagent/") ||
    norm.includes(".subagent.") ||
    basenameOf(dirnameOf(filePath)) === "subagents"
  );
}

export function subagentExternalId(parentExternalId, childId) {
  return `${parentExternalId}${SUBAGENT_EXTERNAL_ID_SEPARATOR}${childId}`;
}

export function summarizeReport(value, max = SUBAGENT_REPORT_SUMMARY_MAX) {
  const trimmed = String(value ?? "").trim();
  if (!trimmed) return null;
  return trimmed.length <= max ? trimmed : `${trimmed.slice(0, max).trim()}...`;
}

export function anchorText(title, summary) {
  const head = collapseWhitespace(title) || "子代理任务";
  return summary ? `[委派任务] ${head}\n[汇报结论] ${summary}` : `[委派任务] ${head}`;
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
      child_external_id: childExternalId,
      agent_role: agentRole ?? null,
      title: normalizedTitle,
      status,
      spawn_anchor: spawnAnchor ?? null,
    })),
  };
}

export function parseMetadataObject(part) {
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

export function childExternalIdForFile(subFile, parentExternalId) {
  const fromInside = typeof subFile?.sessionId === "string" ? subFile.sessionId.trim() : "";
  if (fromInside && fromInside !== parentExternalId) return fromInside;
  return subagentExternalId(parentExternalId, subFile?.id ?? basenameOf(subFile?.path ?? "", ".jsonl"));
}

export function parentExternalIdForChild(host, childPath) {
  const subagentsDir = dirnameOf(childPath);
  if (basenameOf(subagentsDir).toLowerCase() !== "subagents") return basenameOf(subagentsDir);
  const parentDir = dirnameOf(subagentsDir);
  const candidate = basenameOf(parentDir);
  const parentFile = joinPath(dirnameOf(parentDir), `${candidate}.jsonl`);
  if (candidate && safeStat(host, parentFile)?.isFile) return candidate;
  return candidate || basenameOf(dirnameOf(parentDir));
}

export function subagentPurpose({ parentExternalId, parentTurnIndex, agentRole, spawnAnchor }) {
  return JSON.stringify(compactObject({
    parent_external_id: parentExternalId ?? null,
    parent_turn_index: parentTurnIndex ?? null,
    agent_role: agentRole ?? null,
    spawn_anchor: spawnAnchor ?? null,
  }));
}

export function summarizeChildSession(turns) {
  let stepCount = 0;
  let reportSummary = null;
  for (const turn of turns ?? []) {
    for (const part of turn.parts ?? []) {
      if (part.kind === "command" || part.kind === "tool" || part.kind === "file_change") stepCount += 1;
      if (part.role === "assistant" && (part.kind === "text" || part.kind === "code") && part.text?.trim()) {
        reportSummary = part.text.trim();
      }
    }
  }
  return { stepCount, reportSummary: summarizeReport(reportSummary) };
}

export function linkChildrenToAnchors(turns, children) {
  if (!children.length) return;
  const byExternalId = new Map(children.map((child) => [child.external_id, child]));
  for (const turn of turns) {
    for (const part of turn.parts ?? []) {
      if (part.kind !== "subagent") continue;
      const meta = parseMetadataObject(part);
      const child = byExternalId.get(meta.child_external_id);
      if (!child) continue;
      const { stepCount, reportSummary } = summarizeChildSession(child.turns);
      updateSubagentAnchor(part, {
        agent_role: meta.agent_role ?? null,
        title: meta.title ?? child.title ?? null,
        status: meta.status ?? "completed",
        model: child.turns.map((entry) => entry.model).find(Boolean) ?? null,
        step_count: stepCount,
        report_summary: reportSummary ?? meta.report_summary ?? null,
      });
      const purpose = parseMetadataObject({ metadata_json: child.execution_purpose });
      child.execution_purpose = subagentPurpose({
        parentExternalId: purpose.parent_external_id,
        parentTurnIndex: turn.turn_index,
        agentRole: meta.agent_role ?? purpose.agent_role,
        spawnAnchor: meta.spawn_anchor ?? purpose.spawn_anchor,
      });
    }
  }
}

export function findSubagentsForSession(host, filePath, sessionId) {
  if (!filePath || !sessionId) return [];
  const subagentsDir = joinPath(dirnameOf(filePath), sessionId, "subagents");
  if (!safeStat(host, subagentsDir)?.isDir) return [];
  const list = [];
  for (const entry of safeListDir(host, subagentsDir)) {
    if (!entry.isFile || !entry.name.endsWith(".jsonl")) continue;
    const subPath = entry.path;
    const id = basenameOf(entry.name, ".jsonl");
    let promptSnippet = "";
    let childSessionId = null;
    const lines = readFirstFileLines(host, subPath, 8);
    if (lines[0]) {
      try {
        const first = JSON.parse(lines[0]);
        promptSnippet = first?.content?.[0]?.text || "";
      } catch {}
    }
    for (const raw of lines) {
      if (!raw?.trim()) continue;
      try {
        const value = JSON.parse(raw);
        if (typeof value?.sessionId === "string" && value.sessionId.trim()) {
          childSessionId = value.sessionId.trim();
          break;
        }
      } catch {}
    }
    list.push({ id, path: subPath, prompt: promptSnippet, sessionId: childSessionId });
  }
  return list;
}

export function readInternalSessionId(host, filePath) {
  for (const raw of readFirstFileLines(host, filePath, 8)) {
    if (!raw?.trim()) continue;
    try {
      const value = JSON.parse(raw);
      if (typeof value?.sessionId === "string" && value.sessionId.trim()) return value.sessionId.trim();
    } catch {}
  }
  return null;
}
