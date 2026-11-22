#!/usr/bin/env node
/**
 * @file Tencent CodeBuddy 统一会话解析适配器 (CodeBuddy & WorkBuddy Conversation Adapter)
 * @description 统一适配腾讯智能体生态，涵盖 CodeBuddy (CLI) 与 WorkBuddy (GUI)。
 *              自动多根目录探测 (~/.codebuddy 与 ~/.workbuddy)，
 *              读取 JSONL 交互流与 WorkBuddy SQLite 索引库，
 *              规范输出符合 Card Contract v1 的标准化会话。
 */
import { createHash } from "node:crypto";
import { closeSync, existsSync, openSync, readdirSync, readFileSync, readSync, statSync } from "node:fs";
import { homedir } from "node:os";
import path from "node:path";
import { spawnSync } from "node:child_process";
import { normalizeSessionPayload } from "./payload-policy.mjs";
import shellProjector from "./shell-projector.cjs";
const { projectCommandParts, SHELL_PROJECTOR_VERSION } = shellProjector;

let DatabaseSync = null;
try {
  const sqliteModule = await import("node:sqlite");
  DatabaseSync = sqliteModule.DatabaseSync ?? null;
} catch {}

const input = JSON.parse(readFileSync(0, "utf8") || "{}");
const ADAPTER_ID = "codebuddy";
const CONTENT_CARD_SCHEMA_VERSION = "codebuddy-content-cards-v1";

