import { parseJsonValue, xmlTagValue } from "../lib/json-text.mjs";

function deriveSkillSlug(rawName, skillPath) {
  const trimmedName = String(rawName ?? "").trim().replace(/^\$/, "");
  if (trimmedName) return trimmedName.toLowerCase();
  const normalizedPath = normalizeSkillPath(skillPath).replaceAll("\\", "/");
  const segments = normalizedPath.split("/").filter(Boolean);
  if (segments.length >= 2 && /^skill\.md$/i.test(segments[segments.length - 1])) {
    return segments[segments.length - 2].trim().toLowerCase();
  }
  return "";
}

/**
 * 【Skill 依赖解析器】：剥离用户提问中的 `<skill>...</skill>` 显式 XML 注入块并留存路径线索；
 * 对 Markdown 软链接 `[$name](...SKILL.md)` 还原为干净 `$name` 留在正文中并透传 `explicit_path`。
 *
 * @param {string|null} content - 用户输入文本
 * @returns {{ skills: Array<{slug: string, syntax_kind: string, raw_token: string|null, explicit_path: string}>, text: string, skillOnly: boolean }}
 */
export function parseUserMessage(content) {
  const original = String(content ?? "");
  const skills = [];
  const withoutSkillBlocks = original.replace(/<skill>([\s\S]*?)<\/skill>/gi, (_match, body) => {
    const name = xmlTagValue(body, "name");
    const skillPath = normalizeSkillPath(xmlTagValue(body, "path"));
    const slug = deriveSkillSlug(name, skillPath);
    if (skillPath && slug) {
      skills.push({
        slug,
        syntax_kind: "codex_xml",
        raw_token: null,
        explicit_path: skillPath,
      });
    }
    return "";
  });
  const textWithCleanMentions = withoutSkillBlocks.replace(
    /\[\$([^\]\r\n]+)\]\(([^)\r\n]*SKILL\.md)\)/gi,
    (_match, name, skillPath) => {
      const cleanName = String(name).trim().replace(/^\$/, "");
      const normalizedPath = normalizeSkillPath(skillPath);
      const slug = deriveSkillSlug(cleanName, normalizedPath);
      if (normalizedPath && slug) {
        skills.push({
          slug,
          syntax_kind: "codex_link",
          raw_token: `$${cleanName}`,
          explicit_path: normalizedPath,
        });
      }
      return `$${cleanName}`;
    },
  );
  return {
    skills: uniqueSkillHints(skills),
    text: textWithCleanMentions.replace(/[ \t]+\n/g, "\n").trim(),
    skillOnly: skills.length > 0 && !withoutSkillBlocks.trim(),
  };
}

/**
 * 规范化 Skill 绝对/相对路径，去除包含在 `<...>` 尖括号内的路径外壳
 * @param {string|null} value - 原始路径字符串
 * @returns {string} 规范化后的路径字符串
 */
export function normalizeSkillPath(value) {
  const trimmed = String(value ?? "").trim();
  if (trimmed.startsWith("<") && trimmed.endsWith(">")) return trimmed.slice(1, -1).trim();
  return trimmed;
}

/**
 * 对 Skill 线索去重：`codex_xml` 按 `(slug, explicit_path)` 去重，`codex_link` 保留同轮出现顺序以支持 FIFO 对齐。
 * @param {Array<{slug: string, syntax_kind: string, raw_token: string|null, explicit_path: string}>} skills
 */
export function uniqueSkillHints(skills) {
  const seenXml = new Set();
  return skills.filter((skill) => {
    if (!skill?.slug || !skill?.explicit_path) return false;
    if (skill.syntax_kind === "codex_xml") {
      const key = `${skill.slug}\0${skill.explicit_path}`;
      if (seenXml.has(key)) return false;
      seenXml.add(key);
    }
    return true;
  });
}

/**
 * 将 Codex 早期解析出的 Skill 路径线索暂存到 `turn.skill_mentions`，不再生成独立 `codex.skill` 卡片。
 * 最终 UTF-16 字符区间由公共 `extractSessionSkillMentions` 在正文对齐完成后统一计算并合并。
 * @param {object} turn - 目标 Turn 节点
 * @param {Array<{slug: string, syntax_kind: string, raw_token: string|null, explicit_path: string}>} skills
 */
