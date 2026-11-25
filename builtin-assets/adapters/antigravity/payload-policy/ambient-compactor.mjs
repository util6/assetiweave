import {
  PAYLOAD_POLICY_VERSION,
  cleanText,
  compactObject,
  executionIdOf,
  isCommandPart,
  isFailure,
  isResultPart,
  parseMetadata,
} from "./diff-and-meta.mjs";
import { formatAmbientShellCommand } from "./shell-ambient.mjs";

export function captureRawCommands(session) {
  const rawCommands = new WeakMap();
  for (const turn of Array.isArray(session?.turns) ? session.turns : []) {
    for (const part of Array.isArray(turn?.parts) ? turn.parts : []) {
      if (!part || typeof part !== "object" || !isCommandPart(part)) continue;
      const raw = cleanText(part.command) || cleanText(part.text);
      if (raw) rawCommands.set(part, raw);
    }
  }
  return rawCommands;
}

export function isSkillPart(part) {
  if (!part || typeof part !== "object") return false;
  if (part.kind === "skill") return true;
  const cardKind = String(part.content_card?.kind || "").toLowerCase();
  const semanticRole = String(part.content_card?.semantic_role || "").toLowerCase();
  if (cardKind.endsWith(".skill") || semanticRole === "skill" || semanticRole === "skill-content") {
    return true;
  }
  const meta = parseMetadata(part.metadata_json);
  return meta.type === "skill";
}

export function isFileChangePart(part) {
  if (!part || typeof part !== "object") return false;
  if (part.kind === "diff") return true;
  const cardKind = String(part.content_card?.kind || "").toLowerCase();
  const semanticRole = String(part.content_card?.semantic_role || "").toLowerCase();
  return cardKind.endsWith(".file_change") || semanticRole === "file-change";
}

export function isAmbientPart(part) {
  if (!part || typeof part !== "object") return false;
  const cardKind = String(part.content_card?.kind || "").toLowerCase();
  const semanticRole = String(part.content_card?.semantic_role || "").toLowerCase();
  return cardKind.endsWith(".ambient") || semanticRole === "ambient";
}

