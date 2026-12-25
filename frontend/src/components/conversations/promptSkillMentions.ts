import type { ResolvedSkillInvocation } from "../../types";

export const AIWC_SKILL_MENTION_SCHEME = "aiwc://skill-mention/";

/**
 * Parses an internal `aiwc://skill-mention/<index>` anchor URI generated for
 * inline Prompt skill pill rendering.
 */
export function parseAiwcSkillMentionUri(href: string): number | null {
  if (!href.startsWith(AIWC_SKILL_MENTION_SCHEME)) return null;
  const raw = href.slice(AIWC_SKILL_MENTION_SCHEME.length);
  if (!/^\d+$/.test(raw)) return null;
  const index = Number.parseInt(raw, 10);
  return Number.isSafeInteger(index) ? index : null;
}

function isValidInlineSpan(
  prompt: string,
  mention: ResolvedSkillInvocation,
): mention is ResolvedSkillInvocation & {
  char_start: number;
  char_end: number;
} {
  return (
    typeof mention.char_start === "number" &&
    typeof mention.char_end === "number" &&
    Number.isInteger(mention.char_start) &&
    Number.isInteger(mention.char_end) &&
    mention.char_start >= 0 &&
    mention.char_start < mention.char_end &&
    mention.char_end <= prompt.length
  );
}

function escapeMarkdownLinkLabel(text: string): string {
  // Escape `$` as well so `remarkMath` never treats two `$skill` pills on the
  // same line as an inline LaTeX expression.
  return text.replace(/[\\[\]$]/g, "\\$&");
}

function formatMarkdownDestination(path: string): string {
  const trimmed = path.trim();
  return /[\s()]/.test(trimmed) ? `<${trimmed}>` : trimmed;
}

/**
 * Projects resolved inline Skill mentions into Markdown links for copy/export
 * without mutating the underlying prompt stored in SQLite.
 */
export function formatPromptAsMarkdownWithSkillLinks(
  prompt: string,
  mentions?: readonly ResolvedSkillInvocation[],
): string {
  if (!mentions || mentions.length === 0) return prompt;
  const replacements: Array<{ start: number; end: number; value: string }> = [];
  for (const mention of mentions) {
    if (mention.status !== "resolved") continue;
    const displayPath = mention.display_path?.trim();
    if (!displayPath) continue;
    if (!isValidInlineSpan(prompt, mention)) continue;
    const token = prompt.slice(mention.char_start, mention.char_end);
    replacements.push({
      start: mention.char_start,
      end: mention.char_end,
      value: `[${token}](${formatMarkdownDestination(displayPath)})`,
    });
  }
  if (replacements.length === 0) return prompt;

  replacements.sort((left, right) => right.start - left.start || right.end - left.end);
  let out = prompt;
  let lastStart = out.length;
  for (const item of replacements) {
    if (item.end > lastStart) continue;
    out = `${out.slice(0, item.start)}${item.value}${out.slice(item.end)}`;
    lastStart = item.start;
  }
  return out;
}

/**
 * Splits resolved mentions into inline anchors (rewritten inside Markdown source
 * as safe `aiwc://skill-mention/<index>` links) and turn-level fallback mentions
 * (legacy/XML injections without inline offsets).
 */
export function injectSkillMentionAnchors(
  prompt: string,
  mentions?: readonly ResolvedSkillInvocation[],
): {
  markdownSource: string;
  fallbackMentions: ResolvedSkillInvocation[];
  inlineMentions: ResolvedSkillInvocation[];
} {
  if (!mentions || mentions.length === 0) {
    return {
      markdownSource: prompt,
      fallbackMentions: [],
      inlineMentions: [],
    };
  }

  const inlineEntries: Array<{
    index: number;
    mention: ResolvedSkillInvocation;
    start: number;
    end: number;
  }> = [];
  const fallbackMentions: ResolvedSkillInvocation[] = [];

  for (const mention of mentions) {
    if (mention.status === "unmatched") continue;
    if (isValidInlineSpan(prompt, mention)) {
      inlineEntries.push({
        index: inlineEntries.length,
        mention,
        start: mention.char_start,
        end: mention.char_end,
      });
    } else {
      fallbackMentions.push(mention);
    }
  }

  if (inlineEntries.length === 0) {
    return {
      markdownSource: prompt,
      fallbackMentions,
      inlineMentions: [],
    };
  }

  // Sort right-to-left while skipping overlapping ranges.
  const descending = [...inlineEntries].sort(
    (left, right) => right.start - left.start || right.end - left.end,
  );
  const inlineMentions: ResolvedSkillInvocation[] = [];
  let source = prompt;
  let lastStart = source.length;
  for (const entry of descending) {
    if (entry.end > lastStart) continue;
    const token = source.slice(entry.start, entry.end);
    const placeholderIndex = inlineMentions.length;
    inlineMentions.push(entry.mention);
    const escapedLabel = escapeMarkdownLinkLabel(token);
    source = `${source.slice(0, entry.start)}[${escapedLabel}](${AIWC_SKILL_MENTION_SCHEME}${placeholderIndex})${source.slice(entry.end)}`;
    lastStart = entry.start;
  }

  return {
    markdownSource: source,
    fallbackMentions,
    inlineMentions,
  };
}
