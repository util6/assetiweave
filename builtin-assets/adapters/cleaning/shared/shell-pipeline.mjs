const SHELL_CONTROL_WORDS = new Set([
  "for", "while", "until", "if", "then", "elif", "else", "fi",
  "case", "esac", "select", "function", "do", "done", "{", "}", "[[", "time", "coproc",
]);

const READ_ONLY_PIPE_COMMANDS = new Set([
  "head", "tail", "sort", "uniq", "wc", "cut", "tr",
  "rg", "grep", "egrep", "fgrep", "ag", "ack",
  "cat", "nl", "less", "more", "bat", "fmt", "fold",
  "column", "rev", "tac", "paste", "comm", "strings", "jq",
]);

const SEARCH_COMMANDS = new Set(["rg", "grep", "egrep", "fgrep", "ag", "ack"]);

function stripEnvAssignments(tokens) {
  let index = 0;
  while (index < tokens.length && /^[A-Za-z_][A-Za-z0-9_]*=/.test(tokens[index])) {
    index += 1;
  }
  return tokens.slice(index);
}

/**
 * Parses a shell command into statements and pipe segments while rejecting unsafe
 * redirections, command/process substitutions, heredocs, background `&`, and control flow.
 * Only `2>/dev/null` (and `2> /dev/null`) and `2>&1` are stripped as harmless stderr noise.
 * @param {string} rawCommand
 * @returns {{ separatorBefore: string | null, segments: string[][] }[] | null}
 */
export function parseSafeShellStatements(rawCommand) {
  const source = String(rawCommand ?? "").trim();
  if (!source) return null;

  const statements = [];
  let separatorBefore = null;
  let segments = [];
  let currentSegment = [];
  let tokenChunks = [];
  let inToken = false;
  let tokenHasQuote = false;
  let quote = null;
  let escaped = false;

  const currentTokenValue = () => (tokenChunks.length === 1 ? tokenChunks[0] : tokenChunks.join(""));
  const resetToken = () => {
    tokenChunks = [];
    inToken = false;
    tokenHasQuote = false;
  };
  const pushToken = () => {
    if (inToken) {
      currentSegment.push(currentTokenValue());
      resetToken();
    }
  };

  for (let i = 0; i < source.length; i += 1) {
    const ch = source[i];
    if (escaped) {
      if (ch === "\r" && source[i + 1] === "\n") {
        i += 1;
        escaped = false;
        continue;
      }
      if (ch === "\n") {
        escaped = false;
        continue;
      }
      tokenChunks.push(ch);
      inToken = true;
      escaped = false;
      continue;
    }

    if (quote === "'") {
      const endQuote = source.indexOf("'", i);
      if (endQuote === -1) return null;
      if (endQuote > i) {
        tokenChunks.push(source.slice(i, endQuote));
        inToken = true;
      }
      quote = null;
      i = endQuote;
      continue;
    }

    if (quote === '"') {
      if (ch === "\\") {
        escaped = true;
        continue;
      }
      if (ch === '"') {
        quote = null;
        continue;
      }
      if (ch === "`" || (ch === "$" && source[i + 1] === "(")) {
        return null;
      }
      const start = i;
      while (i + 1 < source.length) {
        const next = source[i + 1];
        if (next === "\\" || next === '"' || next === "`" || (next === "$" && source[i + 2] === "(")) {
          break;
        }
        i += 1;
      }
      tokenChunks.push(source.slice(start, i + 1));
      inToken = true;
      continue;
    }

    if (ch === "\\") {
      if (source[i + 1] === "\n") {
        i += 1;
        continue;
      }
      if (source[i + 1] === "\r" && source[i + 2] === "\n") {
        i += 2;
        continue;
      }
      escaped = true;
      inToken = true;
      continue;
    }

    if (ch === "'" || ch === '"') {
      quote = ch;
      inToken = true;
      tokenHasQuote = true;
      continue;
    }

    if (ch === "`" || (ch === "$" && source[i + 1] === "(")) {
      return null;
    }
    if (ch === "<" || ch === "(" || ch === ")") {
      return null;
    }

    if (ch === ">") {
      if (inToken && !tokenHasQuote && currentTokenValue() === "2") {
        const rest = source.slice(i + 1);
        if (/^&1(?=$|[\s;|&])/.test(rest)) {
          i += 2;
          resetToken();
          continue;
        }
        const devNullMatch = rest.match(/^\s*\/dev\/null(?=$|[\s;|&])/);
        if (devNullMatch) {
          i += devNullMatch[0].length;
          resetToken();
          continue;
        }
      }
      return null;
    }

    if (ch === ";" || ch === "\n" || ch === "\r") {
      pushToken();
      if (currentSegment.length === 0 && segments.length > 0) return null;
      if (ch === ";" && currentSegment.length === 0 && segments.length === 0 && separatorBefore === ";") {
        return null;
      }
      if (currentSegment.length > 0) {
        segments.push(currentSegment);
        statements.push({ separatorBefore, segments });
        segments = [];
        currentSegment = [];
      }
      separatorBefore = ch === ";" ? ";" : "\n";
      if (ch === "\r" && source[i + 1] === "\n") i += 1;
      continue;
    }

    if (ch === "|") {
      pushToken();
      if (currentSegment.length === 0) return null;
      if (source[i + 1] === "|") {
        i += 1;
        segments.push(currentSegment);
        statements.push({ separatorBefore, segments });
        segments = [];
        currentSegment = [];
        separatorBefore = "||";
      } else {
        segments.push(currentSegment);
        currentSegment = [];
      }
      continue;
    }

    if (ch === "&") {
      pushToken();
      if (source[i + 1] === "&" && currentSegment.length > 0) {
        i += 1;
        segments.push(currentSegment);
        statements.push({ separatorBefore, segments });
        segments = [];
        currentSegment = [];
        separatorBefore = "&&";
        continue;
      }
      return null;
    }

    if (/\s/.test(ch)) {
      pushToken();
      continue;
    }

    const start = i;
    while (i + 1 < source.length) {
      const next = source[i + 1];
      if (
        next === "\\" || next === "'" || next === '"' || next === "`" ||
        next === "<" || next === ">" || next === "(" || next === ")" ||
        next === ";" || next === "|" || next === "&" ||
        (next === "$" && source[i + 2] === "(") ||
        /\s/.test(next)
      ) {
        break;
      }
      i += 1;
    }
    tokenChunks.push(source.slice(start, i + 1));
    inToken = true;
  }

  if (quote || escaped) return null;
  pushToken();
  if (currentSegment.length === 0 && segments.length > 0) return null;
  if (currentSegment.length === 0 && (separatorBefore === "&&" || separatorBefore === "||")) {
    return null;
  }
  if (currentSegment.length > 0) {
    segments.push(currentSegment);
    statements.push({ separatorBefore, segments });
  }
  if (statements.length === 0) return null;

  const cleanedStatements = [];
  for (const stmt of statements) {
    const cleanedSegments = [];
    for (const seg of stmt.segments) {
      const cleaned = stripEnvAssignments(seg);
      if (cleaned.length === 0) return null;
      const head = cleaned[0].split(/[\\/]/).pop()?.toLowerCase() || "";
      if (SHELL_CONTROL_WORDS.has(head) || cleaned.some((t) => t === "{" || t === "}")) {
        return null;
      }
      cleanedSegments.push(cleaned);
    }
    cleanedStatements.push({ separatorBefore: stmt.separatorBefore, segments: cleanedSegments });
  }
  return cleanedStatements;
}

