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

/**
 * Masks fenced code blocks, inline code spans, Markdown link targets, and URLs
 * with equal-length spaces so UTF-16 offsets remain 1:1 with the original prompt.
 */
export function maskNonPromptSkillRegions(text) {
  const chars = Array.from({ length: text.length }, (_, index) => text[index]);
  let cursor = 0;

  // 1. Fenced code blocks (``` or ~~~)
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

  // 2. Inline code spans (CommonMark §6.1: match a closing run of exact length `tickCount`)
  const afterFences = chars.join("");
  let codePos = 0;
  while (codePos < afterFences.length) {
    if (afterFences[codePos] !== "`") {
      codePos += 1;
      continue;
    }
    let tickEnd = codePos;
    while (tickEnd < afterFences.length && afterFences[tickEnd] === "`") {
      tickEnd += 1;
    }
    const tickCount = tickEnd - codePos;
    const closeTicks = "`".repeat(tickCount);
    let searchFrom = tickEnd;
    let matchedEnd = -1;
    while (searchFrom < afterFences.length) {
      const closeIdx = afterFences.indexOf(closeTicks, searchFrom);
      if (closeIdx === -1) break;
      let actualEnd = closeIdx + tickCount;
      while (actualEnd < afterFences.length && afterFences[actualEnd] === "`") {
        actualEnd += 1;
      }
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

  // 3. Markdown link targets: ](...)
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

  // 4. Bare URLs
  const afterLinks = chars.join("");
  for (const match of afterLinks.matchAll(/\b(?:https?|file):\/\/[^\s<>()]+/gi)) {
    maskRange(chars, match.index, match.index + match[0].length);
  }

  return chars.join("");
}

function isValidSkillSlug(slug) {
  return SKILL_SLUG_PATTERN.test(slug) && HAS_ASCII_LETTER.test(slug);
}

function hasValidRightBoundary(text, endIndex) {
  if (endIndex >= text.length) return true;
  const next = text[endIndex];
  if (next === "/" || next === "\\" || RIGHT_IDENT_CONTINUATION.test(next)) {
    return false;
  }
  if (next === "." && endIndex + 1 < text.length && RIGHT_ASCII_ALNUM.test(text[endIndex + 1])) {
    return false;
  }
  if (
    next === ":"
    && endIndex + 1 < text.length
    && (text.startsWith("//", endIndex + 1) || RIGHT_IDENT_CONTINUATION.test(text[endIndex + 1]))
  ) {
    return false;
  }
  return true;
}

function scanPrefixedToken(maskedText, { pattern, syntaxKind, leftForbidden, rejectSlug }) {
  const hits = [];
  for (const match of maskedText.matchAll(pattern)) {
    const start = match.index;
    const rawToken = match[0];
    const slugRaw = match[1];
    const end = start + rawToken.length;
    if (start > 0 && leftForbidden.test(maskedText[start - 1])) continue;
    if (!isValidSkillSlug(slugRaw)) continue;
    if (rejectSlug?.(slugRaw)) continue;
    if (!hasValidRightBoundary(maskedText, end)) continue;
    hits.push({
      slug: slugRaw.toLowerCase(),
      syntax_kind: syntaxKind,
      raw_token: rawToken,
      char_start: start,
      char_end: end,
    });
  }
  return hits;
}

const AT_SKILL_PATTERN = new RegExp(`@skill:(${SKILL_SLUG_BODY})`, "gi");
const DOLLAR_SKILL_PATTERN = new RegExp(`\\$(${SKILL_SLUG_BODY})`, "g");
const SLASH_SKILL_PATTERN = new RegExp(`\\/(${SKILL_SLUG_BODY})`, "g");

export const AtSkillStrategy = {
  syntaxKind: "at_skill",
  scan(maskedText) {
    return scanPrefixedToken(maskedText, {
      pattern: AT_SKILL_PATTERN,
      syntaxKind: "at_skill",
      leftForbidden: AT_LEFT_FORBIDDEN,
    });
  },
};

export const DollarSkillStrategy = {
  syntaxKind: "dollar",
  scan(maskedText) {
    return scanPrefixedToken(maskedText, {
      pattern: DOLLAR_SKILL_PATTERN,
      syntaxKind: "dollar",
      leftForbidden: DOLLAR_LEFT_FORBIDDEN,
      rejectSlug: (slug) => ALL_CAPS_ENV_VAR.test(slug),
    });
  },
};

export const SlashSkillStrategy = {
  syntaxKind: "slash",
  scan(maskedText) {
    return scanPrefixedToken(maskedText, {
      pattern: SLASH_SKILL_PATTERN,
      syntaxKind: "slash",
      leftForbidden: SLASH_LEFT_FORBIDDEN,
    });
  },
};

export function createPromptSkillExtractorRegistry(strategies = []) {
  const registered = [...strategies];
  return {
    extract(text) {
      if (typeof text !== "string" || !text.trim()) return [];
      const masked = maskNonPromptSkillRegions(text);
      const candidates = [];
      for (const strategy of registered) {
        const hits = strategy.scan(masked, text);
        if (!Array.isArray(hits)) continue;
        for (const hit of hits) {
          if (!hit || typeof hit.slug !== "string") continue;
          const slug = hit.slug.trim().toLowerCase();
          if (!slug) continue;
          if (!Number.isInteger(hit.char_start) || !Number.isInteger(hit.char_end)) continue;
          if (hit.char_start < 0 || hit.char_end <= hit.char_start || hit.char_end > text.length) {
            continue;
          }
          candidates.push({
            slug,
            syntax_kind: hit.syntax_kind ?? strategy.syntaxKind,
            raw_token: typeof hit.raw_token === "string"
              ? hit.raw_token
              : text.slice(hit.char_start, hit.char_end),
            char_start: hit.char_start,
            char_end: hit.char_end,
          });
        }
      }
      candidates.sort(
        (left, right) =>
          left.char_start - right.char_start || (right.char_end - right.char_start) - (left.char_end - left.char_start),
      );
      const accepted = [];
      let lastEnd = 0;
      for (const candidate of candidates) {
        if (candidate.char_start < lastEnd) continue;
        accepted.push(candidate);
        lastEnd = candidate.char_end;
      }
      return accepted;
    },
  };
}

export const DEFAULT_SKILL_EXTRACTOR_REGISTRY = createPromptSkillExtractorRegistry([
  AtSkillStrategy,
  DollarSkillStrategy,
  SlashSkillStrategy,
]);

function normalizeHintPath(value) {
  if (typeof value !== "string") return null;
  const trimmed = value.trim();
  return trimmed || null;
}

function pushQueue(map, key, value) {
  let list = map.get(key);
  if (!list) {
    list = [];
    map.set(key, list);
  }
  list.push(value);
}

function xmlDedupeKey(slug, explicitPath) {
  return `${slug}\0${explicitPath ?? ""}`;
}

function consumeMatchingCodexLinkHint(hints, hit, slugOccurrence) {
  if (!hints || hints.length === 0) return null;
  let matchIndex = hints.findIndex(
    (entry) => !entry.consumed && Number.isInteger(entry.char_start) && entry.char_start === hit.char_start,
  );
  if (matchIndex === -1) {
    matchIndex = hints.findIndex(
      (entry) => !entry.consumed && Number.isInteger(entry.target_occurrence) && entry.target_occurrence === slugOccurrence,
    );
  }
  if (matchIndex === -1 && hit.syntax_kind === "dollar") {
    matchIndex = hints.findIndex(
      (entry) => !entry.consumed && !Number.isInteger(entry.char_start) && !Number.isInteger(entry.target_occurrence),
    );
  }
  if (matchIndex === -1) return null;
  hints[matchIndex].consumed = true;
  return hints[matchIndex];
}

/**
 * Only visible main-session human turns contribute to skill invocation tracking.
 * Shared across adapter extraction and offline reprojection.
 */
export function isTurnEligibleForSkillMentions(turn) {
  if (!turn || typeof turn !== "object") return false;
  if (String(turn.prompt_kind || "").trim().toLowerCase() === "system") return false;
  const turnKind = String(turn.turn_kind || "").trim().toLowerCase();
  if (turnKind === "subagent" || turnKind === "agent") return false;
  return true;
}

function enqueueUnanchoredHint(map, order, seen, entry) {
  if (seen.has(entry.key)) return;
  seen.add(entry.key);
  pushQueue(map, entry.slug, entry);
  order.push(entry);
}

/**
 * Extracts deterministic Prompt skill mentions from a finalized turn and merges
 * optional adapter-provided `explicit_path` hints (Codex link/XML/legacy cards).
 */
export function extractTurnSkillMentions(turn, { registry = DEFAULT_SKILL_EXTRACTOR_REGISTRY } = {}) {
  if (!turn || typeof turn !== "object") return [];
  if (!isTurnEligibleForSkillMentions(turn)) {
    delete turn.skill_mentions;
    return [];
  }

  const existing = Array.isArray(turn.skill_mentions) ? turn.skill_mentions : [];
  const codexLinkHints = new Map();
  const codexLinkOrder = [];
  const explicitPathHints = new Map();
  const codexXmlHints = new Map();
  const codexXmlOrder = [];
  const seenXml = new Set();
  const legacyCardHints = new Map();
  const legacyCardOrder = [];
  const seenLegacyCards = new Set();

  for (const hint of existing) {
    if (!hint || typeof hint !== "object" || typeof hint.slug !== "string") continue;
    const slug = hint.slug.trim().toLowerCase();
    if (!slug) continue;
    const explicitPath = normalizeHintPath(hint.explicit_path);
    const kind = typeof hint.syntax_kind === "string" ? hint.syntax_kind : "";
    if (kind === "codex_link") {
      if (!explicitPath) continue;
      const entry = {
        slug,
        explicit_path: explicitPath,
        char_start: Number.isInteger(hint.char_start) ? hint.char_start : null,
        target_occurrence: Number.isInteger(hint.target_occurrence) ? hint.target_occurrence : null,
        consumed: false,
      };
      pushQueue(codexLinkHints, slug, entry);
      codexLinkOrder.push(entry);
    } else if (kind === "codex_xml") {
      enqueueUnanchoredHint(codexXmlHints, codexXmlOrder, seenXml, {
        slug,
        explicit_path: explicitPath,
        key: xmlDedupeKey(slug, explicitPath),
      });
    } else if (kind === "legacy_card") {
      const rawToken = typeof hint.raw_token === "string" && hint.raw_token.trim() ? hint.raw_token : `$${slug}`;
      enqueueUnanchoredHint(legacyCardHints, legacyCardOrder, seenLegacyCards, {
        slug,
        raw_token: rawToken,
        explicit_path: explicitPath,
        key: xmlDedupeKey(slug, explicitPath),
      });
    } else if (explicitPath) {
      pushQueue(explicitPathHints, slug, {
        explicit_path: explicitPath,
        char_start: Number.isInteger(hint.char_start) ? hint.char_start : null,
        consumed: false,
      });
    }
  }

  const promptText = typeof turn.user_text === "string"
    ? turn.user_text
    : typeof turn.prompt === "string"
      ? turn.prompt
      : "";
  const inlineHits = registry.extract(promptText);
  const inlineMatchedSlugs = new Set();
  const inlineExplicitMatchedSlugs = new Set();
  const attachedExplicitKeys = new Set();
  const consumedXmlKeys = new Set();
  const consumedLegacyKeys = new Set();
  const slugOccurrences = new Map();
  const merged = [];

  for (const hit of inlineHits) {
    const occurrence = slugOccurrences.get(hit.slug) ?? 0;
    slugOccurrences.set(hit.slug, occurrence + 1);
    inlineMatchedSlugs.add(hit.slug);

    let syntaxKind = hit.syntax_kind;
    let explicitPath = null;

    const matchedLink = consumeMatchingCodexLinkHint(codexLinkHints.get(hit.slug), hit, occurrence);
    if (matchedLink) {
      syntaxKind = "codex_link";
      explicitPath = matchedLink.explicit_path;
    } else {
      const explicitPathQueue = explicitPathHints.get(hit.slug);
      const exactInline = explicitPathQueue?.find(
        (entry) => !entry.consumed && Number.isInteger(entry.char_start) && entry.char_start === hit.char_start,
      );
      const fallbackInline = !exactInline
        ? explicitPathQueue?.find((entry) => !entry.consumed && !Number.isInteger(entry.char_start))
        : null;
      const chosenInline = exactInline ?? fallbackInline;
      if (chosenInline) {
        chosenInline.consumed = true;
        explicitPath = chosenInline.explicit_path;
      } else {
        const xmlQueue = codexXmlHints.get(hit.slug);
        if (xmlQueue && xmlQueue.length > 0 && !inlineExplicitMatchedSlugs.has(hit.slug)) {
          const xmlEntry = xmlQueue.shift();
          consumedXmlKeys.add(xmlEntry.key);
          explicitPath = xmlEntry.explicit_path;
        } else {
          const legacyQueue = legacyCardHints.get(hit.slug);
          if (legacyQueue && legacyQueue.length > 0 && !inlineExplicitMatchedSlugs.has(hit.slug)) {
            const legacyEntry = legacyQueue.shift();
            consumedLegacyKeys.add(legacyEntry.key);
            explicitPath = legacyEntry.explicit_path;
          }
        }
      }
    }

    if (explicitPath) {
      inlineExplicitMatchedSlugs.add(hit.slug);
      attachedExplicitKeys.add(xmlDedupeKey(hit.slug, explicitPath));
    }

    merged.push({
      slug: hit.slug,
      syntax_kind: syntaxKind,
      raw_token: hit.raw_token,
      char_start: hit.char_start,
      char_end: hit.char_end,
      explicit_path: explicitPath,
    });
  }

  for (const linkEntry of codexLinkOrder) {
    if (linkEntry.consumed) continue;
    merged.push({
      slug: linkEntry.slug,
      syntax_kind: "codex_link",
      raw_token: null,
      char_start: null,
      char_end: null,
      explicit_path: linkEntry.explicit_path,
    });
  }

  for (const [entries, consumed, syntaxKind] of [
    [codexXmlOrder, consumedXmlKeys, "codex_xml"],
    [legacyCardOrder, consumedLegacyKeys, "legacy_card"],
  ]) {
    for (const entry of entries) {
      if (consumed.has(entry.key) || attachedExplicitKeys.has(entry.key)) continue;
      if (inlineMatchedSlugs.has(entry.slug) && !entry.explicit_path) continue;
      merged.push({
        slug: entry.slug,
        syntax_kind: syntaxKind,
        raw_token: entry.raw_token ?? null,
        char_start: null,
        char_end: null,
        explicit_path: entry.explicit_path,
      });
    }
  }

  if (merged.length > 0) {
    turn.skill_mentions = merged;
  } else {
    delete turn.skill_mentions;
  }
  return merged;
}

export function extractSessionSkillMentions(session, options) {
  for (const turn of Array.isArray(session?.turns) ? session.turns : []) {
    extractTurnSkillMentions(turn, options);
  }
  return session;
}
