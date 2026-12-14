/**
 * @file CodeBuddy 轮次起始 Prompt 的宿主外壳剥离与纯系统触发轮识别。
 *
 * 本模块完全自包含：不依赖任何跨适配器共享 XML 框架，只服务于 CodeBuddy。
 * 形态 A：外层拼接了已知宿主上下文标签、内层仍是真实人类输入 → 剥壳保留正文。
 * 形态 B：整条去空白后只由已知系统根标签构成、标签外无自然语言正文 → 系统触发轮。
 */

/** 形态 A 可剥离的外层包装标签（大小写不敏感）。 */
const ENVELOPE_WRAPPER_TAGS = [
  "system-reminder",
  "user-context",
  "t3_code_instructions",
  "t3_code_orchestration_instructions",
  "runtime_info",
  "ADDITIONAL_METADATA",
  "USER_SETTINGS_CHANGE",
  "ide_opened_file",
  "ide_selection",
];

/** 形态 B 的纯系统根标签白名单（小写）。 */
const SYSTEM_ROOT_TAGS = new Set([
  "system-reminder",
  "task-notification",
  "subagent_notification",
  "teammate-message",
  "command-message",
  "command-name",
  "local-command-stdout",
  "local-command-caveat",
  "system_message",
  "context_summary",
  "conversation_history_summary",
  "environment_context",
]);