function sanitizeSessionShortTitle(text, maxLength = 36) {
  if (!text) return null;
  let cleaned = String(text).trim();
  cleaned = cleaned.replace(/<USER_REQUEST>([\s\S]*?)<\/USER_REQUEST>/i, "$1");
  cleaned = cleaned.replace(/<\/?(?:USER_REQUEST|ADDITIONAL_METADATA|system_information|context|prompt)[^>]*>/gi, " ");
  cleaned = cleaned.replace(/^#+\s+/gm, "");
  cleaned = cleaned.replace(/```[\s\S]*?```/g, " ");
  cleaned = cleaned.replace(/`([^`]+)`/g, "$1");
  cleaned = cleaned.replace(/^\s*[-*+]\s+/gm, "");
  const firstLine = cleaned.split(/\r?\n/).map((line) => line.trim()).find((line) => Boolean(line) && !line.startsWith("<!--")) ?? "";
  if (!firstLine) return null;
  if (firstLine.length <= maxLength) return firstLine;
  return `${firstLine.slice(0, maxLength - 3).trim()}...`;
}

process.stdout.on("error", (err) => {
  if (err.code === "EPIPE") process.exit(0);
});

function emit(type, payload = {}) {
  process.stdout.write(`${JSON.stringify({ type, ...payload })}\n`);
}

function fail(message) {
  emit("error", { message: message instanceof Error ? message.message : String(message) });
  emit("complete", { item: {} });
}

function emitProgress(progress = {}) {
  emit("progress", {
    progress: {
      stage: progress.stage ?? "reading",
      operation: progress.operation ?? "scanning",
      worker: progress.worker ?? process.env.ASSETIWEAVE_WORKER_ID ?? undefined,
      path: progress.path,
      current: progress.current,
      total: progress.total,
    },
  });
}

function expandPath(value) {
  if (!value) return value;
  if (value === "~") return homedir();
  if (value.startsWith("~/")) return path.join(homedir(), value.slice(2));
  return value;
}

function sha256(text) {
  return createHash("sha256").update(text).digest("hex");
}

function fileVersionToken(filePath) {
  const stat = statSync(filePath);
  return sha256(`${CONTENT_CARD_SCHEMA_VERSION}\0${stat.size}\0${stat.mtimeMs}`);
}

function readStableFile(filePath) {
  for (let attempt = 0; attempt < 2; attempt++) {
    const before = fileVersionToken(filePath);
    const text = readFileSync(filePath, "utf8");
    const after = fileVersionToken(filePath);
    if (before === after) return { text, versionToken: after };
  }
  throw new Error(`session changed while being read: ${filePath}`);
}

function detectClientFlavor(filePath) {
  if (!filePath) return "codebuddy";
  const norm = filePath.toLowerCase();
  if (norm.includes(".workbuddy") || norm.includes("workbuddy")) return "workbuddy";
  return "codebuddy-cli";
}

function resolveCandidateRoots(startLocation) {
  const roots = new Set();
  const standardFlavors = [
    ".codebuddy",
    ".workbuddy",
    ".workbuddy-ai",
  ];

  if (startLocation) {
    const resolved = path.resolve(expandPath(startLocation));
    if (existsSync(resolved)) {
      let baseDir = resolved;
      try {
        const stat = statSync(resolved);
        if (stat.isFile()) {
          baseDir = path.dirname(resolved);
        }
      } catch {}

      if (path.basename(baseDir) === "projects") {
        baseDir = path.dirname(baseDir);
      }
      roots.add(baseDir);

      const parent = path.dirname(baseDir);
      const isEcological = standardFlavors.includes(path.basename(baseDir)) || parent === homedir();
      if (isEcological) {
        for (const flavor of standardFlavors) {
          const candidate = path.join(parent, flavor);
          if (existsSync(candidate)) roots.add(candidate);
        }
        const grandParent = path.dirname(parent);
        for (const flavor of standardFlavors) {
          const candidate = path.join(grandParent, flavor);
          if (existsSync(candidate)) roots.add(candidate);
        }
      }
      return Array.from(roots);
    }
  }

  for (const flavor of standardFlavors) {
    const defaultPath = path.join(homedir(), flavor);
    if (existsSync(defaultPath)) roots.add(defaultPath);
  }
  return Array.from(roots);
}

const INTERNAL_EXECUTION_SEGMENTS = [
  "agent-executions",
  "agent-runs",
  "agent-runtimes",
  "smoke_workspace",
  ".system_generated",
  "test-scratch",
];

function isInternalExecutionDirName(dirName) {
  if (!dirName || typeof dirName !== "string") return false;
  const norm = dirName.toLowerCase();
  return INTERNAL_EXECUTION_SEGMENTS.some((seg) =>
    norm === seg || norm.includes(`-${seg}-`) || norm.endsWith(`-${seg}`),
  );
}

function isInternalExecutionPath(targetPath) {
  if (!targetPath || typeof targetPath !== "string") return false;
  const norm = targetPath.replace(/\\/g, "/").toLowerCase();
  const padded = `${norm}/`;
  if (INTERNAL_EXECUTION_SEGMENTS.some((seg) => padded.includes(`/${seg}/`))) {
    return true;
  }
  return norm.split("/").some((part) => isInternalExecutionDirName(part));
}

function collectJsonlFiles(location, options = {}) {
  const excludeInternalDirs = options.excludeInternalDirs === true;
  const resolved = expandPath(location);
  if (!resolved || !existsSync(resolved)) return [];
  const stat = statSync(resolved);
  if (stat.isFile()) {
    if (excludeInternalDirs && isInternalExecutionPath(resolved)) return [];
    return resolved.endsWith(".jsonl") && !resolved.endsWith(".ndjson") ? [resolved] : [];
  }
  const projectsDir = path.basename(resolved) === "projects"
    ? resolved
    : existsSync(path.join(resolved, "projects"))
      ? path.join(resolved, "projects")
      : resolved;

  const results = [];
  function walk(dir, depth = 0) {
    if (depth > 6 || !existsSync(dir)) return;
    if (excludeInternalDirs && isInternalExecutionPath(dir)) return;
    try {
      const entries = readdirSync(dir, { withFileTypes: true });
      for (const entry of entries) {
        const fullPath = path.join(dir, entry.name);
        if (entry.isDirectory()) {
          if (excludeInternalDirs && isInternalExecutionDirName(entry.name)) {
            continue;
          }
          walk(fullPath, depth + 1);
        } else if (entry.isFile() && entry.name.endsWith(".jsonl") && !entry.name.endsWith(".ndjson")) {
          results.push(fullPath);
        }
      }
    } catch {}
  }
  walk(projectsDir);
  return results;
}

function createUnifiedNewFileDiff(targetPath, content) {
  const norm = String(targetPath || "file").replace(/^[/\\]+/, "");
  const lines = String(content ?? "").replace(/\r\n/g, "\n").split("\n");
  if (lines.length > 0 && lines[lines.length - 1] === "") lines.pop();
  return [
    `diff --git a/${norm} b/${norm}`,
    "new file mode 100644",
    "--- /dev/null",
    `+++ b/${norm}`,
    `@@ -0,0 +1,${lines.length} @@`,
    ...lines.map((l) => `+${l}`),
  ].join("\n");
}

function createUnifiedReplaceDiff(targetPath, oldStr, newStr) {
  const norm = String(targetPath || "file").replace(/^[/\\]+/, "");
  const oldLines = String(oldStr ?? "").replace(/\r\n/g, "\n").split("\n");
  const newLines = String(newStr ?? "").replace(/\r\n/g, "\n").split("\n");
  if (oldLines.length > 0 && oldLines[oldLines.length - 1] === "") oldLines.pop();
  if (newLines.length > 0 && newLines[newLines.length - 1] === "") newLines.pop();
  return [
    `diff --git a/${norm} b/${norm}`,
    `--- a/${norm}`,
    `+++ b/${norm}`,
    `@@ -1,${oldLines.length} +1,${newLines.length} @@`,
    ...oldLines.map((l) => `-${l}`),
    ...newLines.map((l) => `+${l}`),
  ].join("\n");
}

function extractBashOutput(text) {
  const stdoutM = text.match(/Stdout:\s*([\s\S]*?)(?:\nStderr:|$)/i);
  const stderrM = text.match(/Stderr:\s*([\s\S]*?)(?:\nExit Code:|$)/i);
  const out = (stdoutM ? stdoutM[1].trim() : "").replace(/^\(empty\)$/, "");
  const err = (stderrM ? stderrM[1].trim() : "").replace(/^\(empty\)$/, "");
  if (out && err) return `${out}\n${err}`;
  if (out) return out;
  if (err) return err;
  return text.replace(/^Command:.*?\n/i, "").replace(/Exit Code:.*$/i, "").trim();
}

function findSubagentsForSession(filePath, sessionId) {
  if (!filePath || !sessionId) return [];
  const subagentsDir = path.join(path.dirname(filePath), sessionId, "subagents");
  if (!existsSync(subagentsDir)) return [];
  const list = [];
  try {
    for (const entry of readdirSync(subagentsDir, { withFileTypes: true })) {
      if (entry.isFile() && entry.name.endsWith(".jsonl")) {
        const subPath = path.join(subagentsDir, entry.name);
        const id = path.basename(entry.name, ".jsonl");
        let promptSnippet = "";
        let childSessionId = null;
        try {
          const lines = readFileSync(subPath, "utf8").split("\n");
          const first = lines[0] ? JSON.parse(lines[0]) : null;
          promptSnippet = first?.content?.[0]?.text || "";
          // 子文件通常自带独立 sessionId，直接作为子会话 external_id；
          // 头部若干行里取第一个非空值即可，不必全量扫描。
          for (const raw of lines.slice(0, 8)) {
            if (!raw?.trim()) continue;
            try {
              const value = JSON.parse(raw);
              if (typeof value?.sessionId === "string" && value.sessionId.trim()) {
                childSessionId = value.sessionId.trim();
                break;
              }
            } catch {}
          }
        } catch {}
        list.push({ id, path: subPath, prompt: promptSnippet, sessionId: childSessionId });
      }
    }
  } catch {}
  return list;
}

function isSubagentSessionPath(filePath) {
  if (!filePath) return false;
  const norm = filePath.replace(/\\/g, "/");
  return (
    norm.includes("/subagents/") ||
    norm.includes("/subagent/") ||
    norm.includes(".subagent.") ||
    path.basename(path.dirname(filePath)) === "subagents"
  );
}

// ---------------------------------------------------------------------------
// 子代理：独立子会话 + 父轮次委派锚点（ADR-0022）
// ---------------------------------------------------------------------------

/** 子代理会话 `external_id` 的回退格式：`<parentExternalId>:subagent:<agentFileStem>` */
const SUBAGENT_EXTERNAL_ID_SEPARATOR = ":subagent:";
const SUBAGENT_REPORT_SUMMARY_MAX = 240;

function compactObject(value) {
  return Object.fromEntries(
    Object.entries(value).filter(([, entry]) => entry !== null && entry !== undefined && entry !== ""),
  );
}

function subagentExternalId(parentExternalId, childId) {
  return `${parentExternalId}${SUBAGENT_EXTERNAL_ID_SEPARATOR}${childId}`;
}

function collapseWhitespace(value) {
  return String(value ?? "").replace(/\s+/g, " ").trim();
}

function summarizeReport(value, max = SUBAGENT_REPORT_SUMMARY_MAX) {
  const trimmed = String(value ?? "").trim();
  if (!trimmed) return null;
  return trimmed.length <= max ? trimmed : `${trimmed.slice(0, max).trim()}...`;
}

function anchorText(title, summary) {
  const head = collapseWhitespace(title) || "子代理任务";
  return summary ? `[委派任务] ${head}\n[汇报结论] ${summary}` : `[委派任务] ${head}`;
}

/**
 * 构造父轮次里的轻量委派锚点 Part。
 * 锚点不复制子代理执行过程，只留任务标题与结论摘要，并把子会话的确定性
 * `external_id` 放进 metadata，后端在入库时算出子会话主键。
 */
function subagentAnchorPart({ childExternalId, spawnAnchor, agentRole, title, status = "running" }) {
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

function parseMetadataObject(part) {
  try {
    const parsed = JSON.parse(part?.metadata_json ?? "{}");
    return parsed && typeof parsed === "object" && !Array.isArray(parsed) ? parsed : {};
  } catch {
    return {};
  }
}

function updateSubagentAnchor(part, patch) {
  if (!part) return;
  const metadata = { ...parseMetadataObject(part), ...patch };
  for (const key of Object.keys(metadata)) {
    if (metadata[key] === null || metadata[key] === undefined) delete metadata[key];
  }
  part.metadata_json = JSON.stringify(metadata);
  part.text = anchorText(metadata.title, metadata.report_summary);
  if (metadata.status) part.status = metadata.status;
}

/** 子代理文件的确定性 external_id：优先子文件内部 sessionId，缺失时回退到父会话派生。 */
function childExternalIdForFile(subFile, parentExternalId) {
  const fromInside = typeof subFile?.sessionId === "string" ? subFile.sessionId.trim() : "";
  if (fromInside) return fromInside;
  return subagentExternalId(parentExternalId, subFile?.id ?? path.basename(subFile?.path ?? "", ".jsonl"));
}

/** 从 `<root>/<parentSessionId>/subagents/*.jsonl` 反推父会话 external_id。 */
function parentExternalIdForChild(childPath) {
  const subagentsDir = path.dirname(childPath);
  if (path.basename(subagentsDir).toLowerCase() !== "subagents") return path.basename(subagentsDir);
  const parentDir = path.dirname(subagentsDir);
  const candidate = path.basename(parentDir);
  const parentFile = path.join(path.dirname(parentDir), `${candidate}.jsonl`);
  if (candidate && existsSync(parentFile)) return candidate;
  return candidate || path.basename(path.dirname(parentDir));
}

function subagentPurpose({ parentExternalId, parentTurnIndex, agentRole, spawnAnchor }) {
  return JSON.stringify(compactObject({
    parent_external_id: parentExternalId ?? null,
    parent_turn_index: parentTurnIndex ?? null,
    agent_role: agentRole ?? null,
    spawn_anchor: spawnAnchor ?? null,
  }));
}

function summarizeChildSession(turns) {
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

function queryWorkbuddyDbTitles(candidateRoots = []) {
  const dbPaths = new Set();
  const defaultDb = path.join(homedir(), ".workbuddy", "workbuddy.db");
  const hasEcological = candidateRoots.some((r) => r.includes(".workbuddy") || r.includes(".codebuddy"));
  if (hasEcological && existsSync(defaultDb)) {
    dbPaths.add(defaultDb);
  }
  for (const root of candidateRoots) {
    const candidate = path.join(root, "workbuddy.db");
    if (existsSync(candidate)) dbPaths.add(candidate);
  }

  const map = new Map();
  for (const dbPath of dbPaths) {
    try {
      const sql = "SELECT id, title, custom_title, cwd FROM sessions WHERE deleted_at IS NULL;";
      let rows = [];
      if (DatabaseSync) {
        let db;
        try {
          db = new DatabaseSync(dbPath, { readOnly: true });
          rows = db.prepare(sql).all();
        } finally {
          if (db) db.close();
        }
      } else {
        const res = spawnSync("sqlite3", ["-json", "-cmd", ".timeout 10000", dbPath, sql], {
          encoding: "utf8",
          maxBuffer: 32 * 1024 * 1024,
        });
        if (res.status === 0 && res.stdout) {
          rows = JSON.parse(res.stdout);
        }
      }
      for (const row of rows) {
        if (row.id && !map.has(row.id)) {
          map.set(row.id, {
            title: row.custom_title || row.title || null,
            projectPath: row.cwd || null,
          });
        }
      }
    } catch {}
  }
  return map;
}

function resolvePrompt(...candidates) {
  for (const c of candidates) {
    if (typeof c === "string" && c.trim().length > 0) return c.trim();
  }
  return "Subagent execution";
}

function extractToolOutputText(rawOutput) {
  if (rawOutput == null) return "";
  if (typeof rawOutput === "string") return rawOutput;
  if (Array.isArray(rawOutput)) {
    return rawOutput
      .map((item) => {
        if (!item) return "";
        if (typeof item === "string") return item;
        const text = item.text || item.content || item.output || "";
        if (typeof text === "string" && text.trim().startsWith("{")) {
          try {
            const parsed = JSON.parse(text);
            if (parsed.type === "present_files_result") {
              const expl = parsed.explanation || parsed.message || "";
              const files = Array.isArray(parsed.files) ? parsed.files.join("\n") : "";
              return [expl, files].filter(Boolean).join("\n");
            }
          } catch {}
        }
        return typeof text === "string" ? text : JSON.stringify(item);
      })
      .filter(Boolean)
      .join("\n");
  }
  if (typeof rawOutput === "object") {
    if (typeof rawOutput.text === "string") return rawOutput.text;
    if (typeof rawOutput.content === "string") return rawOutput.content;
    return JSON.stringify(rawOutput);
  }
  return String(rawOutput);
}

function extractReasoningText(entry) {
  if (!entry) return null;
  if (Array.isArray(entry.rawContent)) {
    const texts = entry.rawContent
      .filter((c) => c && (c.type === "reasoning_text" || c.type === "thinking" || c.text))
      .map((c) => c.text || c.thinking || "")
      .filter(Boolean);
    if (texts.length) return texts.join("\n\n");
  }
  if (Array.isArray(entry.content)) {
    const texts = entry.content
      .filter((c) => c && (c.type === "reasoning" || c.type === "thinking" || c.text))
      .map((c) => c.text || c.thinking || "")
      .filter(Boolean);
    if (texts.length) return texts.join("\n\n");
  }
  if (typeof entry.text === "string" && entry.text.trim()) return entry.text.trim();
  return null;
}

function extractUserContentText(entry) {
  if (!entry) return "";
  if (typeof entry.content === "string") return entry.content;
  if (Array.isArray(entry.content)) {
    return entry.content
      .map((c) => (typeof c === "string" ? c : c?.text || c?.content || ""))
      .join("");
  }
  if (typeof entry.text === "string") return entry.text;
  return "";
}

function extractUserPrompt(text) {
  if (!text || typeof text !== "string") return "";
  const queryMatch = text.match(/<user_query>([\s\S]*?)<\/user_query>/i);
  if (queryMatch) return queryMatch[1].trim();

  let cleaned = text
    .replace(/<system-reminder[\s\S]*?<\/system-reminder>/gi, "")
    .replace(/<user-context[\s\S]*?<\/user-context>/gi, "")
    .replace(/<command-name>[\s\S]*?<\/command-name>/gi, "")
    .replace(/<local-command-stdout>[\s\S]*?<\/local-command-stdout>/gi, "");
  return cleaned.trim();
}

function parseJsonl(text, sessionIdFallback, filePath) {
  const lines = text.trim().split("\n");
  let sessionId = sessionIdFallback;
  let projectPath = null;
  let sessionTitle = null;
  const turns = [];
  let currentTurn = null;
  const pendingToolCalls = new Map();
  const subagentFiles = findSubagentsForSession(filePath, sessionIdFallback);
  let subagentIndex = 0;

  for (const line of lines) {
    if (!line.trim()) continue;
    let entry;
    try {
      entry = JSON.parse(line);
    } catch {
      continue;
    }

    if (entry.sessionId && !sessionId) sessionId = entry.sessionId;
    if (entry.cwd && !projectPath) projectPath = entry.cwd;
    if (entry.type === "summary" && entry.summary && !sessionTitle) {
      sessionTitle = entry.summary;
    }

    if (entry.type === "message" && entry.role === "user") {
      if (entry.providerData?.skipRun === true) continue;
      const rawText = extractUserContentText(entry);
      const prompt = extractUserPrompt(rawText);
      if (!prompt) continue;

      if (currentTurn && currentTurn.parts.length > 0) {
        turns.push(currentTurn);
      }
      currentTurn = {
        external_id: entry.id || `turn-${turns.length}`,
        turn_index: turns.length,
        user_text: prompt,
        title: null,
        started_at: entry.timestamp ? new Date(entry.timestamp).toISOString() : null,
        ended_at: null,
        model: null,
        parts: [
          {
            role: "user",
            kind: "text",
            text: prompt,
            language: null,
            command: null,
            cwd: entry.cwd || null,
            status: null,
            exit_code: null,
            source_execution_id: null,
            metadata_json: null,
          },
        ],
      };
      continue;
    }

    if (!currentTurn) continue;

    if (entry.type === "reasoning") {
      const reasoningText = extractReasoningText(entry);
      if (reasoningText && reasoningText.trim()) {
        currentTurn.parts.push({
          role: "assistant",
          kind: "text",
          text: reasoningText.trim(),
          language: null,
          command: null,
          cwd: entry.cwd || null,
          status: null,
          exit_code: null,
          source_execution_id: null,
          metadata_json: JSON.stringify({ source_type: "reasoning" }),
          content_card: {
            schema_version: 1,
            kind: `${ADAPTER_ID}.reasoning`,
            semantic_role: "reasoning",
            renderer: "markdown",
          },
        });
      }
      if (entry.timestamp) currentTurn.ended_at = new Date(entry.timestamp).toISOString();
      continue;
    }

    if (
      entry.type === "function_call" ||
      (entry.type === "message" && entry.role === "assistant" && Array.isArray(entry.content) && entry.content.some((c) => c?.type === "tool_use"))
    ) {
      const toolUseItem = Array.isArray(entry.content) ? entry.content.find((c) => c?.type === "tool_use") : null;
      const toolName = entry.name || toolUseItem?.name || "tool";
      const callId = entry.callId || entry.id || toolUseItem?.id;
      let args = entry.arguments || toolUseItem?.input;
      if (typeof args === "string") {
        try { args = JSON.parse(args); } catch {}
      }
      pendingToolCalls.set(callId, { toolName, args });

      // Subagent dispatch (Agent tool)
      if (toolName === "Agent") {
        if (subagentFiles.length === 0 && (sessionId || sessionIdFallback)) {
          const rechecked = findSubagentsForSession(filePath, sessionId || sessionIdFallback);
          if (rechecked.length > 0) subagentFiles.push(...rechecked);
        }
        let matchedChildId = null;
        let matchedChildPath = null;
        if (subagentFiles.length > 0) {
          const desc = args?.description || "";
          const p = args?.prompt || "";
          const found = subagentFiles.find((s) => (desc && s.prompt.includes(desc)) || (p && s.prompt.includes(p.slice(0, 30))));
          if (found) {
            matchedChildId = found.id;
            matchedChildPath = found.path;
          } else if (subagentIndex < subagentFiles.length) {
            matchedChildId = subagentFiles[subagentIndex].id;
            matchedChildPath = subagentFiles[subagentIndex].path;
            subagentIndex += 1;
          }
        }
        const parentExternalId = sessionId || sessionIdFallback || path.basename(filePath ?? "", ".jsonl");
        const matchedChild = matchedChildPath
          ? subagentFiles.find((candidate) => candidate.path === matchedChildPath)
          : null;
        // 子文件自带独立 sessionId 时直接采用；否则按 <parent>:subagent:<stem> 确定性派生。
        const childExternalId = matchedChild
          ? childExternalIdForFile(matchedChild, parentExternalId)
          : subagentExternalId(parentExternalId, matchedChildId ?? callId);
        const declaredRole = typeof args?.subagent_type === "string" ? args.subagent_type.trim() : "";
        if (!declaredRole) {
          emit("warning", {
            message: `CodeBuddy subagent ${matchedChildId ?? callId} has no subagent_type; agent_role left empty`,
          });
        }
        const anchorPart = subagentAnchorPart({
          childExternalId,
          spawnAnchor: callId,
          agentRole: declaredRole || null,
          title: args?.description || args?.prompt || args?.subagent_type || "Agent",
          status: "running",
        });
        currentTurn.parts.push(anchorPart);
        pendingToolCalls.set(callId, {
          toolName,
          args,
          matchedChildId,
          matchedChildPath,
          anchorTurnId: currentTurn.external_id,
          anchorPart,
          childExternalId,
          parentExternalId,
        });
        if (entry.timestamp) currentTurn.ended_at = new Date(entry.timestamp).toISOString();
        continue;
      }

      // Write (Create file diff)
      if (toolName === "Write" && args?.path && args?.content != null) {
        const diffText = createUnifiedNewFileDiff(args.path, args.content);
        currentTurn.parts.push({
          role: "tool",
          kind: "file_change",
          text: diffText,
          language: null,
          command: null,
          cwd: entry.cwd || null,
          status: "success",
          exit_code: 0,
          source_execution_id: callId,
          metadata_json: JSON.stringify({ tool_name: toolName, execution_kind: "file_change", file_path: args.path }),
          content_card: {
            schema_version: 1,
            kind: `${ADAPTER_ID}.file-change`,
            semantic_role: "file-change",
            renderer: "diff",
          },
        });
        if (entry.timestamp) currentTurn.ended_at = new Date(entry.timestamp).toISOString();
        continue;
      }

      // Edit (Replace content diff)
      if (toolName === "Edit" && args?.path && args?.old_string != null && args?.new_string != null) {
        const diffText = createUnifiedReplaceDiff(args.path, args.old_string, args.new_string);
        currentTurn.parts.push({
          role: "tool",
          kind: "file_change",
          text: diffText,
          language: null,
          command: null,
          cwd: entry.cwd || null,
          status: "success",
          exit_code: 0,
          source_execution_id: callId,
          metadata_json: JSON.stringify({ tool_name: toolName, execution_kind: "file_change", file_path: args.path }),
          content_card: {
            schema_version: 1,
            kind: `${ADAPTER_ID}.file-change`,
            semantic_role: "file-change",
            renderer: "diff",
          },
        });
        if (entry.timestamp) currentTurn.ended_at = new Date(entry.timestamp).toISOString();
        continue;
      }

      // Ambient Read / Search tools
      const isRead = ["Read", "present_files", "show_widget", "widget_guidelines"].includes(toolName);
      const isSearch = ["Grep", "Glob", "WebSearch"].includes(toolName);
      const executionKind = isRead ? "read" : isSearch ? "search" : null;
      const signal = executionKind ? "ambient" : undefined;

      let command = null;
      let desc = null;
      let kind = "tool";
      let commandLabel = null;
      if (toolName === "Bash" && args?.command) {
        kind = "command";
        command = args.command;
        desc = args.description || args.command;
        const rawDesc = typeof args.description === "string" ? args.description.trim() : null;
        commandLabel = rawDesc || null;
      } else {
        desc = typeof args === "object" ? JSON.stringify(args) : String(args || "");
        const rawDesc = typeof args?.description === "string" ? args.description.trim() : (typeof args?.subagent_type === "string" ? args.subagent_type.trim() : null);
        commandLabel = rawDesc || null;
      }

      currentTurn.parts.push({
        role: "tool",
        kind,
        text: desc,
        language: null,
        command,
        cwd: entry.cwd || null,
        status: null,
        exit_code: null,
        source_execution_id: callId,
        command_label: commandLabel,
        metadata_json: JSON.stringify({ tool_name: toolName, execution_kind: executionKind, signal, file_path: args?.path, command_label: commandLabel }),
        content_card: {
          schema_version: 1,
          kind: kind === "command" ? `${ADAPTER_ID}.command` : `${ADAPTER_ID}.tool`,
          renderer: kind === "command" ? "command" : "plain",
        },
      });
      if (entry.timestamp) currentTurn.ended_at = new Date(entry.timestamp).toISOString();
      continue;
    }

    if (entry.type === "function_call_result" || (entry.type === "message" && entry.role === "tool")) {
      const callId = entry.callId || entry.id;
      const matchedCall = pendingToolCalls.get(callId);
      const matchedTool = matchedCall?.toolName;

      // If matchedCall was Write or Edit, the file change diff was already emitted
      if (matchedTool === "Write" || matchedTool === "Edit") {
        if (entry.timestamp) currentTurn.ended_at = new Date(entry.timestamp).toISOString();
        continue;
      }

      // 子代理派发结果只用于回填锚点摘要；不切轮、不内联、不造续接伪轮次。
      if (matchedTool === "Agent") {
        const outputText = extractToolOutputText(entry.output);
        updateSubagentAnchor(matchedCall.anchorPart, {
          status: entry.status === "failed" ? "failed" : "completed",
          report_summary: summarizeReport(outputText),
        });
        if (entry.timestamp) currentTurn.ended_at = new Date(entry.timestamp).toISOString();
        continue;
      }

      let outputText = extractToolOutputText(entry.output);

      let status = entry.status === "failed" ? "failed" : "success";
      let exitCode = entry.providerData?.toolResult?.rawResponse?.exitCode;

      const isRead = ["Read", "present_files", "show_widget", "widget_guidelines"].includes(matchedTool);
      const isSearch = ["Grep", "Glob", "WebSearch"].includes(matchedTool);
      const executionKind = isRead ? "read" : isSearch ? "search" : null;
      const signal = executionKind ? "ambient" : undefined;

      if (matchedTool === "Bash") {
        if (exitCode == null) {
          const m = outputText.match(/Exit Code:\s*(\d+)/i);
          if (m) exitCode = parseInt(m[1], 10);
        }
        if (exitCode == null) exitCode = (status === "failed" ? 1 : 0);
        status = exitCode === 0 ? "success" : "failed";
        outputText = extractBashOutput(outputText);
      }

      currentTurn.parts.push({
        role: "tool",
        kind: "tool",
        text: outputText,
        language: null,
        command: null,
        cwd: entry.cwd || null,
        status,
        exit_code: exitCode,
        source_execution_id: callId,
        metadata_json: JSON.stringify({
          status,
          exit_code: exitCode,
          execution_kind: executionKind,
          signal,
          file_path: matchedCall?.args?.path,
          tool_name: matchedTool,
        }),
        content_card: {
          schema_version: 1,
          kind: `${ADAPTER_ID}.result`,
          renderer: matchedTool === "Bash" ? "terminal_output" : "plain",
        },
      });
      if (entry.timestamp) currentTurn.ended_at = new Date(entry.timestamp).toISOString();
      continue;
    }

    if (entry.type === "message" && entry.role === "assistant") {
      const items = Array.isArray(entry.content)
        ? entry.content
        : (typeof entry.content === "string" && entry.content.trim()
            ? [{ type: "output_text", text: entry.content }]
            : (typeof entry.text === "string" && entry.text.trim()
                ? [{ type: "output_text", text: entry.text }]
                : []));

      for (const c of items) {
        if (!c) continue;
        if (typeof c === "string") {
          if (c.trim()) {
            currentTurn.parts.push({
              role: "assistant",
              kind: "text",
              text: c.trim(),
              language: null,
              command: null,
              cwd: entry.cwd || null,
              status: null,
              exit_code: null,
              source_execution_id: null,
              metadata_json: null,
              content_card: {
                schema_version: 1,
                kind: `${ADAPTER_ID}.answer`,
                semantic_role: "answer",
                renderer: "markdown",
              },
            });
          }
          continue;
        }

        if (c.type === "reasoning" || c.type === "thinking") {
          const reasoningText = c.text || c.thinking || "";
          if (reasoningText.trim()) {
            currentTurn.parts.push({
              role: "assistant",
              kind: "text",
              text: reasoningText.trim(),
              language: null,
              command: null,
              cwd: entry.cwd || null,
              status: null,
              exit_code: null,
              source_execution_id: null,
              metadata_json: JSON.stringify({ source_type: c.type }),
              content_card: {
                schema_version: 1,
                kind: `${ADAPTER_ID}.reasoning`,
                semantic_role: "reasoning",
                renderer: "markdown",
              },
            });
          }
        } else if (c.type === "text" || c.type === "output_text" || !c.type) {
          const answerText = typeof c.text === "string" ? c.text : (typeof c.content === "string" ? c.content : "");
          if (answerText.trim()) {
            currentTurn.parts.push({
              role: "assistant",
              kind: "text",
              text: answerText,
              language: null,
              command: null,
              cwd: entry.cwd || null,
              status: null,
              exit_code: null,
              source_execution_id: null,
              metadata_json: null,
              content_card: {
                schema_version: 1,
                kind: `${ADAPTER_ID}.answer`,
                semantic_role: "answer",
                renderer: "markdown",
              },
            });
          }
        }
      }
      if (entry.timestamp) currentTurn.ended_at = new Date(entry.timestamp).toISOString();
      if (!currentTurn.model && (entry.providerData?.model || entry.providerData?.requestModelId)) {
        currentTurn.model = entry.providerData.model || entry.providerData.requestModelId;
      }
      continue;
    }
  }

  if (currentTurn && currentTurn.parts.length > 0) {
    turns.push(currentTurn);
  }

  return {
    sessionId,
    projectPath,
    sessionTitle,
    turns,
    isSubagent: isSubagentSessionPath(filePath),
    executionOrigin: isSubagentSessionPath(filePath) ? "subagent" : null,
  };
}

function resolveAllJsonlFiles(options = {}) {
  const roots = resolveCandidateRoots(input.source?.location);
  const seenLocators = new Set();
  const allFiles = [];
  for (const r of roots) {
    for (const f of collectJsonlFiles(r, options)) {
      if (!seenLocators.has(f)) {
        seenLocators.add(f);
        allFiles.push(f);
      }
    }
  }
  return allFiles;
}

const LIST_HEAD_READ_BYTES = 65536;

/**
 * 轻量读取会话文件头部窗口，用于快速抽取 cwd、内部 sessionId 与小文件的轮次存在性，
 * 避免在 list_sessions 阶段对几百个历史文件全量解析。
 */
function readSessionHeaderMeta(filePath, fileSize, maxBytes = LIST_HEAD_READ_BYTES) {
  const readSize = Math.min(fileSize, maxBytes);
  const buffer = Buffer.allocUnsafe(readSize);
  const fd = openSync(filePath, "r");
  let bytesRead = 0;
  try {
    bytesRead = readSync(fd, buffer, 0, readSize, 0);
  } finally {
    closeSync(fd);
  }
  const text = buffer.subarray(0, bytesRead).toString("utf8");
  const lines = text.split("\n");
  // 若文件超过读取窗口，最后一行可能被截断，丢弃截断尾行。
  if (fileSize > maxBytes && lines.length > 1) {
    lines.pop();
  }
  let cwd = null;
  let internalSessionId = null;
  let hasVisibleUserTurn = false;
  let parsedNonEmptyCount = 0;
  for (const raw of lines) {
    if (!raw?.trim()) continue;
    let entry;
    try {
      entry = JSON.parse(raw);
    } catch {
      continue;
    }
    parsedNonEmptyCount += 1;
    if (!cwd && typeof entry.cwd === "string" && entry.cwd.trim()) {
      cwd = entry.cwd.trim();
    }
    if (
      !internalSessionId
      && parsedNonEmptyCount <= 8
      && typeof entry.sessionId === "string"
      && entry.sessionId.trim()
    ) {
      internalSessionId = entry.sessionId.trim();
    }
    if (
      !hasVisibleUserTurn
      && entry.type === "message"
      && entry.role === "user"
      && entry.providerData?.skipRun !== true
    ) {
      const rawText = extractUserContentText(entry);
      if (extractUserPrompt(rawText)) {
        hasVisibleUserTurn = true;
      }
    }
    if (cwd && internalSessionId && hasVisibleUserTurn) break;
  }
  return { cwd, internalSessionId, hasVisibleUserTurn };
}

function listSessions() {
  const allFiles = resolveAllJsonlFiles({ excludeInternalDirs: true });
  const descriptors = [];

  for (const filePath of allFiles) {
    try {
      const stat = statSync(filePath);
      if (stat.size === 0) continue;
      const head = readSessionHeaderMeta(filePath, stat.size);
      if (isInternalExecutionPath(filePath) || isInternalExecutionPath(head.cwd)) continue;
      if (stat.size <= LIST_HEAD_READ_BYTES && !head.hasVisibleUserTurn) continue;

      const isSubagent = isSubagentSessionPath(filePath);
      const sid = path.basename(filePath, ".jsonl");
      // 子代理描述符也必须出现：增量同步靠这份集合给缺失会话打 missing 标记，
      // 漏掉它们会让隐藏子会话每轮都被误判为源已消失。
      const externalId = isSubagent
        ? (head.internalSessionId || subagentExternalId(parentExternalIdForChild(filePath), sid))
        : sid;
      descriptors.push({
        external_id: externalId,
        updated_at: stat.mtime.toISOString(),
        source_locator: filePath,
        version_token: fileVersionToken(filePath),
      });
    } catch {}
  }
  return descriptors;
}

/** 读取子代理文件前若干行里的原生 sessionId；缺失时返回 null。 */
function readInternalSessionId(filePath) {
  try {
    for (const raw of readFileSync(filePath, "utf8").split("\n").slice(0, 8)) {
      if (!raw?.trim()) continue;
      try {
        const value = JSON.parse(raw);
        if (typeof value?.sessionId === "string" && value.sessionId.trim()) return value.sessionId.trim();
      } catch {}
    }
  } catch {}
  return null;
}

/**
 * 用子会话内容回填父轮次锚点：补角色、标题、步骤数与汇报摘要，
 * 并把父轮次序号与派发标识写回子会话的 `execution_purpose`。
 */
function linkChildrenToAnchors(turns, children) {
  if (!children.length) return;
  const byExternalId = new Map(children.map((child) => [child.external_id, child]));
  for (const turn of turns) {
    for (const part of turn.parts ?? []) {
      if (part.kind !== "subagent") continue;
      const meta = parseMetadataObject(part);
      const child = byExternalId.get(meta.child_external_id);
      if (!child) continue;
      const { stepCount, reportSummary } = summarizeChildSession(child.turns);
      // 子代理自己的最终汇报优先于父侧工具回执（后者常是启动回执）。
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

function readSession() {
  const requestedSessionId = input.params?.session_id ?? null;
  const requestedLocator = input.params?.source_locator ? expandPath(input.params.source_locator) : null;
  const sourceLocation = input.source?.location ? expandPath(input.source.location) : null;
  const roots = resolveCandidateRoots(sourceLocation);
  const dbTitles = queryWorkbuddyDbTitles(roots);

  /**
   * 解析一个会话文件：父会话返回 `[父会话, ...它的子代理会话]`，
   * 子代理文件只返回它自己那个隐藏子会话。
   */
  const buildSessionsFromFile = (filePath, { parentExternalId = null, includeChildren = true } = {}) => {
    if (isInternalExecutionPath(filePath)) return [];
    const { text, versionToken } = readStableFile(filePath);
    const sid = path.basename(filePath, ".jsonl");
    const parsed = parseJsonl(text, sid, filePath);
    if (!parsed.turns.length) return [];

    const dbInfo = dbTitles.get(parsed.sessionId || sid);
    const resolvedProjectPath = dbInfo?.projectPath || parsed.projectPath || null;
    if (isInternalExecutionPath(resolvedProjectPath)) return [];
    const isChild = isSubagentSessionPath(filePath);
    const parentId = parentExternalId ?? parentExternalIdForChild(filePath);
    const externalId = isChild
      ? (readInternalSessionId(filePath) || subagentExternalId(parentId, sid))
      : (parsed.sessionId || sid);
    const origin = isChild ? "subagent" : detectClientFlavor(filePath);
    const title = isChild
      ? `[子代理] ${parsed.sessionTitle || sanitizeSessionShortTitle(parsed.turns[0]?.user_text, 24) || sid}`
      : (dbInfo?.title || parsed.sessionTitle || sanitizeSessionShortTitle(parsed.turns[0]?.user_text) || "CodeBuddy 会话");

    // 子代理会话把逐轮执行过程折进 #T1：委派 Prompt 是唯一一次真实提问，
    // 后续 "user" 行在宿主里通常是环境注入/工具回执，不应裂成额外物理轮次。
    const turns = isChild && parsed.turns.length > 0
      ? [{
        ...parsed.turns[0],
        turn_index: 0,
        parts: parsed.turns.flatMap((turn) => turn.parts ?? []),
        ended_at: parsed.turns.at(-1)?.ended_at ?? parsed.turns.at(-1)?.started_at ?? parsed.turns[0].ended_at,
        model: parsed.turns.map((turn) => turn.model).find(Boolean) ?? parsed.turns[0].model,
        turn_kind: undefined,
        agent_role: undefined,
        parent_turn_id: undefined,
      }]
      : parsed.turns;

    const session = {
      external_id: externalId,
      title,
      project_path: dbInfo?.projectPath || parsed.projectPath || null,
      started_at: parsed.turns[0]?.started_at ?? null,
      updated_at: parsed.turns.at(-1)?.ended_at ?? parsed.turns.at(-1)?.started_at ?? null,
      source_locator: filePath,
      source_fingerprint: versionToken,
      execution_origin: origin,
      execution_purpose: isChild
        ? subagentPurpose({ parentExternalId: parentId, agentRole: null, spawnAnchor: null })
        : origin,
      user_visible: !isChild,
      turns,
    };

    const children = [];
    if (!isChild && includeChildren) {
      for (const subFile of findSubagentsForSession(filePath, externalId)) {
        for (const child of buildSessionsFromFile(subFile.path, {
          parentExternalId: externalId,
          includeChildren: false,
        })) {
          if (!children.some((entry) => entry.external_id === child.external_id)) children.push(child);
        }
      }
      linkChildrenToAnchors(session.turns, children);
    }
    return [session, ...children].map((entry) => normalizeSessionPayload(entry));
  };

  // 1. 指定了 source_locator：直连定位解析
  if (requestedLocator && existsSync(requestedLocator)) {
    return buildSessionsFromFile(requestedLocator);
  }

  // 2. sourceLocation 本身是一个已存在的 .jsonl 文件
  if (sourceLocation && existsSync(sourceLocation)) {
    try {
      const stat = statSync(sourceLocation);
      if (stat.isFile() && sourceLocation.endsWith(".jsonl")) {
        return buildSessionsFromFile(sourceLocation);
      }
    } catch {}
  }

  // 3. 指定 session_id：在候选根目录下快速探测
  if (requestedSessionId) {
    for (const r of roots) {
      const directCandidates = [
        path.join(r, `${requestedSessionId}.jsonl`),
        path.join(r, "projects", `${requestedSessionId}.jsonl`),
      ];
      for (const candidate of directCandidates) {
        if (existsSync(candidate)) return buildSessionsFromFile(candidate);
      }
    }
  }

  // 4. 全量扫描：父子会话都产出，按 external_id 去重
  const allFiles = resolveAllJsonlFiles({ excludeInternalDirs: true });
  const sessions = [];
  const seen = new Set();
  for (const filePath of allFiles) {
    if (requestedSessionId && path.basename(filePath, ".jsonl") !== String(requestedSessionId)) {
      continue;
    }
    for (const session of buildSessionsFromFile(filePath, {
      includeChildren: !isSubagentSessionPath(filePath),
    })) {
      if (seen.has(session.external_id)) continue;
      seen.add(session.external_id);
      sessions.push(session);
    }
  }
  return sessions;
}

function readUsage() {
  const allFiles = resolveAllJsonlFiles();
  const cursorRaw = input.params?.cursor;
  let cursor = null;
  if (cursorRaw) {
    try {
      cursor = typeof cursorRaw === "string" ? JSON.parse(cursorRaw) : cursorRaw;
    } catch {}
  }
  const cursorMtime = cursor?.last_mtime ? Number(cursor.last_mtime) : 0;
  const processedFiles = new Set(cursor?.processed_files || []);

  let maxMtime = cursorMtime;
  let eventCount = 0;
  const newProcessedFiles = [];

  for (const filePath of allFiles) {
    try {
      const stat = statSync(filePath);
      const mtimeMs = stat.mtimeMs;
      if (mtimeMs > maxMtime) maxMtime = mtimeMs;
      if (cursorMtime > 0 && mtimeMs <= cursorMtime && processedFiles.has(filePath)) {
        newProcessedFiles.push(filePath);
        continue;
      }

      const sessionId = path.basename(filePath, ".jsonl");
      const text = readFileSync(filePath, "utf8");
      const lines = text.split("\n");

      let lineIdx = 0;
      for (const line of lines) {
        lineIdx++;
        if (!line.trim()) continue;
        let p;
        try { p = JSON.parse(line); } catch { continue; }

        const usage = p.message?.usage || p.usage || p.providerData?.rawUsage;
        if (!usage) continue;

        const inputTokens = Number(usage.input_tokens || usage.prompt_tokens || 0);
        const outputTokens = Number(usage.output_tokens || usage.completion_tokens || 0);
        const cacheReadTokens = Number(usage.cache_read_input_tokens || usage.prompt_cache_hit_tokens || 0);
        const cacheWriteTokens = Number(usage.cache_creation_input_tokens || usage.cache_write_tokens || 0);
        const reasoningTokens = Number(usage.reasoning_tokens || usage.completion_thinking_tokens || 0);
        const totalTokens = Number(usage.total_tokens || (inputTokens + outputTokens));

        if (totalTokens <= 0) continue;

        const eventId = String(p.id || `${sessionId}-${lineIdx}`);
        const timestamp = p.timestamp ? new Date(p.timestamp).toISOString() : stat.mtime.toISOString();
        const modelStr = String(p.providerData?.model || p.providerData?.requestModelName || p.model || "codebuddy-model");

        const event = {
          external_event_id: eventId,
          session_id: sessionId,
          turn_id: null,
          logical_request_id: eventId,
          attempt_index: 0,
          timestamp,
          provider: "tencent",
          model: modelStr,
          input_tokens: inputTokens,
          output_tokens: outputTokens,
          cache_read_tokens: cacheReadTokens,
          cache_write_tokens: cacheWriteTokens,
          reasoning_tokens: reasoningTokens,
          total_tokens: totalTokens,
          status: "success",
          currency: null,
          cost: null,
          metadata: {
            line: lineIdx,
            file: path.basename(filePath),
          },
        };
        emit("usage_event", { usage_event: event });
        eventCount++;
      }
      newProcessedFiles.push(filePath);
    } catch {}
  }

  emit("complete", {
    item: {
      snapshot_complete: true,
      usage_event_count: eventCount,
      next_cursor: JSON.stringify({
        last_mtime: maxMtime,
        processed_files: newProcessedFiles.slice(-2000),
      }),
      decoder_profile: "codebuddy-transcript-v1",
      diagnostics: [],
    },
  });
}

try {
  if (input.method === "project_command_parts") {
    const projections = projectCommandParts(input.params?.parts ?? input.params?.command_parts);
    for (const projection of projections) emit("item", { item: { kind: "command_projection", ...projection } });
    emit("complete", { item: { projection_count: projections.length, projector_version: SHELL_PROJECTOR_VERSION } });
  } else if (input.method === "probe") {
    emit("complete", { item: { session_count: 0 } });
  } else if (input.method === "list_sessions") {
    emitProgress({ stage: "reading", operation: "list_sessions" });
    const descriptors = listSessions();
    for (let i = 0; i < descriptors.length; i += 1) {
      const descriptor = descriptors[i];
      if (i === 0 || i === descriptors.length - 1 || (i + 1) % 10 === 0) {
        emitProgress({
          stage: "reading",
          operation: "list_sessions",
          current: i + 1,
          total: descriptors.length,
          path: descriptor.external_id,
        });
      }
      emit("item", { item: { kind: "session_descriptor", ...descriptor } });
    }
    emit("complete", { item: { session_count: descriptors.length, snapshot_complete: true } });
  } else if (input.method === "read_session") {
    emitProgress({ stage: "reading", operation: "read_session" });
    const sessions = readSession();
    for (let i = 0; i < sessions.length; i += 1) {
      const session = sessions[i];
      emitProgress({
        stage: "reading",
        operation: "read_session",
        current: i + 1,
        total: sessions.length,
        path: session.external_id,
      });
      emit("item", { item: { kind: "session", session } });
    }
    emit("complete", { item: { session_count: sessions.length } });
  } else if (input.method === "read_usage") {
    emitProgress({ stage: "reading", operation: "read_usage" });
    readUsage();
  } else {
    fail(`unsupported method: ${input.method}`);
  }
} catch (error) {
  fail(error);
}
