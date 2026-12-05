import { createHash } from "node:crypto";
import { existsSync, statSync } from "node:fs";

/** 标识当前 Codex 内容卡片的 Schema 版本号，用于增量 Token 生成与缓存失效判定 */
export const CONTENT_CARD_SCHEMA_VERSION = "codex-content-cards-v20";

/**
 * 向标准输出 (stdout) 逐行写出 JSON 格式的 IPC 通信事件，供 Rust 父进程读取
 * @param {string} type - 事件类型 ("item" | "complete" | "error")
 * @param {object} [payload={}] - 伴随事件发送的数据载荷
 */
export function emit(type, payload = {}) {
  process.stdout.write(`${JSON.stringify({ type, ...payload })}\n`);
}

/**
 * 当遇到严重错误时，向 Rust 发送 "error" 事件，并发送 "complete" 事件闭合流
 * @param {string} message - 错误描述信息
 */
export function fail(message) {
  emit("error", { message });
  emit("complete", { item: {} });
}

/**
 * 向标准输出写出可选的结构化 progress 进度事件
 * @param {object} [progress={}]
 */
export function emitProgress(progress = {}) {
  const p = {
    stage: progress.stage ?? "reading",
    operation: progress.operation ?? "scanning",
    worker: progress.worker ?? process.env.ASSETIWEAVE_WORKER_ID ?? undefined,
    path: progress.path,
    current: progress.current,
    total: progress.total,
  };
  emit("progress", {
    ...p,
    progress: p,
  });
}

/**
 * 计算输入文本的 SHA-256 哈希散列值 (HEX 编码)
 * @param {string} text - 输入文本
 * @returns {string} 64 位 16 进制 SHA-256 字符串
 */
export function sha256(text) {
  return createHash("sha256").update(text).digest("hex");
}

/**
 * 根据文件路径列表、更新时间戳、文件大小及 mtime 生成强类型增量版本 Token，用于快照对比
 * @param {Array<string>} filePaths - JSONL 文件的绝对路径列表
 * @param {string|null} [updatedAt=null] - 数据库记录的更新时间
 * @returns {string} SHA-256 版本 Token 字符串
 */
export function filesVersionToken(filePaths, updatedAt = null) {
  const parts = [CONTENT_CARD_SCHEMA_VERSION, updatedAt ?? ""];
  for (const filePath of filePaths) {
    if (existsSync(filePath)) {
      const stat = statSync(filePath);
      parts.push(filePath, String(stat.size), String(stat.mtimeMs));
    }
  }
  return sha256(parts.join("\0"));
}

export function fileVersionToken(filePath, updatedAt = null) {
  return filesVersionToken([filePath], updatedAt);
}

/**
 * 构造包含 `content_card` 元数据的标准 JSON 格式字符串
 * @param {object} contentCard - 内容卡片定义属性对象
 * @param {object} [extra={}] - 附加的扩展元数据字段
 * @returns {string} 序列化后的 JSON 字符串
 */
export function metadata(contentCard, extra = {}) {
  return JSON.stringify({
    ...(extra && typeof extra === "object" && !Array.isArray(extra) ? extra : {}),
    content_card: contentCard,
  });
}

/**
 * 剔除对象中所有值为 null、undefined 或空字符串的冗余字段
 * @param {object} value - 原始键值对对象
 * @returns {object} 精简后的对象
 */
export function compactObject(value) {
  return Object.fromEntries(
    Object.entries(value).filter(([, entry]) => entry !== null && entry !== undefined && entry !== ""),
  );
}

/**
 * 提取载荷中精简的根级元数据字段，避免包含臃肿的 Tool 复杂 Body
 * @param {object} value - 原始 Payload 对象
 * @returns {object} 精简后的属性字典对象
 */
export function smallMetadata(value) {
  if (!value || typeof value !== "object") return {};
  return compactObject({
    source_type: value.type,
    name: value.name,
    tool: value.tool ?? value.tool_name ?? value.toolName,
    call_id: value.call_id ?? value.callID,
  });
}

/**
 * 提取 Tool 执行调用的唯一 Execution ID 标志符，供前端对齐 Command 指令卡片与 Result 结果卡片
 * @param {object} value - 原始 Payload 对象
 * @returns {string|null} 提取出的 ID 或 null
 */
export function sourceExecutionId(value) {
  if (!value || typeof value !== "object") return null;
  const candidate = value.call_id ?? value.callID ?? value.tool_use_id ?? value.toolUseID;
  return typeof candidate === "string" && candidate.trim() ? candidate.trim() : null;
}

export function collapseWhitespace(text) {
  return String(text ?? "").replace(/\s+/g, " ").trim();
}
