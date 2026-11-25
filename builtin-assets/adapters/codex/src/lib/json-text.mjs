/**
 * 从多种数据结构中提取纯文本字符串内容 (如 ChatGPT/Codex 的 content 数组结构)
 * @param {string|Array<object|string>|null} content - 消息文本或内容节点数组
 * @returns {string} 提取到的纯文本
 */
export function contentText(content) {
  if (typeof content === "string") return content;
  if (!Array.isArray(content)) return "";
  return content
    .map((item) => {
      if (typeof item === "string") return item;
      return item?.text ?? item?.content ?? "";
    })
    .filter(Boolean)
    .join("\n\n");
}

/**
 * 安全地尝试解析 JSON 文本；若失败或非对象/数组类型则返回 null
 * @param {unknown} value - 待解析的输入对象或文本
 * @returns {object|Array|null} 解析出的 JSON 结构或 null
 */
export function parseJsonValue(value) {
  if (typeof value !== "string") return null;
  const text = value.trim();
  if (!text.startsWith("{") && !text.startsWith("[")) return null;
  try {
    return JSON.parse(text);
  } catch {
    return null;
  }
}

/**
 * 将标量值 (String/Number/Boolean) 转为标准字符串
 * @param {unknown} value - 输入值
 * @returns {string|null} 转换后的字符串或 null
 */
export function valueAsString(value) {
  if (typeof value === "string") return value;
  if (typeof value === "number" || typeof value === "boolean") return String(value);
  return null;
}

/**
 * 将包含对象在内的任何值转换为展示用的字符串 (对象会被序列化为 JSON)
 * @param {unknown} value - 输入值
 * @returns {string|null} 格式化后的展示文本
 */
export function valueAsDisplayString(value) {
  if (typeof value === "string") return value;
  if (typeof value === "number" || typeof value === "boolean") return String(value);
  if (value && typeof value === "object") return JSON.stringify(value);
  return null;
}

export function decodeJsStringAt(source, quoteIndex) {
  const quote = source[quoteIndex];
  if (quote !== "\"" && quote !== "'" && quote !== "`") return null;
  let i = quoteIndex + 1;
  let out = "";
  while (i < source.length) {
    const ch = source[i];
    if (ch === "\\") {
      const next = source[i + 1];
      if (next === undefined) break;
      if (next === "n") out += "\n";
      else if (next === "r") out += "\r";
      else if (next === "t") out += "\t";
      else if (next === "0") out += "\0";
      else out += next;
      i += 2;
      continue;
    }
    if (quote === "`" && ch === "$" && source[i + 1] === "{") {
      return null;
    }
    if (ch === quote) {
      return { value: out, endIndex: i + 1 };
    }
    out += ch;
    i += 1;
  }
  return null;
}

export function collectJavascriptStringFields(value, names) {
  const source = String(value ?? "");
  const results = [];
  for (const name of names) {
    const escapedName = name.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
    const propertyName = `(?:${escapedName}|\"${escapedName}\"|'${escapedName}')`;
    const regex = new RegExp(`(?:^|[,{\\s])${propertyName}\\s*:\\s*(?=[\"'\`])`, "g");
    let match;
    while ((match = regex.exec(source)) !== null) {
      const startIndex = match.index + match[0].length;
      const decoded = decodeJsStringAt(source, startIndex);
      if (decoded && decoded.value.trim()) {
        results.push(decoded.value);
      }
      regex.lastIndex = decoded ? decoded.endIndex : startIndex + 1;
    }
  }
  return results;
}

/**
 * 从类似 JavaScript 代码片段的字符串中，提取指定名称的字符串属性值（支持双引号、单引号与静态模板字符串）
 * @param {unknown} value - 原始文本或代码段
 * @param {Array<string>} names - 欲提取的字段属性名数组
 * @returns {string|null} 提取到的字符串或 null
 */
export function javascriptStringField(value, names) {
  const matches = collectJavascriptStringFields(value, names);
  return matches.length > 0 ? matches[0] : null;
}

/**
 * 从 XML 文本段落中提取指定标签名内的文本内容
 * @param {string} value - XML 片段
 * @param {string} tag - 欲匹配的 XML 标签名
 * @returns {string|null} 解码后的属性文本或 null
 */
export function xmlTagValue(value, tag) {
  const match = String(value ?? "").match(new RegExp(`<${tag}>([\\s\\S]*?)<\\/${tag}>`, "i"));
  return match ? decodeXmlText(match[1]).trim() || null : null;
}

/**
 * 解码 XML 实体字符 (如 &lt;, &gt;, &quot; 等)
 * @param {string} value - 带有实体的 XML 字符串
 * @returns {string} 解码后的纯文本
 */
export function decodeXmlText(value) {
  return String(value ?? "")
    .replaceAll("&lt;", "<")
    .replaceAll("&gt;", ">")
    .replaceAll("&quot;", '"')
    .replaceAll("&#39;", "'")
    .replaceAll("&amp;", "&");
}
