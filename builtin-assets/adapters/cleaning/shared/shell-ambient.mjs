import { cleanText, integer, normalizePath } from "./meta-and-diff.mjs";
import { parseGitReadOnlyAmbient } from "./git-ambient.mjs";
import {
  isHarmlessDividerStatement,
  isHarmlessFallbackStatement,
  isReadOnlyPipeStage,
  isUnsafeAwkArgs,
  parseSafeShellStatements,
} from "./shell-pipeline.mjs";

const READ_SHELL_COMMANDS = new Set(["cat", "head", "tail", "less", "more", "bat", "nl", "sed", "awk"]);
const SEARCH_SHELL_COMMANDS = new Set(["rg", "grep", "egrep", "fgrep", "ag", "ack"]);
const FIND_SHELL_COMMANDS = new Set(["find", "fd"]);
const LIST_SHELL_COMMANDS = new Set(["ls", "tree", "exa", "eza"]);

const SEARCH_COMMANDS_VALUE_FLAGS = new Set([
  "-e", "--regexp", "-f", "--file", "-g", "--glob", "--iglob", "-t", "--type",
  "--type-not", "--type-add", "-m", "--max-count", "-A", "--after-context",
  "-B", "--before-context", "-C", "--context", "-T", "--include", "--exclude",
  "--exclude-dir", "--exclude-from", "-M", "--max-columns", "-j", "--threads",
  "--sort", "--sortr", "--color", "--colors", "--encoding", "-E", "--engine",
  "--max-depth", "-d", "--maxdepth", "--path-separator",
  "--max-filesize", "--context-separator", "--field-match-separator",
]);

const FIND_MUTATING_FLAGS = new Set([
  "-delete", "-exec", "-execdir", "-ok", "-okdir", "-fprint", "-fprint0", "-fprintf", "-fls",
]);

const FIND_VALUE_FLAGS = new Set([
  "-type", "-maxdepth", "-mindepth", "-mtime", "-mmin", "-ctime", "-cmin",
  "-atime", "-amin", "-size", "-perm", "-user", "-group", "-regex", "-iregex",
  "-links", "-inum", "-samefile", "-newer", "-printf",
]);

export function isSkillFileTarget(target) {
  return /(?:^|[\\/])skill\.md$/i.test(String(target || "").trim());
}

export function formatReadTargetWithRange(fileToken, cwd, startLine, endLine) {
  if (!fileToken || isSkillFileTarget(fileToken)) return null;
  const resolved = normalizePath(fileToken, cwd);
  if (!resolved || resolved.includes("\n")) return null;
  const start = integer(startLine);
  const end = integer(endLine);
  if (start && start > 0 && end && end >= start) {
    return `${resolved}#L${start}-${end}`;
  }
  if (start && start > 0) {
    return `${resolved}#L${start}`;
  }
  return resolved;
}

function parseSedAmbient(args, cwd) {
  if (args.some((arg) => arg === "-i" || arg.startsWith("-i") || arg === "--in-place" || arg.startsWith("--in-place="))) {
    return null;
  }
  let hasN = false;
  const positional = [];
  for (let i = 0; i < args.length; i += 1) {
    const arg = args[i];
    if (arg === "-e" || arg === "--expression" || arg === "-f" || arg === "--file") {
      if (i + 1 >= args.length) return null;
      if (arg === "-f" || arg === "--file") return null;
      positional.push(args[++i]);
      continue;
    }
    if (arg === "-n" || arg === "--quiet" || arg === "--silent") {
      hasN = true;
      continue;
    }
    if (arg.startsWith("-")) return null;
    positional.push(arg);
  }
  if (!hasN || positional.length !== 2) return null;
  const expr = positional[0].trim();
  const file = positional[1];
  const rangeMatch = expr.match(/^(\d+)\s*,\s*(\d+)\s*p$/);
  if (rangeMatch) {
    const formatted = formatReadTargetWithRange(file, cwd, Number(rangeMatch[1]), Number(rangeMatch[2]));
    return formatted ? { line: `Read ${formatted}`, executionKind: "read", filePath: normalizePath(file, cwd), toolName: "sed" } : null;
  }
  const singleMatch = expr.match(/^(\d+)\s*p$/);
  if (singleMatch) {
    const formatted = formatReadTargetWithRange(file, cwd, Number(singleMatch[1]), Number(singleMatch[1]));
    return formatted ? { line: `Read ${formatted}`, executionKind: "read", filePath: normalizePath(file, cwd), toolName: "sed" } : null;
  }
  return null;
}

