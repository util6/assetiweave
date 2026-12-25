import {
  PAYLOAD_POLICY_VERSION,
  cleanText,
  compactObject,
  isCommandPart,
  isFailure,
  normalizePath,
  parseMetadata,
} from "./diff-and-meta.mjs";
import {
  formatAmbientShellCommand,
  formatReadTargetWithRange,
  isSkillFileTarget,
} from "./shell-ambient.mjs";
import {
  compactAmbientActions,
  isAmbientPart,
  isFileChangePart,
} from "./ambient-compactor.mjs";
import { extractTurnSkillMentions } from "./skill-mentions.mjs";

function deriveLegacySkillSlug(rawPath) {
  const normalized = String(rawPath || "").replace(/\\/g, "/").replace(/\/+$/, "");
  if (!normalized) return "";
  const parts = normalized.split("/").filter(Boolean);
  if (parts.length === 0) return "";
  const last = parts[parts.length - 1];
  if (last.toLowerCase() === "skill.md" && parts.length >= 2) {
    return parts[parts.length - 2].trim().toLowerCase();
  }
  return last.replace(/\.md$/i, "").trim().toLowerCase();
}

function isLegacyCodexSkillPart(part, adapterId, meta) {
  const cardKind = String(part?.content_card?.kind || "").toLowerCase();
  if (cardKind === "codex.skill") return true;
  if (
    adapterId === "codex"
    && part?.kind === "metadata"
    && String(meta?.type || "").toLowerCase() === "skill"
    && String(meta?.format || "").toLowerCase() === "path"
  ) {
    return true;
  }
  return false;
}

function extractLegacyCodexSkillHint(part, meta) {
  const explicitPath = cleanText(meta?.skill_path || part?.text || "") || null;
  const rawSlug = cleanText(meta?.skill_name || "").toLowerCase();
  const slug = rawSlug || deriveLegacySkillSlug(explicitPath);
  if (!slug) return null;
  return {
    slug,
    syntax_kind: "legacy_card",
    raw_token: `$${slug}`,
    char_start: null,
    char_end: null,
    explicit_path: explicitPath,
  };
}

function isTurnEligibleForSkillMentions(turn) {
  if (!turn || typeof turn !== "object") return false;
  if (String(turn.prompt_kind || "").trim().toLowerCase() === "system") return false;
  const turnKind = String(turn.turn_kind || "").trim().toLowerCase();
  if (turnKind === "subagent" || turnKind === "agent") return false;
  return true;
}

function mergeRescuedLegacySkillHints(turn, rescuedHints) {
  const extracted = extractTurnSkillMentions(turn);
  if (rescuedHints.length === 0) return;

  const coveredWithPath = new Set(
    extracted
      .filter((entry) => entry.explicit_path)
      .map((entry) => `${entry.slug}\0${String(entry.explicit_path).trim().toLowerCase()}`),
  );
  const coveredSlugs = new Set(extracted.map((entry) => entry.slug));
  const merged = [...extracted];

  for (const hint of rescuedHints) {
    if (hint.explicit_path) {
      const key = `${hint.slug}\0${hint.explicit_path.trim().toLowerCase()}`;
      if (coveredWithPath.has(key)) continue;
      coveredWithPath.add(key);
      merged.push(hint);
    } else if (!coveredSlugs.has(hint.slug)) {
      coveredSlugs.add(hint.slug);
      merged.push(hint);
    }
  }

  if (merged.length > 0) {
    turn.skill_mentions = merged;
  } else {
    delete turn.skill_mentions;
  }
}

const LEGACY_AMBIENT_TOOL_NAMES = new Set([
  "read_file",
  "view_file",
  "view_file_outline",
  "read_file_outline",
  "view_code_item",
  "list_dir",
  "list_directory",
  "read_dir",
  "read_url_content",
  "read_resource",
  "grep_search",
  "find_by_name",
  "find_files",
  "search_web",
  "search_docs",
]);

const LEGACY_EDIT_TOOL_NAMES = new Set([
  "edit_file",
  "write_file",
  "write_to_file",
  "replace_file_content",
  "multi_replace_file_content",
]);

function parseLegacyToolBlock(rawText) {
  const text = String(rawText || "");
  if (!text.trim()) return null;
  const lines = text.split(/\r?\n/);
  const firstMatch = lines[0].trim().match(/^Tool:\s*(.+)$/i);
  if (!firstMatch) return null;
  const toolName = firstMatch[1].trim();
  const fields = {};
  for (let i = 1; i < lines.length; i += 1) {
    const line = lines[i];
    const trimmed = line.trim();
    if (!trimmed) continue;
    const kv = trimmed.match(/^([A-Za-z0-9_.-]+):\s*(.*)$/);
    if (!kv) continue;
    const key = kv[1];
    // Stop parsing key/values if we hit multiline code/content blocks
    if (key === "Content" || key === "Replacement" || key === "Target" || key === "CodeContent") {
      fields[key] = kv[2];
      break;
    }
    fields[key] = kv[2];
  }
  return { toolName, fields };
}

