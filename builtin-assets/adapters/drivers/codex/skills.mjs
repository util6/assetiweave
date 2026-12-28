/**
 * @file Codex Prompt Skill hint extractor.
 * Strips `<skill>` XML injection blocks and reconstructs `[$slug](path/SKILL.md)` links
 * into clean `$slug` tokens with `target_occurrence` so shared `cleaning/` Pass 06
 * computes authoritative UTF-16 `[char_start, char_end]` offsets without legacy
 * `codex.skill` card splitting.
 */
import { parseJsonValue, xmlTagValue } from "./rollout/json-text.mjs";

const SKILL_SLUG_BODY = "[A-Za-z0-9][A-Za-z0-9_-]{0,126}[A-Za-z0-9]";
const SKILL_SLUG_PATTERN = new RegExp(`^${SKILL_SLUG_BODY}$`);
const HAS_ASCII_LETTER = /[a-zA-Z]/;
const ALL_CAPS_ENV_VAR = /^[A-Z][A-Z0-9_]*$/;
const SLASH_LEFT_FORBIDDEN = /[A-Za-z0-9_./\\:<-]/;
const DOLLAR_LEFT_FORBIDDEN = /[A-Za-z0-9_$/\\]/;
const AT_LEFT_FORBIDDEN = /[A-Za-z0-9_.-]/;
const RIGHT_IDENT_CONTINUATION = /[A-Za-z0-9_-]/;
const RIGHT_ASCII_ALNUM = /[A-Za-z0-9]/;

function maskRange(chars, start, end) {
  for (let index = start; index < end; index += 1) {
    if (chars[index] !== "\n" && chars[index] !== "\r") {
      chars[index] = " ";
    }
  }
}