function parseHeadOrTailAmbient(cmdName, args, cwd) {
  let count = null;
  let startLine = null;
  const files = [];
  for (let i = 0; i < args.length; i += 1) {
    const arg = args[i];
    if (arg === "-n" || arg === "--lines") {
      const next = args[++i];
      if (!next) return null;
      if (cmdName === "tail" && /^\+\d+$/.test(next)) {
        startLine = Number(next.slice(1));
      } else if (/^\d+$/.test(next)) {
        count = Number(next);
      } else {
        return null;
      }
      continue;
    }
    const shortN = arg.match(/^-n(\d+)$/);
    if (shortN) {
      count = Number(shortN[1]);
      continue;
    }
    const dashNum = arg.match(/^-(\d+)$/);
    if (dashNum) {
      count = Number(dashNum[1]);
      continue;
    }
    if (arg === "-q" || arg === "--quiet" || arg === "--silent" || arg === "-v") continue;
    if (arg.startsWith("-")) return null;
    files.push(arg);
  }
  if (files.length === 0 || files.length > 3) return null;
  const lines = [];
  let firstPath = null;
  for (const file of files) {
    const resolved = normalizePath(file, cwd);
    if (!resolved || isSkillFileTarget(resolved)) return null;
    if (!firstPath) firstPath = resolved;
    const formatted = cmdName === "head" && count
      ? formatReadTargetWithRange(file, cwd, 1, count)
      : cmdName === "tail" && startLine
        ? formatReadTargetWithRange(file, cwd, startLine, null)
        : formatReadTargetWithRange(file, cwd, null, null);
    if (!formatted) return null;
    lines.push(`Read ${formatted}`);
  }
  return { line: lines.join("\n"), executionKind: "read", filePath: firstPath, toolName: cmdName };
}

function parseSimpleReadAmbient(cmdName, args, cwd) {
  if (cmdName === "awk") {
    if (isUnsafeAwkArgs(args)) return null;
    const positional = args.filter((arg) => !arg.startsWith("-"));
    if (positional.length !== 2) return null;
    const file = positional[1];
    const resolved = normalizePath(file, cwd);
    if (!resolved || isSkillFileTarget(resolved)) return null;
    const rangeMatch = positional[0].match(/NR\s*>=\s*(\d+)\s*&&\s*NR\s*<=\s*(\d+)/);
    const formatted = rangeMatch
      ? formatReadTargetWithRange(file, cwd, Number(rangeMatch[1]), Number(rangeMatch[2]))
      : formatReadTargetWithRange(file, cwd, null, null);
    return formatted ? { line: `Read ${formatted}`, executionKind: "read", filePath: resolved, toolName: cmdName } : null;
  }

  const files = [];
  let expectFlagVal = false;
  for (const arg of args) {
    if (expectFlagVal) {
      expectFlagVal = false;
      continue;
    }
    if (cmdName === "bat" && (arg === "-r" || arg === "--line-range" || arg === "-l" || arg === "--language" || arg === "--style" || arg === "--theme")) {
      expectFlagVal = true;
      continue;
    }
    if (arg.startsWith("-")) continue;
    files.push(arg);
  }
  if (files.length === 0 || files.length > 3) return null;
  const lines = [];
  let firstPath = null;
  for (const file of files) {
    const resolved = normalizePath(file, cwd);
    if (!resolved || isSkillFileTarget(resolved)) return null;
    if (!firstPath) firstPath = resolved;
    lines.push(`Read ${resolved}`);
  }
  return { line: lines.join("\n"), executionKind: "read", filePath: firstPath, toolName: cmdName };
}