function parsePositiveInt(val) {
  if (val == null || val === "") return null;
  const num = Number(val);
  return Number.isInteger(num) && num > 0 ? num : null;
}

function extractTargetFromFields(fields) {
  return cleanText(
    fields.AbsolutePath
    || fields.Path
    || fields.TargetFile
    || fields.DirectoryPath
    || fields.SearchPath
    || fields.SearchDirectory
    || fields.File
    || fields.FilePath
    || fields.Url
    || fields.Uri
    || fields.file_path
    || fields.path,
  ) || null;
}

function convertLegacyToolPartToAmbient(part, prefix, defaultCwd, meta) {
  const parsed = parseLegacyToolBlock(part.text);
  const toolName = cleanText(parsed?.toolName || part.tool_name || meta.tool_name || "");
  if (!toolName) return null;
  const lower = toolName.toLowerCase();
  const fields = parsed?.fields || {};
  const cwd = cleanText(part.cwd || meta.cwd || fields.Cwd || defaultCwd || "") || null;

  if (lower === "run_command" || lower === "command") {
    const cmd = cleanText(fields.CommandLine || fields.Command || part.command || "");
    if (!cmd) return null;
    const converted = formatAmbientShellCommand(cmd, cwd, meta);
    if (!converted) return null;
    return {
      ...part,
      kind: "tool",
      tool_name: converted.toolName || toolName,
      command: null,
      text: converted.line,
      content_card: {
        schema_version: 1,
        kind: `${prefix}.ambient`,
        semantic_role: "ambient",
        renderer: "compact_action",
      },
      metadata_json: JSON.stringify(compactObject({
        ...meta,
        type: "ambient",
        signal: "ambient",
        execution_kind: converted.executionKind,
        tool_name: converted.toolName || toolName,
        file_path: converted.filePath,
        payload_policy_version: PAYLOAD_POLICY_VERSION,
      })),
    };
  }

  if (!LEGACY_AMBIENT_TOOL_NAMES.has(lower)) return null;

  const rawTarget = extractTargetFromFields(fields)
    || cleanText(meta.file_path || meta.location?.file_path || "");
  if (rawTarget && isSkillFileTarget(rawTarget)) {
    return null;
  }
  const target = rawTarget ? normalizePath(rawTarget, cwd) || rawTarget : null;

  let line = null;
  let executionKind = "read";
  if (lower === "read_file" || lower === "view_file") {
    const startLine = parsePositiveInt(fields.StartLine ?? fields.start_line);
    const endLine = parsePositiveInt(fields.EndLine ?? fields.end_line);
    const formatted = target ? formatReadTargetWithRange(target, cwd, startLine, endLine) : null;
    line = formatted ? `Read ${formatted}` : "Read file";
  } else if (lower === "view_file_outline" || lower === "read_file_outline") {
    line = target ? `Outline ${target}` : "Outline file";
  } else if (lower === "view_code_item") {
    const nodePaths = cleanText(fields.NodePaths || fields.NodePath || "");
    if (nodePaths && target) line = `Symbol ${nodePaths} @ ${target}`;
    else line = target ? `Read ${target}` : `Symbol ${nodePaths || "item"}`;
  } else if (lower === "list_dir" || lower === "list_directory" || lower === "read_dir") {
    line = target ? `List ${target}` : "List directory";
    executionKind = "list";
  } else if (lower === "read_url_content") {
    line = target ? `Fetch ${target}` : "Fetch URL";
  } else if (lower === "read_resource") {
    line = target ? `Read ${target}` : "Read resource";
  } else if (lower === "grep_search") {
    const query = cleanText(fields.Query || fields.query || fields.Pattern || fields.pattern || "");
    const scope = target;
    if (query && scope) line = `Search "${query}" @ ${scope}`;
    else if (query) line = `Search "${query}"`;
    else line = scope ? `Search @ ${scope}` : "Search";
    executionKind = "search";
  } else if (lower === "find_by_name" || lower === "find_files") {
    const pattern = cleanText(fields.Pattern || fields.pattern || fields.Query || fields.query || "");
    const scope = target;
    line = pattern && scope ? `Find ${pattern} @ ${scope}` : `Find ${pattern || scope || "*"}`;
    executionKind = "find";
  } else if (lower === "search_web" || lower === "search_docs") {
    const query = cleanText(fields.Query || fields.query || fields.search_query || "");
    line = query ? `Search "${query}"` : `Search (${toolName})`;
    executionKind = "search";
  }

  if (!line) return null;
  return {
    ...part,
    kind: "tool",
    tool_name: toolName,
    command: null,
    text: line,
    content_card: {
      schema_version: 1,
      kind: `${prefix}.ambient`,
      semantic_role: "ambient",
      renderer: "compact_action",
    },
    metadata_json: JSON.stringify(compactObject({
      ...meta,
      type: "ambient",
      signal: "ambient",
      execution_kind: executionKind,
      tool_name: toolName,
      file_path: target,
      payload_policy_version: PAYLOAD_POLICY_VERSION,
    })),
  };
}

