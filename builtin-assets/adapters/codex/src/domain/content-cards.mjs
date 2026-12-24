import {
  captureRawCommands,
  compactAmbientActions,
  mergeInterruptedTurns,
  normalizeSessionPayload,
} from "../../payload-policy.mjs";
import { pruneEmptyTurns } from "../../protocol-frames/index.mjs";
import { compactObject, metadata } from "../lib/protocol.mjs";
import { convergePlanChecklistParts } from "./plan-convergence.mjs";

/**
 * 深度解包并提取 Tool 执行输出文本内容，处理 JSON 转义或嵌套数组结构
 * @param {unknown} value - 输入的原始输出数据
 * @param {number} [depth=0] - 递归深度
 * @returns {string} 提取到的纯文本
 */
export function executionTextValue(value, depth = 0) {
  if (value == null || depth > 6) return "";
  if (typeof value === "string") {
    const source = value.trim();
    if (/^[\[{\"]/.test(source)) {
      try {
        return executionTextValue(JSON.parse(source), depth + 1);
      } catch {
        // 普通终端行可能以括号开头，异常时保留原始文本
      }
    }
    return value;
  }
  if (typeof value === "number" || typeof value === "boolean") return String(value);
  if (Array.isArray(value)) {
    const structuredFragments = value.length > 0 && value.every((entry) => (
      entry && typeof entry === "object" && !Array.isArray(entry)
      && ["stdout", "stderr", "output", "result", "content", "text", "message"].some((key) => key in entry)
    ));
    if (!structuredFragments) return JSON.stringify(value, null, 2);
    return value.map((entry) => executionTextValue(entry, depth + 1)).filter(Boolean).reduce(
      (text, fragment) => !text || text.endsWith("\n") || fragment.startsWith("\n")
        ? text + fragment
        : `${text}\n${fragment}`,
      "",
    );
  }
  if (typeof value === "object") {
    const streams = [value.stdout, value.stderr]
      .map((entry) => executionTextValue(entry, depth + 1))
      .filter((entry) => entry.trim());
    if (streams.length) return streams.join("\n");
    for (const key of ["output", "result", "content", "text", "message"]) {
      if (value[key] != null) return executionTextValue(value[key], depth + 1);
    }
    return JSON.stringify(value, null, 2);
  }
  return String(value);
}

/**
 * 清理 ANSI 颜色控制字符、\r 回车符以及零宽不可见字符
 * @param {unknown} value - 输入终端文本
 * @returns {string} 清洗后的文本
 */
export function normalizeTerminalText(value) {
  return String(value ?? "")
    .replace(/\r\n/g, "\n")
    .replace(/\u001B\][^\u0007]*(?:\u0007|\u001B\\)/g, "")
    .replace(/\u001B\[[0-?]*[ -/]*[@-~]/g, "")
    .replace(/[\u0000\u0008\u000B\u000C\u000E-\u001F\u007F]/g, "")
    .split("\n")
    .map((line) => (line.includes("\r") ? line.slice(line.lastIndexOf("\r") + 1) : line).trimEnd())
    .join("\n")
    .trim()
    .replace(/\n{3,}/g, "\n\n");
}

/**
 * 剥离包装在终端输出外层的日志元数据 Header ("Created At: ...", "Wall time: ...")
 * @param {unknown} value - 带有 Header 外壳的原始终端文本
 * @returns {string} 剥离 Header 后的纯净输出
 */
export function stripExecutionEnvelope(value) {
  const lines = String(value ?? "").split("\n");
  const header = /^(?:Created At:.*|Completed At:.*|Script completed(?: successfully)?(?: in .*)?|Script running with cell ID\b.*|Wall time\b.*|Chunk ID:.*|Process exited with code\b.*|Original token count:.*|The command completed successfully\.?|(?:Final |Original |Command )?Output:)$/i;
  let cursor = 0;
  let matched = false;
  while (cursor < lines.length) {
    const line = lines[cursor].trim();
    if (header.test(line)) {
      matched = true;
      cursor += 1;
    } else if (matched && !line) {
      cursor += 1;
    } else {
      break;
    }
  }
  return matched ? normalizeTerminalText(lines.slice(cursor).join("\n")) : value;
}

/**
 * 格式化与规范化执行结果文本
 * @param {unknown} value - 原始结果文本
 * @returns {string} 格式化后的文本
 */
export function normalizeExecutionResultText(value) {
  const withoutEnvelope = stripExecutionEnvelope(normalizeTerminalText(executionTextValue(value)));
  return normalizeTerminalText(executionTextValue(withoutEnvelope));
}

/**
 * 格式化与规范化命令行指令文本
 * @param {unknown} value - 原始指令文本
 * @returns {string} 规范化后的指令字符串
 */
export function normalizeExecutionCommandText(value) {
  const source = String(value ?? "").trim();
  if (/^[{\"]/.test(source)) {
    try {
      const parsed = JSON.parse(source);
      if (typeof parsed === "string") return normalizeTerminalText(parsed);
      if (parsed && typeof parsed === "object") {
        const command = parsed.command ?? parsed.cmd ?? parsed.shell_command;
        if (typeof command === "string") return normalizeTerminalText(command);
      }
    } catch {
      // 保留类似 JSON 的命令语法
    }
  }
  return normalizeTerminalText(value);
}

/**
 * 提取结构化卡片类型名称
 * @param {object} part - Part 节点
 * @param {object} legacyCard - 兼容的旧版卡片对象
 * @returns {string|null} 卡片类型名称或 null
 */
export function structuredCardType(part, legacyCard) {
  if (typeof legacyCard?.type === "string") return legacyCard.type;
  const kind = part?.content_card?.kind;
  return typeof kind === "string" ? kind.slice(kind.lastIndexOf(".") + 1) : null;
}

export function flushCodexAmbientBatch(batch, out) {
  if (batch.length === 0) return;
  if (batch.length === 1) {
    out.push(batch[0]);
    batch.length = 0;
    return;
  }
  const lines = batch
    .flatMap((part) => String(part.text ?? "").split(/\r?\n/))
    .map((line) => line.trim())
    .filter(Boolean);
  out.push({
    role: "tool",
    kind: "tool",
    text: lines.join("\n"),
    language: null,
    command: null,
    cwd: null,
    status: null,
    exit_code: null,
    source_execution_id: null,
    content_card: {
      schema_version: 1,
      kind: "codex.ambient",
      semantic_role: "ambient",
      renderer: "compact_action",
    },
    metadata_json: metadata(
      compactObject({
        type: "ambient",
        format: "plain",
        signal: "ambient",
        batch_count: lines.length,
      }),
      {
        signal: "ambient",
        batch_count: lines.length,
      },
    ),
  });
  batch.length = 0;
}

export function compactTurnAmbientParts(turn) {
  if (!Array.isArray(turn?.parts) || turn.parts.length <= 1) return;
  const compacted = [];
  const batch = [];
  for (const part of turn.parts) {
    const isAmbient = part?.content_card?.kind === "codex.ambient" || part?.content_card?.semantic_role === "ambient";
    if (isAmbient) {
      batch.push(part);
    } else {
      flushCodexAmbientBatch(batch, compacted);
      compacted.push(part);
    }
  }
  flushCodexAmbientBatch(batch, compacted);
  turn.parts = compacted;
}

/**
 * 【结构化卡片终结映射】：
 * 1. 遍历 Session 全部 Part 节点，清洗 result 与 command 中的控制符与冗余 Header；
 * 2. 补全 `content_card: { schema_version: 1, kind: "codex.xxx", renderer: "..." }` 卡片属性；
 * 3. 最终通过 `normalizeSessionPayload` 策略清洗并导出。
 *
 * @param {object} session - 输入的 Session
 * @returns {object} 契约归一化后的 Session
 */
export function finalizeStructuredContentCards(session) {
  mergeInterruptedTurns(session, { adapterPrefix: "codex" });
  pruneEmptyTurns(session);
  for (const turn of Array.isArray(session?.turns) ? session.turns : []) {
    for (const part of Array.isArray(turn?.parts) ? turn.parts : []) {
      const metadataValue = parseStructuredMetadata(part.metadata_json);
      const legacyCard = metadataValue.content_card ?? metadataValue.contentCard;
      const cardType = structuredCardType(part, legacyCard);
      if (cardType === "result" && typeof part.text === "string") {
        part.text = normalizeExecutionResultText(part.text) || null;
      } else if (cardType === "command") {
        const field = typeof part.command === "string" ? "command" : typeof part.text === "string" ? "text" : null;
        if (field) part[field] = normalizeExecutionCommandText(part[field]) || null;
      }
      if (!part.content_card && legacyCard && typeof legacyCard === "object" && typeof legacyCard.type === "string") {
        part.content_card = {
          schema_version: 1,
          kind: `codex.${legacyCard.type}`,
          renderer: structuredCardRenderer(legacyCard),
        };
      }
      delete metadataValue.content_card;
      delete metadataValue.contentCard;
      part.metadata_json = Object.keys(metadataValue).length > 0 ? JSON.stringify(metadataValue) : null;
    }
  }
  convergePlanChecklistParts(session);
  const rawCommands = captureRawCommands(session);
  const normalized = normalizeSessionPayload(session);
  return compactAmbientActions(normalized, { adapterPrefix: "codex", rawCommands });
}

/**
 * 解析元数据 JSON 对象
 * @param {unknown} value - JSON 字符串或对象
 * @returns {object} 解析出的元数据对象
 */
export function parseStructuredMetadata(value) {
  if (!value) return {};
  if (typeof value === "object" && !Array.isArray(value)) return { ...value };
  try {
    const parsed = JSON.parse(value);
    return parsed && typeof parsed === "object" && !Array.isArray(parsed) ? { ...parsed } : {};
  } catch {
    return {};
  }
}

/**
 * 映射卡片对应的前端渲染器 (Renderer) 标识符 (如 code, command, terminal_output, path, markdown 等)
 * @param {object} card - 卡片对象
 * @returns {string} 渲染器标识字符串
 */
export function structuredCardRenderer(card) {
  if (card.type === "code") return "code";
  if (card.type === "command") return "command";
  if (card.type === "result") {
    return ["markdown", "json"].includes(card.format) ? card.format : "terminal_output";
  }
  if (["markdown", "plain", "json"].includes(card.format)) return card.format;
  if (card.type === "answer") return "markdown";
  if (card.type === "plan") return "markdown";
  if (card.type === "skill") return "path";
  if (card.type === "skill-content") return "markdown";
  return "plain";
}
