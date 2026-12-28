import { cleanText, executionIdOf, parseMetadata } from "./meta-and-diff.mjs";

function hasTranslation(part) {
  return Boolean(cleanText(part?.translated_text));
}

function isNonReasoningPartKind(part) {
  const kind = String(part?.kind || "").toLowerCase();
  if (kind === "command" || kind === "tool" || kind === "diff" || kind === "file_change" || kind === "skill") {
    return true;
  }
  const cardKind = String(part?.content_card?.kind || "").toLowerCase();
  const role = String(part?.content_card?.semantic_role || "").toLowerCase();
  return (
    cardKind.endsWith(".ambient")
    || cardKind.endsWith(".command")
    || cardKind.endsWith(".result")
    || cardKind.endsWith(".file_change")
    || cardKind.endsWith(".file-change")
    || cardKind.endsWith(".skill")
    || cardKind === "prompt_envelope"
    || role === "ambient"
    || role === "skill"
    || role === "skill-content"
    || role === "file-change"
  );
}

/**
 * Returns true only for pure streaming/text reasoning facts that carry no
 * execution, command, or file metadata and can safely be concatenated with
 * directly adjacent reasoning siblings.
 */
export function isPureReasoningPart(part) {
  if (!part || typeof part !== "object") return false;
  const kind = String(part.kind || "").toLowerCase();
  const semanticRole = String(part.content_card?.semantic_role || "").toLowerCase();
  const cardKind = String(part.content_card?.kind || "").toLowerCase();
  if (
    kind !== "reasoning"
    && semanticRole !== "reasoning"
    && !cardKind.endsWith(".reasoning")
  ) {
    return false;
  }
  if (isNonReasoningPartKind(part)) return false;
  if (cleanText(part.command) || executionIdOf(part)) return false;

  const meta = parseMetadata(part.metadata_json);
  if (meta.file_path || meta.location?.file_path) return false;
  return true;
}

function flushReasoningRun(run, out) {
  if (run.length === 0) return;
  if (run.length === 1) {
    out.push(run[0]);
    run.length = 0;
    return;
  }
  const first = run[0];
  const texts = run
    .map((item) => cleanText(item.text))
    .filter(Boolean);
  const meta = parseMetadata(first.metadata_json);
  const nextMeta = {
    ...meta,
    merged_count: run.length,
  };
  out.push({
    ...first,
    text: texts.join("\n\n"),
    metadata_json: JSON.stringify(nextMeta),
  });
  run.length = 0;
}

/**
 * Merges directly adjacent pure reasoning parts within a turn, joining non-empty
 * segments with blank lines. Breaks runs at any non-reasoning part or whenever
 * either side carries a translation so no translated text is ever lost.
 * @param {unknown[]} parts
 */
export function compactAdjacentReasoningParts(parts) {
  if (!Array.isArray(parts) || parts.length <= 1) return parts;
  const out = [];
  const run = [];

  for (const part of parts) {
    if (!isPureReasoningPart(part) || hasTranslation(part)) {
      flushReasoningRun(run, out);
      out.push(part);
      continue;
    }
    run.push(part);
  }
  flushReasoningRun(run, out);
  return out;
}