function collectTurnFileChangePaths(parts, cwd) {
  const paths = new Set();
  for (const part of parts) {
    if (!isFileChangePart(part)) continue;
    const meta = parseMetadata(part.metadata_json);
    const candidates = [];
    if (typeof meta.file_path === "string") candidates.push(meta.file_path);
    if (typeof meta.path === "string") candidates.push(meta.path);
    if (Array.isArray(meta.files)) {
      for (const f of meta.files) {
        if (typeof f === "string") candidates.push(f);
        else if (typeof f?.path === "string") candidates.push(f.path);
      }
    }
    for (const line of String(part.text || "").split(/\r?\n/)) {
      const m = line.trim().match(/^(?:[+-]|modify|create|delete|edit|update)?\s*(\/.+\S)$/i);
      if (m) candidates.push(m[1]);
    }
    for (const c of candidates) {
      const norm = normalizePath(c, cwd);
      if (norm) paths.add(norm);
    }
  }
  return paths;
}

export function reprojectStoredSession(session, options = {}) {
  if (!session || typeof session !== "object" || !Array.isArray(session.turns)) {
    return session;
  }
  const adapterId = cleanText(options.adapterId || session.adapter_id || "");
  const defaultCwd = cleanText(options.workspacePath || session.workspace_path || "") || null;
  const prefix = adapterId || "agent";
  const rawCommands = new WeakMap();

  const nextTurns = session.turns.map((turn) => {
    const origParts = Array.isArray(turn?.parts) ? turn.parts : [];
    const fileChangePaths = collectTurnFileChangePaths(origParts, defaultCwd);
    const transformedParts = [];
    const rescuedLegacySkills = [];

    for (const part of origParts) {
      if (!part || typeof part !== "object") continue;
      const meta = parseMetadata(part.metadata_json);
      const partPrefix = String(part.content_card?.kind || "").split(".")[0] || prefix;
      const failed = isFailure(part);

      if (isLegacyCodexSkillPart(part, adapterId, meta)) {
        const hint = extractLegacyCodexSkillHint(part, meta);
        if (hint) rescuedLegacySkills.push(hint);
        continue;
      }

      if (isAmbientPart(part)) {
        transformedParts.push(part);
        continue;
      }

      if (!failed && isCommandPart(part)) {
        const cloned = {
          ...part,
          cwd: cleanText(part.cwd || meta.cwd || defaultCwd || "") || null,
        };
        const rawCmd = cleanText(part.command || part.text || "");
        if (rawCmd) rawCommands.set(cloned, rawCmd);
        transformedParts.push(cloned);
        continue;
      }

      if (!failed && (part.kind === "tool" || String(part.content_card?.kind || "").endsWith(".tool"))) {
        const parsed = parseLegacyToolBlock(part.text);
        const toolName = cleanText(parsed?.toolName || part.tool_name || meta.tool_name || "").toLowerCase();
        if (parsed && LEGACY_EDIT_TOOL_NAMES.has(toolName) && fileChangePaths.size > 0) {
          const target = extractTargetFromFields(parsed.fields);
          const norm = target ? normalizePath(target, defaultCwd) : null;
          if (norm && fileChangePaths.has(norm)) {
            continue;
          }
        }
        const ambient = convertLegacyToolPartToAmbient(part, partPrefix, defaultCwd, meta);
        if (ambient) {
          transformedParts.push(ambient);
          continue;
        }
      }

      transformedParts.push(part);
    }

    const nextTurn = {
      ...turn,
      parts: transformedParts,
    };
    if (isTurnEligibleForSkillMentions(nextTurn)) {
      if (rescuedLegacySkills.length > 0) {
        nextTurn.skill_mentions = rescuedLegacySkills.map((hint) => ({ ...hint }));
      }
      mergeRescuedLegacySkillHints(nextTurn, rescuedLegacySkills);
    } else {
      delete nextTurn.skill_mentions;
    }
    return nextTurn;
  });

  const nextSession = {
    ...session,
    turns: nextTurns,
  };
  compactAmbientActions(nextSession, { adapterPrefix: prefix, rawCommands });
  for (const turn of nextSession.turns) {
    turn.parts = (Array.isArray(turn.parts) ? turn.parts : []).map((part, idx) => ({
      ...part,
      part_index: idx,
    }));
  }
  return nextSession;
}