function extractAmbientFilePaths(part, metadata) {
  const paths = new Set();
  if (typeof metadata?.file_path === "string" && metadata.file_path.trim()) {
    paths.add(metadata.file_path.trim());
  }
  if (typeof metadata?.location?.file_path === "string" && metadata.location.file_path.trim()) {
    paths.add(metadata.location.file_path.trim());
  }
  const text = typeof part?.text === "string" ? part.text : "";
  for (const rawLine of text.split(/\r?\n/)) {
    const match = rawLine.trim().match(/^(?:Read|Outline|Symbol|List)\s+(.+?)(?:#L\d+(?:-\d+)?)?(?:\s+.*)?$/i);
    if (match?.[1]) {
      paths.add(match[1].trim());
    }
  }
  return paths;
}

function isUnmatchedAmbientResult(part, ambientBatch) {
  if (!part || !isResultPart(part) || !Array.isArray(ambientBatch) || ambientBatch.length === 0) {
    return false;
  }
  if (executionIdOf(part)) return false;
  const meta = parseMetadata(part.metadata_json);
  const execKind = String(meta.execution_kind || "").toLowerCase();
  if (execKind !== "read" && execKind !== "search" && execKind !== "list") {
    return false;
  }
  if (execKind === "search" || execKind === "list") {
    const prev = ambientBatch[ambientBatch.length - 1];
    const prevMeta = parseMetadata(prev?.metadata_json);
    const prevKind = String(prevMeta.execution_kind || "").toLowerCase();
    return prevKind === execKind || String(prev?.text || "").trim().startsWith(execKind === "search" ? "Search " : "List ");
  }
  const resultPath = typeof meta.file_path === "string" ? meta.file_path.trim()
    : typeof meta.location?.file_path === "string" ? meta.location.file_path.trim()
      : "";
  const prev = ambientBatch[ambientBatch.length - 1];
  const prevPaths = extractAmbientFilePaths(prev, parseMetadata(prev?.metadata_json));
  if (resultPath && prevPaths.size > 0) {
    return prevPaths.has(resultPath);
  }
  return meta.signal === "ambient";
}

function flushAmbientBatch(batch, out, adapterPrefix) {
  if (batch.length === 0) return;
  if (batch.length === 1) {
    out.push(batch[0]);
    batch.length = 0;
    return;
  }

  const first = batch[0];
  const lines = [];
  const toolNames = new Set();
  const executionKinds = new Set();

  for (const item of batch) {
    const rawLines = String(item?.text || "")
      .split(/\r?\n/)
      .map((line) => line.trim())
      .filter(Boolean);
    lines.push(...rawLines);
    const meta = parseMetadata(item?.metadata_json);
    if (typeof item?.tool_name === "string" && item.tool_name.trim()) {
      toolNames.add(item.tool_name.trim());
    }
    if (Array.isArray(meta.tool_names)) {
      for (const name of meta.tool_names) {
        if (typeof name === "string" && name.trim()) toolNames.add(name.trim());
      }
    }
    if (typeof meta.execution_kind === "string" && meta.execution_kind.trim()) {
      executionKinds.add(meta.execution_kind.trim());
    }
    if (Array.isArray(meta.execution_kinds)) {
      for (const kind of meta.execution_kinds) {
        if (typeof kind === "string" && kind.trim()) executionKinds.add(kind.trim());
      }
    }
  }

  const prefix = adapterPrefix || String(first.content_card?.kind || "").split(".")[0] || "agent";
  const singleTool = toolNames.size === 1 ? [...toolNames][0] : "ambient_batch";
  const mergedMeta = compactObject({
    type: "ambient",
    signal: "ambient",
    batch_count: lines.length,
    tool_names: [...toolNames],
    execution_kinds: [...executionKinds],
    payload_policy_version: PAYLOAD_POLICY_VERSION,
  });

  out.push({
    ...first,
    kind: "tool",
    tool_name: singleTool,
    command: null,
    text: lines.join("\n"),
    content_card: {
      schema_version: 1,
      kind: `${prefix}.ambient`,
      semantic_role: "ambient",
      renderer: "compact_action",
    },
    metadata_json: JSON.stringify(mergedMeta),
  });
  batch.length = 0;
}

export function compactAmbientActions(session, options = {}) {
  if (!session || !Array.isArray(session.turns)) return session;
  const { adapterPrefix = "", rawCommands = null } = options;

  for (const turn of session.turns) {
    const parts = Array.isArray(turn?.parts) ? turn.parts : [];
    if (parts.length === 0) continue;

    const failedExecIds = new Set();
    const ambientExecIds = new Set();

    for (const part of parts) {
      const execId = executionIdOf(part);
      if (execId && isFailure(part)) {
        failedExecIds.add(execId);
      }
    }

    const projected = [];
    for (let i = 0; i < parts.length; i += 1) {
      const part = parts[i];
      if (!part || typeof part !== "object") {
        projected.push(part);
        continue;
      }

      const execId = executionIdOf(part);
      const failed = isFailure(part) || Boolean(execId && failedExecIds.has(execId));

      if (isAmbientPart(part)) {
        if (!failed && execId) ambientExecIds.add(execId);
        projected.push(part);
        continue;
      }

      if (!failed && isCommandPart(part) && !isSkillPart(parts[i + 1])) {
        const meta = parseMetadata(part.metadata_json);
        const cwd = cleanText(part.cwd) || cleanText(meta.cwd) || null;
        const rawCmd = (rawCommands && typeof rawCommands.get === "function" ? rawCommands.get(part) : null)
          || cleanText(part.command)
          || cleanText(part.text);
        const converted = formatAmbientShellCommand(rawCmd, cwd, meta);
        if (converted) {
          const prefix = adapterPrefix
            || String(part.content_card?.kind || "").split(".")[0]
            || "agent";
          const nextMeta = compactObject({
            ...meta,
            type: "ambient",
            signal: "ambient",
            execution_kind: converted.executionKind,
            tool_name: part.tool_name || converted.toolName,
            file_path: converted.filePath,
            payload_policy_version: PAYLOAD_POLICY_VERSION,
          });
          if (execId) ambientExecIds.add(execId);
          projected.push({
            ...part,
            kind: "tool",
            tool_name: part.tool_name || converted.toolName,
            command: null,
            text: converted.line,
            content_card: {
              schema_version: 1,
              kind: `${prefix}.ambient`,
              semantic_role: "ambient",
              renderer: "compact_action",
            },
            metadata_json: JSON.stringify(nextMeta),
          });
          continue;
        }
      }

      projected.push(part);
    }

    const compacted = [];
    const ambientBatch = [];
    for (const part of projected) {
      const execId = executionIdOf(part);
      const failed = isFailure(part) || Boolean(execId && failedExecIds.has(execId));

      if (!failed && !isFileChangePart(part) && !isSkillPart(part) && isResultPart(part)) {
        if (execId && ambientExecIds.has(execId)) {
          continue;
        }
        if (isUnmatchedAmbientResult(part, ambientBatch)) {
          continue;
        }
      }

      if (!failed && isAmbientPart(part)) {
        ambientBatch.push(part);
        continue;
      }

      flushAmbientBatch(ambientBatch, compacted, adapterPrefix);
      compacted.push(part);
    }
    flushAmbientBatch(ambientBatch, compacted, adapterPrefix);
    turn.parts = compacted;
  }

  return session;
}
