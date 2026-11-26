import {
  contentText,
  javascriptStringField,
  parseJsonValue,
  valueAsDisplayString,
  valueAsString,
} from "../lib/json-text.mjs";

/**
 * 直接从对象的指定候选字段列表中获取非空字符串
 * @param {object} value - 目标对象
 * @param {Array<string>} names - 字段候选名数组
 * @returns {string|null} 匹配到的字符串或 null
 */
export function directStringField(value, names) {
  if (!value || typeof value !== "object") return null;
  for (const name of names) {
    const text = valueAsString(value[name]);
    if (text?.trim()) return text;
  }
  return null;
}

/**
 * 递归多层级搜索嵌套 JSON 对象或代码中的字符串属性字段 (如 `command`, `cmd`, `shell_command`)
 * @param {unknown} value - 输入的原始 Payload 或文本
 * @param {Array<string>} names - 候选字段名列表
 * @param {number} [depth=0] - 递归搜索深度
 * @returns {string|null} 搜索到的字符串或 null
 */
export function nestedStringField(value, names, depth = 0) {
  if (depth > 6 || !value) return null;
  if (typeof value === "string") {
    const parsed = parseJsonValue(value);
    if (parsed) {
      const nested = nestedStringField(parsed, names, depth + 1);
      if (nested) return nested;
    }
    return javascriptStringField(value, names);
  }
  if (typeof value !== "object") return null;
  const direct = directStringField(value, names);
  if (direct) return direct;
  for (const key of ["arguments", "args"]) {
    const child = value[key];
    if (child == null) continue;
    const parsed = parseJsonValue(child);
    const nested = nestedStringField(parsed ?? child, names, depth + 1);
    if (nested) return nested;
  }
  for (const key of ["action", "input", "tool_input", "toolInput", "state", "request", "params", "parameters"]) {
    const nested = nestedStringField(value[key], names, depth + 1);
    if (nested) return nested;
  }
  return null;
}

/**
 * 递归搜索嵌套 JSON 对象中的整型数值字段 (如 `exit_code`, `code`, `status`)
 * @param {unknown} value - 输入的原始 Payload 或文本
 * @param {Array<string>} names - 候选字段名列表
 * @param {number} [depth=0] - 递归深度
 * @returns {number|null} 搜索到的整数或 null
 */
export function nestedIntegerField(value, names, depth = 0) {
  if (depth > 6 || !value || typeof value !== "object") return null;
  for (const name of names) {
    const child = value[name];
    if (Number.isInteger(child)) return child;
    if (typeof child === "string" && /^-?\d+$/.test(child.trim())) return Number(child);
  }
  for (const key of ["arguments", "args"]) {
    const child = value[key];
    if (child == null) continue;
    const parsed = parseJsonValue(child);
    const nested = nestedIntegerField(parsed ?? child, names, depth + 1);
    if (nested != null) return nested;
  }
  for (const key of ["action", "input", "tool_input", "toolInput", "state", "request", "params", "parameters"]) {
    const nested = nestedIntegerField(value[key], names, depth + 1);
    if (nested != null) return nested;
  }
  return null;
}

/** 从 Payload 提取命令行指令字符串 */
export function commandFromPayload(payload) {
  return nestedStringField(payload, ["command", "cmd", "shell_command"]);
}

/** 从 Payload 提取工作目录 (CWD) 绝对路径 */
export function cwdFromPayload(payload) {
  return nestedStringField(payload, ["cwd", "workdir", "working_directory", "workingDirectory"]);
}

/** 从 Payload 提取执行状态 (status / state) */
export function statusFromPayload(payload) {
  return nestedStringField(payload, ["status", "state"]);
}

/** 从 Payload 提取退出代码 (exit_code) */
export function exitCodeFromPayload(payload) {
  return nestedIntegerField(payload, ["exit_code", "exitCode", "code"]);
}

/** 从 Payload 提取工具输出文本 */
export function outputTextFromPayload(payload) {
  return (
    contentText(payload?.content) ||
    valueAsDisplayString(payload?.output) ||
    valueAsDisplayString(payload?.result) ||
    ""
  );
}

/** 从 Payload 提取工具名称 (tool / name) */
export function toolNameFromPayload(payload) {
  return directStringField(payload, ["name", "tool_name", "toolName", "tool"]);
}

/** 判断 Payload 是否代表 Tool 的返回结果 (Result) */
export function isToolResultPayload(payload) {
  const type = String(payload?.type ?? "").toLowerCase();
  return (
    type.includes("output") ||
    type.includes("result") ||
    payload?.output != null ||
    payload?.result != null
  );
}

/** 获取 Tool 的格式化展示文本；无真实可执行内容则返回空字符串，避免产生空壳卡片 */
export function toolDisplayText(payload, content) {
  const text = String(content ?? "").trim();
  if (text) return text;
  return "";
}