export function appendSkillHints(turn, skills) {
  if (!turn || !Array.isArray(skills) || skills.length === 0) return;
  const existing = Array.isArray(turn.skill_mentions) ? turn.skill_mentions : [];
  const seenXml = new Set(
    existing
      .filter((entry) => entry?.syntax_kind === "codex_xml")
      .map((entry) => `${entry.slug}\0${entry.explicit_path ?? ""}`),
  );
  const next = [...existing];
  for (const skill of skills) {
    if (!skill?.slug || !skill?.explicit_path) continue;
    if (skill.syntax_kind === "codex_xml") {
      const key = `${skill.slug}\0${skill.explicit_path}`;
      if (seenXml.has(key)) continue;
      seenXml.add(key);
    }
    next.push({
      slug: skill.slug,
      syntax_kind: skill.syntax_kind,
      raw_token: skill.raw_token ?? null,
      char_start: null,
      char_end: null,
      explicit_path: skill.explicit_path,
    });
  }
  if (next.length > 0) {
    turn.skill_mentions = next;
  }
}

/**
 * 从执行命令行字符串 (如 `cat /path/to/SKILL.md`) 中，提取包含 `SKILL.md` 的绝对/相对文件路径
 * @param {string|null} command - 命令行指令文本
 * @returns {string|null} 匹配到的 SKILL.md 路径或 null
 */
export function skillPathFromCommand(command) {
  const match = String(command ?? "").match(/(?:^|\s)(["']?)([^\s"']*SKILL\.md)\1(?=\s|$)/i);
  return match ? normalizeSkillPath(match[2]) : null;
}

/**
 * 从 Tool 执行输出的各种碎片或文本内容中，尝试寻找并解析 `<skill>...</skill>` 块或 SKILL.md YAML Front-Matter
 * @param {unknown} value - Tool 输出文本或 JSON 数据
 * @returns {{ name: string, text: string, path: string|null }|null} 解析成功则返回文档对象，否则返回 null
 */
export function skillDocumentFromOutput(value) {
  for (const fragment of toolOutputTextFragments(value)) {
    const skillBlock = fragment.match(/<skill>\s*([\s\S]*?)<\/skill>/i);
    const skillPath = skillBlock ? xmlTagValue(skillBlock[1], "path") : null;
    const body = skillBlock
      ? skillBlock[1].replace(/^[\s\S]*?<\/path>\s*/i, "")
      : fragment;
    const document = skillDocumentFromText(body);
    if (document) return { ...document, path: skillPath };
  }
  return null;
}

/**
 * 递归深度拆解嵌套对象或数组，收集其中可能包含 Skill 定义文本的字符串片段
 * @param {unknown} value - 输入值
 * @param {Array<string>} [fragments=[]] - 累积的字符串片段数组
 * @param {number} [depth=0] - 递归深度
 * @returns {Array<string>} 提取到的文本片段列表
 */
export function toolOutputTextFragments(value, fragments = [], depth = 0) {
  if (depth > 5 || value == null) return fragments;
  if (typeof value === "string") {
    fragments.push(value);
    const parsed = parseJsonValue(value);
    if (parsed) toolOutputTextFragments(parsed, fragments, depth + 1);
    return fragments;
  }
  if (Array.isArray(value)) {
    value.forEach((entry) => toolOutputTextFragments(entry, fragments, depth + 1));
    return fragments;
  }
  if (typeof value === "object") {
    for (const key of ["text", "content", "output", "result"]) {
      if (value[key] != null) toolOutputTextFragments(value[key], fragments, depth + 1);
    }
  }
  return fragments;
}

/**
 * 从 Skill MD 文本中解析 `---` 包裹的 YAML Front-Matter 头信息，提取 `name` 与 `description`
 * @param {string} value - MD 文本
 * @returns {{ name: string, text: string }|null} 解析出的属性对象或 null
 */
export function skillDocumentFromText(value) {
  const text = String(value ?? "");
  const start = text.search(/(?:^|\r?\n)---\r?\n/);
  if (start < 0) return null;
  const document = text.slice(start + (text[start] === "\n" ? 1 : 0)).trim();
  const frontMatter = document.match(/^---\r?\n([\s\S]*?)\r?\n---(?:\r?\n|$)/);
  if (!frontMatter) return null;
  const name = frontMatter[1].match(/^name:\s*(.+?)\s*$/m)?.[1]?.trim() || null;
  const description = frontMatter[1].match(/^description:\s*(.+?)\s*$/m)?.[1]?.trim() || null;
  if (!name || !description) return null;
  return { name, text: document };
}