const REQUEST_TAGS = ["user_request", "user_query"];
const OPEN_AT_START = /^<([A-Za-z][A-Za-z0-9_.:-]*)(?:\s+(?:"[^"]*"|'[^']*'|[^>"'])*?)?(\/?)>/;
const ANY_TAG = /<\/?([A-Za-z][A-Za-z0-9_.:-]*)(?:\s+(?:"[^"]*"|'[^']*'|[^>"'])*?)?\/?>/g;

function escapeRegExp(value) {
  return value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

function collapse(text) {
  return String(text ?? "")
    .replace(/[ \t]+\n/g, "\n")
    .replace(/\n{3,}/g, "\n\n")
    .trim();
}

function findClosingEnd(text, tagName, afterOpenPos) {
  const sameTag = new RegExp(`<(\\/?)${escapeRegExp(tagName)}(?:\\s+(?:"[^"]*"|'[^']*'|[^>"'])*?)?(\\/?)>`, "gi");
  sameTag.lastIndex = afterOpenPos;
  let depth = 1;
  let match;
  while ((match = sameTag.exec(text))) {
    if (match[1]) {
      depth -= 1;
      if (depth === 0) return sameTag.lastIndex;
    } else if (!match[2]) {
      depth += 1;
    }
  }
  return -1;
}

/** 按已知标签集合整块剥离包装壳（支持同名嵌套，忽略内文泛型尖括号）。 */
function stripKnownTagBlocks(text, tagNames) {
  const allowed = new Set(Array.from(tagNames, (tag) => tag.toLowerCase()));
  const removed = [];
  let kept = "";
  let pos = 0;
  ANY_TAG.lastIndex = 0;
  let match;
  while ((match = ANY_TAG.exec(text))) {
    if (match[0].startsWith("</")) continue;
    const tagLower = match[1].toLowerCase();
    if (!allowed.has(tagLower) && !tagLower.startsWith("t3_")) continue;
    const start = match.index;
    let end = ANY_TAG.lastIndex;
    if (!match[0].endsWith("/>")) {
      const closedEnd = findClosingEnd(text, match[1], end);
      if (closedEnd < 0) continue;
      end = closedEnd;
      ANY_TAG.lastIndex = end;
    }
    kept += `${text.slice(pos, start)} `;
    removed.push(text.slice(start, end));
    pos = end;
  }
  kept += text.slice(pos);
  return { cleaned: collapse(kept), removed };
}

function isPureHostEnvelope(text) {
  const { cleaned } = stripKnownTagBlocks(text, [...ENVELOPE_WRAPPER_TAGS, ...SYSTEM_ROOT_TAGS]);
  return !cleaned;
}

/** 仅当请求标签外侧全为纯宿主上下文时才剥壳，防误切普通提问里引用的标签示例。 */
function peelRequestTag(raw) {
  let current = raw;
  const removed = [];
  let peeled = false;
  while (true) {
    let matched = false;
    for (const tag of REQUEST_TAGS) {
      const pattern = new RegExp(`^([\\s\\S]*?)<${tag}(?:\\s[^>]*)?>([\\s\\S]*)<\\/${tag}>([\\s\\S]*)$`, "i");
      const m = current.match(pattern);
      if (!m || !m[2].trim()) continue;
      const outside = [m[1].trim(), m[3].trim()].filter(Boolean).join("\n\n");
      if (outside && !isPureHostEnvelope(outside)) continue;
      if (outside) removed.push(outside);
      current = m[2].trim();
      peeled = true;
      matched = true;
      break;
    }
    if (!matched) break;
  }
  return { peeled, inner: current, removed };
}

/** 整条文本由已知系统根标签构成（仅同名开闭标签计数，跳过内文泛型 `Option<T>` / `<div>`）。 */
function pureSystemRootTag(raw) {
  const text = raw.trim();
  if (!text.startsWith("<")) return null;
  let pos = 0;
  let rootTag = null;
  while (pos < text.length) {
    while (pos < text.length && /\s/.test(text[pos])) pos += 1;
    if (pos >= text.length) break;
    const open = text.slice(pos).match(OPEN_AT_START);
    if (!open) return null;
    const tagLower = open[1].toLowerCase();
    if (!SYSTEM_ROOT_TAGS.has(tagLower)) return null;
    rootTag ??= tagLower;
    pos += open[0].length;
    if (!open[2]) {
      const end = findClosingEnd(text, open[1], pos);
      if (end < 0) return null;
      pos = end;
    }
  }
  return rootTag;
}

function readTagAttr(tagText, attrName) {
  const match = tagText.match(new RegExp(`\\b${attrName}\\s*=\\s*(?:"([^"]*)"|'([^']*)')`, "i"));
  return (match?.[1] ?? match?.[2] ?? "").replace(/\s+/g, " ").trim();
}

function truncateSystemTitle(text, fallback) {
  const cleaned = String(text ?? "").replace(/\s+/g, " ").trim();
  if (!cleaned) return fallback;
  return cleaned.length <= 80 ? cleaned : `${cleaned.slice(0, 77).trim()}...`;
}

function systemTitle(raw, tag) {
  const preferred = raw.match(/<(summary|title|message)>([\s\S]*?)<\/\1>/i);
  if (preferred?.[2]?.trim()) {
    return truncateSystemTitle(preferred[2], tag || "system");
  }
  const openMatch = raw.trim().match(OPEN_AT_START);
  if (openMatch) {
    const summaryText = readTagAttr(openMatch[0], "summary");
    if (summaryText) {
      const teammateId = readTagAttr(openMatch[0], "teammate_id");
      const combined = teammateId && teammateId !== "system"
        ? `${teammateId}: ${summaryText}`
        : summaryText;
      return truncateSystemTitle(combined, tag || "system");
    }
  }
  const body = raw.replace(ANY_TAG, " ");
  return truncateSystemTitle(body, tag || "system");
}

/**
 * 对轮次起始 Prompt 做形态 A 剥壳与形态 B 分类。
 * @param {string} rawText
 * @returns {{prompt: string, promptKind: string|null, promptTag: string|null, envelope: string|null, title: string|null}}
 */
export function classifyPromptText(rawText) {
  const raw = typeof rawText === "string" ? rawText.trim() : "";
  if (!raw) {
    return { prompt: typeof rawText === "string" ? rawText : "", promptKind: null, promptTag: null, envelope: null, title: null };
  }
  const rootTag = pureSystemRootTag(raw);
  if (rootTag) {
    return { prompt: raw, promptKind: "system", promptTag: rootTag, envelope: null, title: systemTitle(raw, rootTag) };
  }
  const peeled = peelRequestTag(raw);
  if (peeled.peeled) {
    const innerRoot = pureSystemRootTag(peeled.inner);
    if (innerRoot) {
      return { prompt: peeled.inner, promptKind: "system", promptTag: innerRoot, envelope: null, title: systemTitle(peeled.inner, innerRoot) };
    }
    const stripped = stripKnownTagBlocks(peeled.inner, ENVELOPE_WRAPPER_TAGS);
    const removed = [...peeled.removed, ...stripped.removed].filter(Boolean).join("\n\n").trim() || null;
    if (stripped.cleaned) {
      return { prompt: stripped.cleaned, promptKind: null, promptTag: null, envelope: removed, title: null };
    }
  }
  const stripped = stripKnownTagBlocks(raw, ENVELOPE_WRAPPER_TAGS);
  if (stripped.removed.length > 0 && stripped.cleaned) {
    const nestedRoot = pureSystemRootTag(stripped.cleaned);
    if (nestedRoot) {
      return { prompt: stripped.cleaned, promptKind: "system", promptTag: nestedRoot, envelope: null, title: systemTitle(stripped.cleaned, nestedRoot) };
    }
    return { prompt: stripped.cleaned, promptKind: null, promptTag: null, envelope: stripped.removed.join("\n\n").trim() || null, title: null };
  }
  return { prompt: raw, promptKind: null, promptTag: null, envelope: null, title: null };
}

/** 把形态 A 剥离出的宿主上下文包装成默认折叠的 `prompt_envelope` Part。 */
export function promptEnvelopePart(text) {
  if (!text || !String(text).trim()) return null;
  return {
    role: "system",
    kind: "metadata",
    text: String(text).trim(),
    language: null,
    command: null,
    cwd: null,
    status: null,
    exit_code: null,
    command_label: "宿主上下文",
    metadata_json: null,
    content_card: {
      schema_version: 1,
      kind: "prompt_envelope",
      semantic_role: "ambient",
      renderer: "accordion",
    },
  };
}
