import { parseJsonValue, xmlTagValue } from "../lib/json-text.mjs";
import { compactObject, metadata } from "../lib/protocol.mjs";
import { contentCardType } from "../lib/text-budget.mjs";

/**
 * 【Skill 依赖解析器】：解析用户提问中的 `<skill>...</skill>` 显式 XML 注入块，
 * 以及 Markdown 软链接格式 `[$name](...SKILL.md)`，提取出所关联的 Skill 路径列表。
 *
 * @param {string|null} content - 用户输入文本
 * @returns {{ skills: Array<{name: string, path: string}>, text: string, skillOnly: boolean }} 提取出的 Skill 信息与纯文本
 */
export function parseUserMessage(content) {
  const original = String(content ?? "");
  const skills = [];
  const withoutSkillBlocks = original.replace(/<skill>([\s\S]*?)<\/skill>/gi, (_match, body) => {
    const name = xmlTagValue(body, "name");
    const skillPath = xmlTagValue(body, "path");
    if (skillPath) skills.push({ name, path: skillPath });
    return "";
  });
  const withoutInlineReferences = withoutSkillBlocks.replace(
    /\[\$([^\]\r\n]+)\]\(([^)\r\n]*SKILL\.md)\)/gi,
    (_match, name, skillPath) => {
      skills.push({ name: String(name).trim(), path: normalizeSkillPath(skillPath) });
      return "";
    },
  );
  return {
    skills: uniqueSkills(skills),
    text: withoutInlineReferences.replace(/[ \t]+\n/g, "\n").trim(),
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
 * 对 Skill 依赖数组按路径进行去重处理
 * @param {Array<{name: string, path: string}>} skills - 原始 Skill 列表
 * @returns {Array<{name: string, path: string}>} 去重后的 Skill 列表
 */
export function uniqueSkills(skills) {
  const seen = new Set();
  return skills.filter((skill) => {
    if (!skill.path || seen.has(skill.path)) return false;
    seen.add(skill.path);
    return true;
  });
}

/**
 * 将解析出的 Skill 关联节点追加为 Turn 的 `role: "system"` Metadata Part，生成 `codex.skill` 卡片
 * @param {object} turn - 目标 Turn 节点
 * @param {Array<{name: string, path: string}>} skills - 所依赖的 Skill 列表
 */
export function appendSkillParts(turn, skills) {
  const existingPaths = new Set(
    turn.parts
      .filter((part) => contentCardType(part) === "skill")
      .map((part) => String(part.text ?? "")),
  );
  for (const skill of skills) {
    if (!skill.path || existingPaths.has(skill.path)) continue;
    existingPaths.add(skill.path);
    turn.parts.push({
      role: "system",
      kind: "metadata",
      text: skill.path,
      language: null,
      command: null,
      cwd: null,
      status: null,
      exit_code: null,
      metadata_json: metadata(
        { type: "skill", format: "path" },
        compactObject({ skill_name: skill.name, skill_path: skill.path }),
      ),
    });
  }
}

/**
 * 当在工具执行或命令行交互中自动检测到 SKILL.md 读取时，向 Turn 追加系统级 Skill Card 标记 Part
 * @param {object} turn - 目标 Turn 节点
 * @param {object} skillDocument - 解析出的 Skill YAML 属性对象
 * @param {string} skillPath - 自动提取到的 SKILL.md 路径
 */
export function appendDetectedSkill(turn, skillDocument, skillPath) {
  if (!skillPath) return;
  turn.parts.push({
    role: "system",
    kind: "metadata",
    text: skillPath,
    language: null,
    command: null,
    cwd: null,
    status: null,
    exit_code: null,
    metadata_json: metadata(
      { type: "skill", format: "path" },
      compactObject({ skill_name: skillDocument.name, skill_path: skillPath, detected_from_tool: true }),
    ),
  });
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