export function isHarmlessDividerStatement(stmt) {
  if (!stmt || !Array.isArray(stmt.segments) || stmt.segments.length !== 1) return false;
  const cmdBase = stmt.segments[0][0].split(/[\\/]/).pop()?.toLowerCase() || "";
  return cmdBase === "echo" || cmdBase === "printf";
}

export function isHarmlessFallbackStatement(stmt) {
  if (!stmt || stmt.separatorBefore !== "||" || stmt.segments.length !== 1) return false;
  const tokens = stmt.segments[0];
  if (tokens.length !== 1) return false;
  const cmdBase = tokens[0].split(/[\\/]/).pop()?.toLowerCase() || "";
  return cmdBase === "true" || cmdBase === ":";
}

export function isUnsafeAwkArgs(args) {
  for (let i = 0; i < args.length; i += 1) {
    const arg = args[i];
    if (
      arg === "-i" || arg.startsWith("-i")
      || arg === "--in-place" || arg.startsWith("--in-place=")
      || arg === "-f" || arg.startsWith("-f")
      || arg === "--file" || arg.startsWith("--file=")
    ) {
      return true;
    }
    if (/\bsystem\s*\(|\bgetline\b/i.test(arg)) return true;
    if (/(?:print|printf)[^;\n]*>>?\s*["'/]|>>|\|\s*["']/.test(arg)) return true;
  }
  return false;
}

function isSafeSedPipeArgs(args) {
  const scripts = [];
  for (let i = 0; i < args.length; i += 1) {
    const arg = args[i];
    if (
      arg === "-i" || arg.startsWith("-i")
      || arg === "--in-place" || arg.startsWith("--in-place=")
      || arg === "-f" || arg.startsWith("-f")
      || arg === "--file" || arg.startsWith("--file=")
      || arg === "--follow-symlinks"
    ) {
      return false;
    }
    if (arg === "-e" || arg === "--expression") {
      if (i + 1 >= args.length) return false;
      scripts.push(args[++i]);
      continue;
    }
    if (arg.startsWith("--expression=")) {
      scripts.push(arg.slice("--expression=".length));
      continue;
    }
    if (!arg.startsWith("-") && scripts.length === 0) {
      scripts.push(arg);
    }
  }
  return scripts.every((script) => (
    !/(?:^|[;\s])(?:[0-9,/$]+)?[wW]\s+\S/.test(script)
    && !/s(.)[^\n]*?\1[^\n]*?\1[a-zA-Z0-9]*[wWeE]/.test(script)
  ));
}

export function isReadOnlyPipeStage(tokens) {
  if (!Array.isArray(tokens) || tokens.length === 0) return false;
  const cmdBase = tokens[0].split(/[\\/]/).pop()?.toLowerCase() || "";
  const args = tokens.slice(1);

  if (cmdBase === "sed") return isSafeSedPipeArgs(args);
  if (cmdBase === "awk") return !isUnsafeAwkArgs(args);

  if (cmdBase === "sort") {
    return !args.some((arg) => (
      arg === "-o" || arg.startsWith("-o")
      || arg === "--output" || arg.startsWith("--output=")
      || arg === "--compress-program" || arg.startsWith("--compress-program=")
    ));
  }

  if (cmdBase === "uniq") {
    const positional = args.filter((arg) => !arg.startsWith("-"));
    return positional.length <= 1;
  }

  if (SEARCH_COMMANDS.has(cmdBase)) {
    return !args.some((arg) => (
      arg === "--pre" || arg.startsWith("--pre=")
      || arg === "--pre-glob" || arg.startsWith("--pre-glob=")
    ));
  }

  return READ_ONLY_PIPE_COMMANDS.has(cmdBase);
}