function parseSearchAmbient(cmdName, args, cwd) {
  let pattern = null;
  let filesMode = false;
  const targets = [];
  let afterDoubleDash = false;
  for (let i = 0; i < args.length; i += 1) {
    const arg = args[i];
    if (!afterDoubleDash && arg === "--") {
      afterDoubleDash = true;
      continue;
    }
    if (!afterDoubleDash && (arg === "--pre" || arg.startsWith("--pre=") || arg === "--pre-glob" || arg.startsWith("--pre-glob="))) {
      return null;
    }
    if (!afterDoubleDash && cmdName === "rg" && arg === "--files") {
      filesMode = true;
      continue;
    }
    if (!afterDoubleDash && arg.startsWith("-")) {
      const flagName = arg.includes("=") ? arg.slice(0, arg.indexOf("=")) : arg;
      if (!arg.includes("=") && SEARCH_COMMANDS_VALUE_FLAGS.has(flagName)) {
        const next = args[++i];
        if ((flagName === "-e" || flagName === "--regexp") && next && !pattern) {
          pattern = next;
        }
      } else if (arg.startsWith("-e=") || arg.startsWith("--regexp=")) {
        if (!pattern) pattern = arg.slice(arg.indexOf("=") + 1);
      }
      continue;
    }
    if (filesMode || pattern != null) {
      targets.push(arg);
    } else {
      pattern = arg;
    }
  }
  if (filesMode) {
    const normalizedScopes = targets.map((target) => normalizePath(target, cwd)).filter(Boolean);
    const scopeText = normalizedScopes.length > 0 ? normalizedScopes.join(", ") : (normalizePath(".", cwd) || ".");
    return {
      line: `Find @ ${scopeText}`,
      executionKind: "search",
      filePath: normalizedScopes[0] || normalizePath(".", cwd) || ".",
      toolName: cmdName,
    };
  }
  const cleanPattern = cleanText(pattern || "");
  if (!cleanPattern || cleanPattern === "." || cleanPattern === "..") return null;
  const shortPattern = cleanPattern.length > 64 ? `${cleanPattern.slice(0, 61)}...` : cleanPattern;
  const normalizedScopes = targets
    .map((target) => normalizePath(target, cwd))
    .filter(Boolean);
  const scopeText = normalizedScopes.length > 0 ? normalizedScopes.join(", ") : "";
  const line = scopeText
    ? `Search "${shortPattern}" @ ${scopeText}`
    : `Search "${shortPattern}"`;
  return {
    line,
    executionKind: "search",
    filePath: normalizedScopes[0] || null,
    toolName: cmdName,
  };
}

function parseFindAmbient(cmdName, args, cwd) {
  if (cmdName === "find") {
    if (args.some((arg) => FIND_MUTATING_FLAGS.has(arg))) return null;
    const roots = [];
    let pattern = null;
    let inPredicates = false;
    for (let i = 0; i < args.length; i += 1) {
      const arg = args[i];
      if (arg === "-name" || arg === "-iname" || arg === "-path" || arg === "-ipath") {
        inPredicates = true;
        if (i + 1 < args.length) {
          const next = args[++i];
          if (!pattern) pattern = next;
        }
        continue;
      }
      if (FIND_VALUE_FLAGS.has(arg)) {
        inPredicates = true;
        if (i + 1 < args.length) i += 1;
        continue;
      }
      if (arg.startsWith("-") || arg === "!" || arg === "(" || arg === ")") {
        inPredicates = true;
        continue;
      }
      if (!inPredicates) roots.push(arg);
    }
    const dir = normalizePath(roots[0] || ".", cwd) || ".";
    const line = pattern ? `Find ${pattern} @ ${dir}` : `Find @ ${dir}`;
    return { line, executionKind: "search", filePath: dir, toolName: cmdName };
  }

  // fd
  if (args.some((arg) => (
    arg === "-x" || arg === "-X"
    || arg === "--exec" || arg.startsWith("--exec=")
    || arg === "--exec-batch" || arg.startsWith("--exec-batch=")
  ))) {
    return null;
  }
  const positional = [];
  for (let i = 0; i < args.length; i += 1) {
    const arg = args[i];
    if (arg.startsWith("-")) {
      if ((arg === "-e" || arg === "--extension" || arg === "-t" || arg === "--type" || arg === "-d" || arg === "--max-depth" || arg === "-E" || arg === "--exclude") && i + 1 < args.length) {
        i += 1;
      }
      continue;
    }
    positional.push(arg);
  }
  const pattern = cleanText(positional[0] || "");
  const dir = normalizePath(positional[1] || ".", cwd) || ".";
  const line = pattern ? `Find ${pattern} @ ${dir}` : `Find @ ${dir}`;
  return { line, executionKind: "search", filePath: dir, toolName: cmdName };
}

function parseListAmbient(cmdName, args, cwd) {
  const dirs = [];
  for (let i = 0; i < args.length; i += 1) {
    const arg = args[i];
    if (arg.startsWith("-")) {
      if (cmdName === "tree" && (arg === "-L" || arg === "-P" || arg === "-I") && i + 1 < args.length) {
        i += 1;
      }
      continue;
    }
    dirs.push(arg);
  }
  if (dirs.length === 0) {
    const target = normalizePath(".", cwd) || ".";
    return { line: `List ${target}`, executionKind: "list", filePath: target, toolName: cmdName };
  }
  if (dirs.length > 3) return null;
  const normalizedDirs = dirs.map((dir) => normalizePath(dir, cwd) || dir);
  return {
    line: normalizedDirs.map((dir) => `List ${dir}`).join("\n"),
    executionKind: "list",
    filePath: normalizedDirs[0],
    toolName: cmdName,
  };
}

