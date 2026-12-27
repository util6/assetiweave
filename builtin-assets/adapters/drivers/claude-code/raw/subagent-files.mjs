/**
 * @file Subagent file discovery, meta indexing, and anchor lifecycle for Claude Code.
 */
import {
  basenameOf,
  collapseWhitespace,
  compactObject,
  dirnameOf,
  joinPath,
  safeListDir,
  safeStat,
  stringField,
} from "./payload-fields.mjs";

export const SUBAGENT_EXTERNAL_ID_SEPARATOR = ":subagent:";
export const SUBAGENT_INLINE_LOCATOR_MARKER = "#subagent:";
export const SUBAGENT_REPORT_SUMMARY_MAX = 240;

export function subagentExternalId(parentExternalId, agentId) {
  return `${parentExternalId}${SUBAGENT_EXTERNAL_ID_SEPARATOR}${agentId}`;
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

export function subagentAnchorPart({ childExternalId, spawnAnchor, agentRole, title, status }) {
  const normalizedTitle = collapseWhitespace(title) || null;
  return {
    role: "assistant",
    kind: "subagent",
    text: anchorText(normalizedTitle, null),
    language: null,
    command: null,
    cwd: null,
    status: status ?? "running",
    exit_code: null,
    source_execution_id: spawnAnchor ?? null,
    metadata_json: JSON.stringify(compactObject({
      child_external_id: childExternalId,
      agent_role: agentRole ?? null,
      title: normalizedTitle,
      status: status ?? "running",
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

export function discoverSubagentFiles(host, parentFilePath) {
  if (!parentFilePath) return [];
  const sessionId = basenameOf(parentFilePath, ".jsonl");
  const dir = dirnameOf(parentFilePath);
  const candidates = [
    joinPath(dir, sessionId, "subagents"),
    joinPath(dir, "subagents"),
  ];
  const files = new Set();
  for (const subagentsDir of candidates) {
    const st = safeStat(host, subagentsDir);
    if (!st || !st.isDir) continue;
    for (const entry of safeListDir(host, subagentsDir)) {
      if (entry.isFile && entry.name.endsWith(".jsonl")) {
        files.add(entry.path);
      }
    }
  }
  return [...files];
}

export function agentIdFromFilePath(agentFile) {
  const stem = basenameOf(agentFile, ".jsonl");
  return stem.startsWith("agent-") ? stem.slice("agent-".length) : stem;
}

export function readSubagentMeta(host, agentFile) {
  const metaPath = agentFile.replace(/\.jsonl$/, ".meta.json");
  if (!safeStat(host, metaPath)?.isFile) return null;
  try {
    return JSON.parse(host.fs.readText(metaPath));
  } catch {
    return null;
  }
}

export function subagentMetaIndex(host, agentFiles) {
  const map = new Map();
  for (const file of agentFiles) {
    const meta = readSubagentMeta(host, file);
    if (meta?.toolUseId) {
      map.set(meta.toolUseId, { ...meta, agentId: agentIdFromFilePath(file) });
    }
  }
  return map;
}

export function resolveParentExternalIdForSubagent(host, agentFile) {
  let foundSessionId = null;
  let inspected = 0;
  try {
    host.fs.forEachJsonlLine(agentFile, (line) => {
      if (foundSessionId || inspected >= 16) return;
      if (!line.trim()) return;
      inspected += 1;
      try {
        const value = JSON.parse(line);
        const sessionId = stringField(value, ["sessionId", "session_id"]);
        if (sessionId) foundSessionId = sessionId;
      } catch {}
    });
  } catch {}
  if (foundSessionId) return foundSessionId;
  const subagentsDir = dirnameOf(agentFile);
  if (basenameOf(subagentsDir) === "subagents") {
    const parentDir = dirnameOf(subagentsDir);
    const candidate = basenameOf(parentDir);
    if (candidate && safeStat(host, joinPath(dirnameOf(parentDir), `${candidate}.jsonl`))?.isFile) {
      return candidate;
    }
  }
  return basenameOf(agentFile, ".jsonl");
}

export function linkChildrenToAnchors(turns, children) {
  if (!children.length) return;
  const byExternalId = new Map(children.map((child) => [child.external_id, child]));
  for (const turn of turns) {
    for (const part of turn.parts ?? []) {
      if (part.kind !== "subagent") continue;
      const metadata = parseMetadataObject(part);
      const child = byExternalId.get(metadata.child_external_id);
      if (!child) continue;
      const { stepCount, reportSummary } = summarizeChildSession(child.turns);
      updateSubagentAnchor(part, {
        agent_role: metadata.agent_role ?? null,
        title: metadata.title ?? child.title ?? null,
        status: metadata.status ?? "completed",
        model: child.turns.map((entry) => entry.model).find(Boolean) ?? null,
        step_count: stepCount,
        report_summary: reportSummary ?? metadata.report_summary ?? null,
      });
      if (metadata.spawn_anchor) {
        const purpose = JSON.parse(child.execution_purpose ?? "{}");
        purpose.parent_turn_index = turn.turn_index;
        child.execution_purpose = JSON.stringify(purpose);
      }
    }
  }
}