function maskNonPromptRegions(text) {
  const chars = Array.from({ length: text.length }, (_, index) => text[index]);
  let cursor = 0;

  while (cursor < text.length) {
    const lineStart = cursor;
    let lineEnd = text.indexOf("\n", cursor);
    if (lineEnd === -1) lineEnd = text.length;
    const line = text.slice(lineStart, lineEnd).replace(/\r$/, "");
    const fenceMatch = line.match(/^[ \t]{0,3}(`{3,}|~{3,})/);
    if (fenceMatch) {
      const marker = fenceMatch[1][0];
      const minLen = fenceMatch[1].length;
      const closeRe = new RegExp(`^[ \\t]{0,3}${marker}{${minLen},}[ \\t]*$`);
      let scan = lineEnd < text.length ? lineEnd + 1 : text.length;
      let blockEnd = text.length;
      while (scan < text.length) {
        let nextEnd = text.indexOf("\n", scan);
        if (nextEnd === -1) nextEnd = text.length;
        const nextLine = text.slice(scan, nextEnd).replace(/\r$/, "");
        if (closeRe.test(nextLine)) {
          blockEnd = nextEnd;
          break;
        }
        scan = nextEnd < text.length ? nextEnd + 1 : text.length;
      }
      maskRange(chars, lineStart, blockEnd);
      cursor = blockEnd < text.length ? blockEnd + 1 : text.length;
      continue;
    }
    cursor = lineEnd < text.length ? lineEnd + 1 : text.length;
  }

  const afterFences = chars.join("");
  let codePos = 0;
  while (codePos < afterFences.length) {
    if (afterFences[codePos] !== "`") {
      codePos += 1;
      continue;
    }
    let tickEnd = codePos;
    while (tickEnd < afterFences.length && afterFences[tickEnd] === "`") tickEnd += 1;
    const tickCount = tickEnd - codePos;
    const closeTicks = "`".repeat(tickCount);
    let searchFrom = tickEnd;
    let matchedEnd = -1;
    while (searchFrom < afterFences.length) {
      const closeIdx = afterFences.indexOf(closeTicks, searchFrom);
      if (closeIdx === -1) break;
      let actualEnd = closeIdx + tickCount;
      while (actualEnd < afterFences.length && afterFences[actualEnd] === "`") actualEnd += 1;
      if (actualEnd - closeIdx === tickCount) {
        matchedEnd = actualEnd;
        break;
      }
      searchFrom = actualEnd;
    }
    if (matchedEnd !== -1) {
      maskRange(chars, codePos, matchedEnd);
      codePos = matchedEnd;
    } else {
      codePos = tickEnd;
    }
  }

  const afterCode = chars.join("");
  let linkPos = 0;
  while (linkPos < afterCode.length) {
    const start = afterCode.indexOf("](", linkPos);
    if (start === -1) break;
    let depth = 1;
    let scan = start + 2;
    while (scan < afterCode.length && depth > 0) {
      const ch = afterCode[scan];
      if (ch === "\n" || ch === "\r") break;
      if (ch === "(") depth += 1;
      else if (ch === ")") depth -= 1;
      scan += 1;
    }
    if (depth === 0) {
      maskRange(chars, start + 1, scan);
      linkPos = scan;
    } else {
      linkPos = start + 2;
    }
  }

  const afterLinks = chars.join("");
  for (const match of afterLinks.matchAll(/\b(?:https?|file):\/\/[^\s<>()]+/gi)) {
    maskRange(chars, match.index, match.index + match[0].length);
  }

  return chars.join("");
}

function hasValidRightBoundary(text, endIndex) {
  if (endIndex >= text.length) return true;
  const next = text[endIndex];
  if (next === "/" || next === "\\" || RIGHT_IDENT_CONTINUATION.test(next)) return false;
  if (next === "." && endIndex + 1 < text.length && RIGHT_ASCII_ALNUM.test(text[endIndex + 1])) return false;
  if (
    next === ":" &&
    endIndex + 1 < text.length &&
    (text.startsWith("//", endIndex + 1) || RIGHT_IDENT_CONTINUATION.test(text[endIndex + 1]))
  ) {
    return false;
  }
  return true;
}

function scanInlineTokenOccurrences(text) {
  if (typeof text !== "string" || !text.trim()) return [];
  const masked = maskNonPromptRegions(text);
  const candidates = [];
  const specs = [
    { pattern: new RegExp(`@skill:(${SKILL_SLUG_BODY})`, "gi"), left: AT_LEFT_FORBIDDEN, reject: null },
    { pattern: new RegExp(`\\$(${SKILL_SLUG_BODY})`, "g"), left: DOLLAR_LEFT_FORBIDDEN, reject: (s) => ALL_CAPS_ENV_VAR.test(s) },
    { pattern: new RegExp(`\\/(${SKILL_SLUG_BODY})`, "g"), left: SLASH_LEFT_FORBIDDEN, reject: null },
  ];
  for (const spec of specs) {
    for (const match of masked.matchAll(spec.pattern)) {
      const start = match.index;
      const slugRaw = match[1];
      const end = start + match[0].length;
      if (start > 0 && spec.left.test(masked[start - 1])) continue;
      if (!SKILL_SLUG_PATTERN.test(slugRaw) || !HAS_ASCII_LETTER.test(slugRaw)) continue;
      if (spec.reject?.(slugRaw)) continue;
      if (!hasValidRightBoundary(masked, end)) continue;
      candidates.push({ slug: slugRaw.toLowerCase(), char_start: start, char_end: end });
    }
  }
  candidates.sort((a, b) => a.char_start - b.char_start || (b.char_end - b.char_start) - (a.char_end - a.char_start));
  const accepted = [];
  let lastEnd = 0;
  for (const item of candidates) {
    if (item.char_start < lastEnd) continue;
    accepted.push(item);
    lastEnd = item.char_end;
  }
  return accepted;
}

function xmlHintDedupeKey(slug, explicitPath) {
  return `${slug}\0${explicitPath ?? ""}`;
}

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

export function normalizeSkillPath(value) {
  const trimmed = String(value ?? "").trim();
  if (trimmed.startsWith("<") && trimmed.endsWith(">")) return trimmed.slice(1, -1).trim();
  return trimmed;
}

export function uniqueSkillHints(skills) {
  const seenXml = new Set();
  return skills.filter((skill) => {
    if (!skill?.slug || !skill?.explicit_path) return false;
    if (skill.syntax_kind === "codex_xml") {
      const key = xmlHintDedupeKey(skill.slug, skill.explicit_path);
      if (seenXml.has(key)) return false;
      seenXml.add(key);
    }
    return true;
  });
}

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

  const masked = maskNonPromptRegions(withoutSkillBlocks);
  const replacedLinkPositions = [];
  let outputOffsetDelta = 0;
  const textWithCleanMentions = withoutSkillBlocks.replace(
    /\[\$([^\]\r\n]+)\]\(([^)\r\n]*SKILL\.md)\)/gi,
    (match, name, skillPath, offset) => {
      if (masked[offset] !== "[" || masked[offset + 1] !== "$") {
        return match;
      }
      const cleanName = String(name).trim().replace(/^\$/, "");
      const normalizedPath = normalizeSkillPath(skillPath);
      const slug = deriveSkillSlug(cleanName, normalizedPath);
      const replacement = `$${cleanName}`;
      const newStart = offset + outputOffsetDelta;
      outputOffsetDelta += replacement.length - match.length;
      if (normalizedPath && slug) {
        const hint = {
          slug,
          syntax_kind: "codex_link",
          raw_token: replacement,
          explicit_path: normalizedPath,
          target_occurrence: null,
        };
        skills.push(hint);
        replacedLinkPositions.push({ hint, start: newStart });
      }
      return replacement;
    },
  );

  const finalText = textWithCleanMentions.replace(/[ \t]+\n/g, "\n").trim();
  if (replacedLinkPositions.length > 0) {
    const leadingTrimmed = textWithCleanMentions.length - textWithCleanMentions.trimStart().length;
    const inlineHits = scanInlineTokenOccurrences(textWithCleanMentions);
    const slugOccurrenceByStart = new Map();
    const slugCounts = new Map();
    for (const hit of inlineHits) {
      const occ = slugCounts.get(hit.slug) ?? 0;
      slugCounts.set(hit.slug, occ + 1);
      slugOccurrenceByStart.set(`${hit.slug}\0${hit.char_start}`, occ);
    }
    for (const { hint, start } of replacedLinkPositions) {
      const occ = slugOccurrenceByStart.get(`${hint.slug}\0${start}`);
      if (Number.isInteger(occ)) {
        hint.target_occurrence = occ;
      } else {
        const shiftedStart = start - leadingTrimmed;
        if (shiftedStart >= 0) {
          const finalHits = scanInlineTokenOccurrences(finalText);
          const counts = new Map();
          for (const hit of finalHits) {
            const finalOcc = counts.get(hit.slug) ?? 0;
            counts.set(hit.slug, finalOcc + 1);
            if (hit.slug === hint.slug && hit.char_start === shiftedStart) {
              hint.target_occurrence = finalOcc;
              break;
            }
          }
        }
      }
    }
  }

  return {
    skills: uniqueSkillHints(skills),
    text: finalText,
    skillOnly: skills.length > 0 && !withoutSkillBlocks.trim(),
  };
}

export function appendSkillHints(turn, skills) {
  if (!turn || !Array.isArray(skills) || skills.length === 0) return;
  const existing = Array.isArray(turn.skill_mentions) ? turn.skill_mentions : [];
  const seenXml = new Set(
    existing
      .filter((entry) => entry?.syntax_kind === "codex_xml")
      .map((entry) => xmlHintDedupeKey(entry.slug, entry.explicit_path)),
  );
  const next = [...existing];
  for (const skill of skills) {
    if (!skill?.slug || !skill?.explicit_path) continue;
    if (skill.syntax_kind === "codex_xml") {
      const key = xmlHintDedupeKey(skill.slug, skill.explicit_path);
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
      ...(Number.isInteger(skill.target_occurrence)
        ? { target_occurrence: skill.target_occurrence }
        : {}),
    });
  }
  if (next.length > 0) {
    turn.skill_mentions = next;
  }
}

export function skillPathFromCommand(command) {
  const match = String(command ?? "").match(/(?:^|\s)(["']?)([^\s"']*SKILL\.md)\1(?=\s|$)/i);
  return match ? normalizeSkillPath(match[2]) : null;
}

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
