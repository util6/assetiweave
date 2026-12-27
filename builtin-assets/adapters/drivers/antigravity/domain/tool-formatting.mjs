/**
 * @file Antigravity ambient tool line & SKILL.md extraction helpers (zero node:* imports).
 */
import { firstString } from "../lib/helpers.mjs";

function cleanScalarArg(value) {
  if (typeof value !== "string") return "";
  return value.replace(/^"|"$/g, "").trim();
}

function positiveLineNumber(value) {
  const num = Number(value);
  return Number.isInteger(num) && num > 0 ? num : null;
}

export function formatAmbientToolLine(toolName, argsObj, targetLocation) {
  const name = String(toolName ?? "").toLowerCase();
  const target = cleanScalarArg(targetLocation);

  if (name === "read_file" || name === "view_file") {
    const startLine = positiveLineNumber(argsObj?.StartLine ?? argsObj?.startLine ?? argsObj?.start_line);
    const endLine = positiveLineNumber(argsObj?.EndLine ?? argsObj?.endLine ?? argsObj?.end_line);
    const range = startLine != null && endLine != null
      ? `#L${startLine}-${endLine}`
      : startLine != null
        ? `#L${startLine}`
        : endLine != null
          ? `#L1-${endLine}`
          : "";
    return target ? `Read ${target}${range}` : `Read file${range}`;
  }
  if (name === "view_file_outline") {
    return target ? `Outline ${target}` : "Outline file";
  }
  if (name === "view_code_item") {
    const rawNodes = Array.isArray(argsObj?.NodePaths) ? argsObj.NodePaths : [argsObj?.NodePath ?? argsObj?.node_path];
    const nodes = rawNodes.map((n) => cleanScalarArg(n)).filter(Boolean);
    const sym = nodes.join(", ");
    if (sym && target) return `Symbol ${sym} @ ${target}`;
    return target ? `Read ${target}` : `Symbol ${sym || "item"}`;
  }
  if (name === "list_dir" || name === "list_directory" || name === "read_dir") {
    return target ? `List ${target}` : "List directory";
  }
  if (name === "read_url_content") {
    return target ? `Fetch ${target}` : "Fetch URL";
  }
  if (name === "read_resource") {
    return target ? `Read ${target}` : "Read resource";
  }
  if (name === "list_resources") {
    const server = cleanScalarArg(argsObj?.ServerName);
    return server ? `List ${server} resources` : "List resources";
  }
  if (name === "grep_search") {
    const query = cleanScalarArg(argsObj?.Query ?? argsObj?.query ?? argsObj?.Pattern ?? argsObj?.pattern);
    const scope = cleanScalarArg(argsObj?.SearchPath ?? argsObj?.SearchDirectory ?? argsObj?.Path ?? argsObj?.path ?? target);
    if (query && scope) return `Search "${query}" @ ${scope}`;
    if (query) return `Search "${query}"`;
    return scope ? `Search @ ${scope}` : "Search";
  }
  if (name === "find_by_name" || name === "find_files") {
    const pattern = cleanScalarArg(argsObj?.Pattern ?? argsObj?.pattern ?? argsObj?.Query ?? argsObj?.query);
    const scope = cleanScalarArg(argsObj?.SearchDirectory ?? argsObj?.Path ?? argsObj?.path ?? target);
    if (pattern && scope) return `Find ${pattern} @ ${scope}`;
    return `Find ${pattern || scope || "*"}`;
  }
  if (name === "search_web" || name === "search_docs") {
    const query = cleanScalarArg(argsObj?.query ?? argsObj?.Query ?? argsObj?.search_query);
    return query ? `Search "${query}"` : `Search (${name})`;
  }
  return target ? `${toolName} ${target}` : String(toolName || "read");
}

export function viewFilePath(content) {
  const match = String(content).match(/File Path:\s*`(?:file:\/\/)?([^`]+)`/i);
  if (!match) return null;
  try {
    return decodeURIComponent(match[1].trim());
  } catch {
    return match[1].trim();
  }
}

export function viewFileBody(content) {
  const lines = String(content).split(/\r?\n/);
  const firstDocumentLine = lines.findIndex((line) => /^\s*\d+:\s*---\s*$/.test(line));
  if (firstDocumentLine < 0) return null;
  const bodyLines = [];
  for (const line of lines.slice(firstDocumentLine)) {
    if (/^The above content shows the entire, complete file contents of the requested file\.?\s*$/i.test(line.trim())) {
      break;
    }
    const numbered = line.match(/^\s*\d+: ?(.*)$/);
    bodyLines.push(numbered ? numbered[1] : line);
  }
  return bodyLines.join("\n").trim();
}

export function skillContentFromViewFile(step, content, matchedCall = null) {
  const callName = String(matchedCall?.name ?? "").toLowerCase();
  const isView = step.type === "VIEW_FILE"
    || callName === "view_file"
    || callName === "read_file"
    || /File Path:\s*`.*?SKILL\.md`/i.test(content);
  if (!isView) return null;
  const filePath = viewFilePath(content) || firstString(
    matchedCall?.args?.AbsolutePath,
    matchedCall?.args?.TargetFile,
    matchedCall?.args?.Path,
    matchedCall?.args?.path,
    matchedCall?.args?.file_path,
  );
  if (!filePath || !/\/SKILL\.md$/i.test(filePath)) return null;
  const body = viewFileBody(content);
  if (!body || !/^---\s*$/m.test(body)) return null;
  return { path: filePath, body };
}
