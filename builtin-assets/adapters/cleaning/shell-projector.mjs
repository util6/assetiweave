/**
 * @file Pure ESM shell command display projector (converted from common/shell-projector.cjs).
 * Raw command Parts stay intact in persistence and callers receive display nodes only.
 */
export const SHELL_PROJECTOR_VERSION = "shell-projector-v1";
export const SHELL_PROJECTOR_SCHEMA_VERSION = 1;

export function parseSeparatorPrintCommand(command) {
  const trimmed = String(command ?? "").trim();
  let body = null;

  const printfWithArgument = trimmed.match(
    /^printf\s+(['"])([\s\S]*?)\1\s+(['"])([\s\S]*?)\3\s*$/,
  );
  if (printfWithArgument) {
    const format = printfWithArgument[2];
    const substitutions = format.match(/%s/g) ?? [];
    if (substitutions.length === 1 && /^(?:%s|\\[nrt]|\s)+$/.test(format)) {
      body = printfWithArgument[4];
    }
  } else {
    const printfLiteral = trimmed.match(/^printf\s+(['"])([\s\S]*?)\1\s*$/);
    const echoLiteral = trimmed.match(
      /^echo\s+(?:-[A-Za-z]+\s+)*(['"])([\s\S]*?)\1\s*$/,
    );
    body = printfLiteral?.[2] ?? echoLiteral?.[2] ?? null;
  }
  if (body == null) return null;

  if (/(?:^|[^\\])\$(?:[A-Za-z_{(]|\d)/.test(body)) return null;

  const printedText = body
    .replace(/^(?:(?:\\[nrt])+|\s)+|(?:(?:\\[nrt])+|\s)+$/g, "")
    .trim();
  if (!printedText) return null;

  const divider = "[-=*~_─━—–]";
  if (new RegExp(`^${divider}+$`, "u").test(printedText)) {
    return { label: null };
  }
  const wrappedLabel = printedText.match(
    new RegExp(`^${divider}{2,}\\s*(.{1,80}?)\\s*${divider}{2,}$`, "u"),
  );
  if (!wrappedLabel) return null;
  const label = wrappedLabel[1].replace(/\s+/g, " ").trim();
  return { label: label || null };
}

function isUnsplittableShellScript(source) {
  return (
    /<<-?\s*['"]?[A-Za-z_][A-Za-z0-9_]*['"]?/.test(source) ||
    /^\s*\{(?:\s|\n)/.test(source)
  );
}

function hasStructuredShellKeywords(source) {
  return /(?:^|[;&|\n]\s*)(?:for|select|while|until|if|case|function)\b/.test(
    source,
  );
}

function splitStructuredShellBlocks(source) {
  const commands = [];
  let start = 0;
  let quote = null;
  let escaped = false;
  let parenDepth = 0;
  let braceDepth = 0;
  let bracketDepth = 0;
  const blockStack = [];
  let previousNonWhitespace = null;

  const wordAt = (pos) => {
    const match = source.slice(pos).match(/^[A-Za-z_][A-Za-z0-9_]*/);
    return match ? match[0] : null;
  };

  const isKeywordBoundary = (pos) => {
    if (pos <= 0) return true;
    return /[\s;&|\n(]/.test(source[pos - 1]);
  };

  const pushCommand = (end) => {
    const command = source.slice(start, end).trim();
    if (command) commands.push(command);
  };

  for (let index = 0; index < source.length; index += 1) {
    const char = source[index];
    const next = source[index + 1];
    const precedingNonWhitespace = previousNonWhitespace;
    if (!/\s/.test(char)) previousNonWhitespace = char;

    if (escaped) {
      escaped = false;
      continue;
    }
    if (char === "\\" && quote !== "'") {
      escaped = true;
      continue;
    }
    if (quote) {
      if (char === quote) quote = null;
      continue;
    }
    if (char === "'" || char === '"' || char === "`") {
      quote = char;
      continue;
    }
    if (char === "(") { parenDepth += 1; continue; }
    if (char === ")") { parenDepth = Math.max(0, parenDepth - 1); continue; }
    if (parenDepth) continue;
    if (char === "{") { braceDepth += 1; continue; }
    if (char === "}") { braceDepth = Math.max(0, braceDepth - 1); continue; }
    if (char === "[") { bracketDepth += 1; continue; }
    if (char === "]") { bracketDepth = Math.max(0, bracketDepth - 1); continue; }
    if (braceDepth || bracketDepth) continue;

    if (/[A-Za-z_]/.test(char) && isKeywordBoundary(index)) {
      const word = wordAt(index);
      if (word) {
        const afterWord = index + word.length;
        const charAfter = source[afterWord];
        const wordEnds = afterWord >= source.length || /[\s;&|\n)]/.test(charAfter);
        if (wordEnds) {
          if (word === "for" || word === "while" || word === "until" || word === "select") {
            blockStack.push("done");
          } else if (word === "if") {
            blockStack.push("fi");
          } else if (word === "case") {
            blockStack.push("esac");
          } else if (blockStack.length > 0 && word === blockStack[blockStack.length - 1]) {
            blockStack.pop();
          }
        }
        if (word.length > 1) {
          index += word.length - 1;
          continue;
        }
      }
    }

    if (blockStack.length > 0) continue;

    let nextNonWhitespace = next;
    if (char === "\n") {
      let cursor = index + 1;
      while (source[cursor] === " " || source[cursor] === "\t") cursor += 1;
      nextNonWhitespace = source[cursor];
    }
    const continuedPipeline =
      char === "\n" &&
      (precedingNonWhitespace === "|" || nextNonWhitespace === "|");

    let separatorLength = 0;
    if (!continuedPipeline) {
      if ((char === "&" && next === "&") || (char === "|" && next === "|")) {
        separatorLength = 2;
      } else if (char === ";" || char === "\n") {
        separatorLength = 1;
      }
    }
    if (!separatorLength) continue;

    pushCommand(index);
    index += separatorLength - 1;
    start = index + 1;
  }
  pushCommand(source.length);

  if (blockStack.length > 0) return [source];
  return commands.length > 0 ? commands : [source];
}

export function splitTopLevelShellCommands(value) {
  const source = String(value ?? "").replace(/\r\n?/g, "\n").trim();
  if (!source || isUnsplittableShellScript(source)) return source ? [source] : [];

  if (hasStructuredShellKeywords(source)) {
    const blocks = splitStructuredShellBlocks(source);
    if (blocks.length > 1) return blocks;
    return [source];
  }

  const commands = [];
  let start = 0;
  let quote = null;
  let escaped = false;
  let parenDepth = 0;
  let braceDepth = 0;
  let bracketDepth = 0;
  let previousNonWhitespace = null;

  const pushCommand = (end) => {
    const command = source.slice(start, end).trim();
    if (command) commands.push(command);
  };

  for (let index = 0; index < source.length; index += 1) {
    const char = source[index];
    const next = source[index + 1];
    const precedingNonWhitespace = previousNonWhitespace;
    if (!/\s/.test(char)) previousNonWhitespace = char;
    if (escaped) {
      escaped = false;
      continue;
    }
    if (char === "\\" && quote !== "'") {
      escaped = true;
      continue;
    }
    if (quote) {
      if (char === quote) quote = null;
      continue;
    }
    if (char === "'" || char === '"' || char === "`") {
      quote = char;
      continue;
    }
    if (char === "(") parenDepth += 1;
    else if (char === ")") parenDepth = Math.max(0, parenDepth - 1);
    else if (char === "{") braceDepth += 1;
    else if (char === "}") braceDepth = Math.max(0, braceDepth - 1);
    else if (char === "[") bracketDepth += 1;
    else if (char === "]") bracketDepth = Math.max(0, bracketDepth - 1);

    if (parenDepth || braceDepth || bracketDepth) continue;
    let nextNonWhitespace = next;
    if (char === "\n") {
      let cursor = index + 1;
      while (source[cursor] === " " || source[cursor] === "\t") cursor += 1;
      nextNonWhitespace = source[cursor];
    }
    const continuedPipeline =
      char === "\n" &&
      (precedingNonWhitespace === "|" || nextNonWhitespace === "|");
    let separatorLength = 0;
    if (!continuedPipeline) {
      if ((char === "&" && next === "&") || (char === "|" && next === "|")) {
        separatorLength = 2;
      } else if (char === ";" || char === "\n") {
        separatorLength = 1;
      }
    }
    if (!separatorLength) continue;
    pushCommand(index);
    index += separatorLength - 1;
    start = index + 1;
  }
  pushCommand(source.length);
  return commands.length > 0 ? commands : [source];
}

function compactNode(value) {
  return Object.fromEntries(
    Object.entries(value).filter(
      ([, entry]) => entry !== null && entry !== undefined && entry !== "",
    ),
  );
}

export function projectCommandPart(part) {
  if (!part || typeof part !== "object" || typeof part.command !== "string") {
    throw new TypeError("project_command_parts.parts entries require a command string");
  }
  const nodes = [];
  let pendingLabel = null;
  for (const command of splitTopLevelShellCommands(part.command)) {
    const separator = parseSeparatorPrintCommand(command);
    if (separator) {
      if (separator.label != null) pendingLabel = separator.label;
      continue;
    }
    nodes.push(
      compactNode({
        display_order: nodes.length,
        command,
        command_label: pendingLabel ?? part.command_label ?? null,
      }),
    );
    pendingLabel = null;
  }
  return {
    part_id: part.part_id ?? part.id ?? null,
    schema_version: SHELL_PROJECTOR_SCHEMA_VERSION,
    projector_version: SHELL_PROJECTOR_VERSION,
    nodes,
  };
}

export function projectCommandParts(parts) {
  if (!Array.isArray(parts)) {
    throw new TypeError("project_command_parts.params.parts must be an array");
  }
  return parts.map(projectCommandPart);
}