function parseSingleAmbientSegment(tokens, cwd) {
  const cmdBase = tokens[0].split(/[\\/]/).pop()?.toLowerCase() || "";
  const args = tokens.slice(1);
  if (cmdBase === "sed") return parseSedAmbient(args, cwd);
  if (cmdBase === "head" || cmdBase === "tail") return parseHeadOrTailAmbient(cmdBase, args, cwd);
  if (READ_SHELL_COMMANDS.has(cmdBase)) return parseSimpleReadAmbient(cmdBase, args, cwd);
  if (SEARCH_SHELL_COMMANDS.has(cmdBase)) return parseSearchAmbient(cmdBase, args, cwd);
  if (FIND_SHELL_COMMANDS.has(cmdBase)) return parseFindAmbient(cmdBase, args, cwd);
  if (LIST_SHELL_COMMANDS.has(cmdBase)) return parseListAmbient(cmdBase, args, cwd);
  if (cmdBase === "git") return parseGitReadOnlyAmbient(args, cwd);
  return null;
}

const AMBIENT_SHELL_CACHE_MAX = 4096;
const _ambientShellCache = new Map();

export function formatAmbientShellCommand(rawCommand, cwd, metadata) {
  const raw = cleanText(rawCommand);
  if (!raw || isSkillFileTarget(raw)) return null;

  const cacheKey = `${cwd ?? ""}\0${raw}`;
  let cached;
  if (_ambientShellCache.has(cacheKey)) {
    cached = _ambientShellCache.get(cacheKey);
  } else {
    cached = null;
    const statements = parseSafeShellStatements(raw);
    if (statements) {
      const lines = [];
      const toolNames = [];
      const executionKinds = [];
      let firstPath = null;
      let hasRealAmbient = false;
      let failed = false;

      for (let idx = 0; idx < statements.length; idx += 1) {
        const stmt = statements[idx];
        if (idx > 0 && isHarmlessFallbackStatement(stmt)) continue;
        if (isHarmlessDividerStatement(stmt)) continue;
        if (stmt.segments.length > 1 && !stmt.segments.slice(1).every(isReadOnlyPipeStage)) {
          failed = true;
          break;
        }
        const parsed = parseSingleAmbientSegment(stmt.segments[0], cwd);
        if (!parsed) {
          failed = true;
          break;
        }
        hasRealAmbient = true;
        const stmtLines = String(parsed.line || "").split(/\r?\n/).filter(Boolean);
        lines.push(...stmtLines);
        if (parsed.toolName && !toolNames.includes(parsed.toolName)) toolNames.push(parsed.toolName);
        if (parsed.executionKind && !executionKinds.includes(parsed.executionKind)) {
          executionKinds.push(parsed.executionKind);
        }
        if (!firstPath && parsed.filePath) firstPath = parsed.filePath;
      }

      if (!failed && hasRealAmbient && lines.length > 0) {
        cached = {
          line: lines.join("\n"),
          executionKind: executionKinds[0] || "read",
          executionKinds,
          filePath: firstPath,
          toolName: toolNames.length === 1 ? toolNames[0] : "ambient_batch",
          toolNames,
          lineCount: lines.length,
        };
      }
    }
    if (_ambientShellCache.size >= AMBIENT_SHELL_CACHE_MAX) {
      _ambientShellCache.clear();
    }
    _ambientShellCache.set(cacheKey, cached);
  }

  if (cached) return cached;

  const fallbackPath = metadata?.location?.file_path || metadata?.file_path;
  const isNormalizedPathCommand = !/\s/.test(raw)
    && (raw.includes("/") || raw.includes("\\") || (fallbackPath && raw.startsWith(String(fallbackPath))));
  if (metadata?.execution_kind === "read" && fallbackPath && !isSkillFileTarget(fallbackPath) && isNormalizedPathCommand) {
    const formatted = formatReadTargetWithRange(
      fallbackPath,
      cwd,
      metadata.location?.line ?? metadata.line_start,
      metadata.location?.end_line ?? metadata.line_end,
    );
    if (formatted) {
      const toolName = cleanText(metadata.tool_name) || "read";
      return {
        line: `Read ${formatted}`,
        executionKind: "read",
        executionKinds: ["read"],
        filePath: normalizePath(fallbackPath, cwd),
        toolName,
        toolNames: [toolName],
        lineCount: 1,
      };
    }
  }
  return null;
}
