import { cleanText, integer, normalizePath } from "./diff-and-meta.mjs";

const READ_SHELL_COMMANDS = new Set(["cat", "head", "tail", "less", "more", "bat", "nl", "sed", "awk"]);
const SEARCH_SHELL_COMMANDS = new Set(["rg", "grep", "ag", "ack"]);
const FIND_SHELL_COMMANDS = new Set(["find", "fd"]);
const LIST_SHELL_COMMANDS = new Set(["ls", "tree", "exa", "eza"]);

const SEARCH_COMMANDS_VALUE_FLAGS = new Set([
  "-e", "--regexp", "-f", "--file", "-g", "--glob", "--iglob", "-t", "--type",
  "--type-not", "--type-add", "-m", "--max-count", "-A", "--after-context",
  "-B", "--before-context", "-C", "--context", "-T", "--include", "--exclude",
  "--exclude-dir", "--exclude-from", "-M", "--max-columns", "-j", "--threads",
  "--sort", "--sortr", "--color", "--colors", "--encoding", "-E", "--engine",
  "--max-depth", "-d", "--maxdepth", "--path-separator",
]);

const FIND_MUTATING_FLAGS = new Set([
  "-delete", "-exec", "-execdir", "-ok", "-okdir", "-fprint", "-fprint0", "-fprintf", "-fls",
]);

function hasShellControlOperators(command) {
  if (!command || /[\r\n`]|\$\(/.test(command)) return true;
  let quote = null;
  let escaped = false;
  for (let i = 0; i < command.length; i += 1) {
    const ch = command[i];
    if (escaped) {
      escaped = false;
      continue;
    }
    if (ch === "\\" && quote !== "'") {
      escaped = true;
      continue;
    }
    if (quote) {
      if (ch === quote) quote = null;
      continue;
    }
    if (ch === "'" || ch === "\"") {
      quote = ch;
      continue;
    }
    if (ch === "|" || ch === ";" || ch === "&" || ch === ">" || ch === "<") {
      return true;
    }
  }
  return false;
}

function tokenizeShellCommand(command) {
  const tokens = [];
  let current = "";
  let inToken = false;
  let quote = null;
  let escaped = false;
  for (let i = 0; i < command.length; i += 1) {
    const ch = command[i];
    if (escaped) {
      current += ch;
      escaped = false;
      inToken = true;
      continue;
    }
    if (ch === "\\" && quote !== "'") {
      escaped = true;
      inToken = true;
      continue;
    }
    if (quote) {
      if (ch === quote) {
        quote = null;
      } else {
        current += ch;
      }
      inToken = true;
      continue;
    }
    if (ch === "'" || ch === "\"") {
      quote = ch;
      inToken = true;
      continue;
    }
    if (/\s/.test(ch)) {
      if (inToken) {
        tokens.push(current);
        current = "";
        inToken = false;
      }
      continue;
    }
    current += ch;
    inToken = true;
  }
  if (quote || escaped) return null;
  if (inToken) tokens.push(current);
  return tokens;
}

function stripEnvAssignments(tokens) {
  let index = 0;
  while (index < tokens.length && /^[A-Za-z_][A-Za-z0-9_]*=/.test(tokens[index])) {
    index += 1;
  }
  return tokens.slice(index);
}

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
    if (args.some((arg) => arg === "-i" || arg.startsWith("-i"))) return null;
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
  const targets = [];
  let afterDoubleDash = false;
  for (let i = 0; i < args.length; i += 1) {
    const arg = args[i];
    if (!afterDoubleDash && arg === "--") {
      afterDoubleDash = true;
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
    if (pattern == null) {
      pattern = arg;
    } else {
      targets.push(arg);
    }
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
    for (let i = 0; i < args.length; i += 1) {
      const arg = args[i];
      if (arg === "-name" || arg === "-iname" || arg === "-path" || arg === "-ipath") {
        if (i + 1 < args.length && !pattern) {
          pattern = args[++i];
        }
        continue;
      }
      if (arg.startsWith("-") || arg === "!" || arg === "(" || arg === ")") {
        break;
      }
      roots.push(arg);
    }
    const dir = normalizePath(roots[0] || ".", cwd) || ".";
    const line = pattern ? `Find ${pattern} @ ${dir}` : `Find @ ${dir}`;
    return { line, executionKind: "search", filePath: dir, toolName: cmdName };
  }

  // fd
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
  const target = normalizePath(dirs[0] || ".", cwd) || ".";
  return { line: `List ${target}`, executionKind: "list", filePath: target, toolName: cmdName };
}

export function formatAmbientShellCommand(rawCommand, cwd, metadata) {
  const raw = cleanText(rawCommand);
  if (!raw || hasShellControlOperators(raw)) return null;
  if (isSkillFileTarget(raw)) return null;
  const parsedTokens = tokenizeShellCommand(raw);
  if (!parsedTokens || parsedTokens.length === 0) return null;
  const tokens = stripEnvAssignments(parsedTokens);
  if (tokens.length === 0) return null;
  const cmdBase = tokens[0].split(/[\\/]/).pop()?.toLowerCase() || "";
  const args = tokens.slice(1);

  if (cmdBase === "sed") return parseSedAmbient(args, cwd);
  if (cmdBase === "head" || cmdBase === "tail") return parseHeadOrTailAmbient(cmdBase, args, cwd);
  if (READ_SHELL_COMMANDS.has(cmdBase)) return parseSimpleReadAmbient(cmdBase, args, cwd);
  if (SEARCH_SHELL_COMMANDS.has(cmdBase)) return parseSearchAmbient(cmdBase, args, cwd);
  if (FIND_SHELL_COMMANDS.has(cmdBase)) return parseFindAmbient(cmdBase, args, cwd);
  if (LIST_SHELL_COMMANDS.has(cmdBase)) return parseListAmbient(cmdBase, args, cwd);

  // Fallback for already-normalized single-file read commands without raw shell tokens
  if (metadata?.execution_kind === "read" && metadata?.location?.file_path) {
    const formatted = formatReadTargetWithRange(
      metadata.location.file_path,
      cwd,
      metadata.location.line,
      metadata.location.end_line,
    );
    if (formatted) {
      return {
        line: `Read ${formatted}`,
        executionKind: "read",
        filePath: normalizePath(metadata.location.file_path, cwd),
        toolName: cmdBase || "read",
      };
    }
  }
  return null;
}
