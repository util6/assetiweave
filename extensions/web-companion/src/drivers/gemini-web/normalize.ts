/**
 * @file normalize.ts — Gemini 详情响应归一化（与本仓 `gemini-web` 对话适配器卡片投影器 100% 兼容）。
 *
 * 产出结构严格对齐：
 * - turn：`{ external_id, turn_index, user_text, title, started_at, ended_at, model, parts }`
 * - part：`{ role, kind, text, language, command, cwd, status, exit_code, metadata_json }`
 *
 * 相对既有 `scripts/gemini-normalize.cjs` 新增：模型思考过程 `reasoning` 块与 Deep Research 报告正文。
 */

export interface NormalizedPart {
  role: string;
  kind: string;
  text: string | null;
  language: string | null;
  command: string | null;
  cwd: string | null;
  status: string | null;
  exit_code: number | null;
  metadata_json: string | null;
}

export interface NormalizedTurn {
  external_id: string;
  turn_index: number;
  user_text: string;
  title: string | null;
  started_at: string | null;
  ended_at: string | null;
  model: string;
  parts: NormalizedPart[];
}

const CARD_CONTENT_PLACEHOLDER = /^https?:\/\/googleusercontent\.com\/card_content\/\d+/;
const ARTIFACT_URL = /https?:\/\/googleusercontent\.com\/(?:\w+\/)+\d+\n*/g;
const CONTINUATION_PROMPT = "[Gemini continuation without visible user prompt]";

export function nested(value: unknown, path: number[], fallback: unknown = undefined): unknown {
  let current: unknown = value;
  for (const key of path) {
    if (!Array.isArray(current) || key < 0 || key >= current.length) return fallback;
    current = current[key];
  }
  return current === null || current === undefined ? fallback : current;
}

export function text(value: unknown): string {
  return typeof value === "string" ? value.trim() : "";
}

function metadata(contentCard: Record<string, unknown>, extra: Record<string, unknown> = {}): string {
  return JSON.stringify({ ...extra, content_card: contentCard });
}

export function normalizedPart(
  role: string,
  kind: string,
  fields: Partial<NormalizedPart> = {},
): NormalizedPart {
  return {
    role,
    kind,
    text: fields.text ?? null,
    language: fields.language ?? null,
    command: fields.command ?? null,
    cwd: fields.cwd ?? null,
    status: fields.status ?? null,
    exit_code: fields.exit_code ?? null,
    metadata_json: fields.metadata_json ?? null,
  };
}

export function candidateText(candidate: unknown): string {
  let value = text(nested(candidate, [1, 0], ""));
  if (CARD_CONTENT_PLACEHOLDER.test(value)) {
    value = text(nested(candidate, [22, 0], "")) || value;
  }
  return value.replace(ARTIFACT_URL, "").trim();
}

/** 模型思考过程（`candidate[37][0][0]`）。 */
export function candidateThoughts(candidate: unknown): string {
  return text(nested(candidate, [37, 0, 0], ""));
}

function parseFencedCode(value: string, filename: string | null): { language: string | null; code: string } | null {
  const source = text(value);
  if (!source) return null;
  const match = source.match(/^```([A-Za-z0-9_+-]*)\n([\s\S]*?)\n?```$/);
  if (match) {
    return { language: match[1] || inferLanguage(filename), code: match[2].trimEnd() };
  }
  if (/^\s*<!doctype html/i.test(source) || /^\s*<html[\s>]/i.test(source)) {
    return { language: "html", code: source.trimEnd() };
  }
  return null;
}

function inferLanguage(filename: string | null): string | null {
  const lower = String(filename || "").toLowerCase();
  if (lower.endsWith(".html") || lower.endsWith(".htm")) return "html";
  if (lower.endsWith(".css")) return "css";
  if (/\.(m?js|cjs)$/.test(lower)) return "javascript";
  if (lower.endsWith(".jsx")) return "jsx";
  if (lower.endsWith(".ts")) return "typescript";
  if (lower.endsWith(".tsx")) return "tsx";
  if (lower.endsWith(".json")) return "json";
  if (lower.endsWith(".py")) return "python";
  if (lower.endsWith(".go")) return "go";
  if (lower.endsWith(".rs")) return "rust";
  if (lower.endsWith(".java")) return "java";
  if (lower.endsWith(".sql")) return "sql";
  if (lower.endsWith(".md")) return "markdown";
  if (/\.ya?ml$/.test(lower)) return "yaml";
  if (/\.(sh|bash)$/.test(lower)) return "bash";
  return null;
}

const FILENAME_PATTERN = /\.(html?|css|m?js|cjs|jsx|tsx?|json|py|go|rs|java|sql|md|ya?ml|sh|bash|txt)$/i;

function looksLikeCode(value: unknown): boolean {
  const source = text(value);
  return source.startsWith("```") || /^\s*<!doctype html/i.test(source) || /^\s*<html[\s>]/i.test(source);
}

function findFirstString(node: unknown[], predicate: (value: string) => boolean): string | null {
  for (const item of node) {
    if (typeof item === "string" && predicate(item)) return item;
  }
  return null;
}

export function extractArtifactParts(candidate: unknown): NormalizedPart[] {
  const parts: NormalizedPart[] = [];
  const seen = new Set<string>();
  const visit = (node: unknown): void => {
    if (!Array.isArray(node)) return;
    const filename = findFirstString(node, (value) => FILENAME_PATTERN.test(value));
    const codeSource = findFirstString(node, looksLikeCode);
    if (filename && codeSource) {
      const parsed = parseFencedCode(codeSource, filename);
      if (parsed && parsed.code) {
        const fingerprint = `${filename}\n${parsed.code}`;
        if (!seen.has(fingerprint)) {
          seen.add(fingerprint);
          parts.push(
            normalizedPart("assistant", "code_block", {
              text: parsed.code,
              language: parsed.language,
              metadata_json: metadata(
                { type: "code", language: parsed.language },
                { filename },
              ),
            }),
          );
        }
      }
    }
    for (const child of node) visit(child);
  };
  visit(candidate);
  return parts;
}

function isMediaUrl(value: string): boolean {
  return (
    /^https:\/\/lh3\.googleusercontent\.com\/gg\//.test(value) ||
    /^https?:\/\/googleusercontent\.com\/image_generation_content\/\d+/.test(value)
  );
}

const MEDIA_FILENAME = /\.(png|jpe?g|webp|gif|heic|heif|mp4|mov|webm|m4v|pdf)$/i;

export interface MediaRef {
  url: string;
  filename: string | null;
  mime: string | null;
}

export function extractMediaRefs(node: unknown): MediaRef[] {
  const refs: MediaRef[] = [];
  const seen = new Set<string>();
  const visit = (value: unknown, siblings: unknown[] = []): void => {
    if (typeof value === "string" && isMediaUrl(value)) {
      if (seen.has(value)) return;
      seen.add(value);
      refs.push({
        url: value,
        filename:
          (siblings.find((item) => typeof item === "string" && MEDIA_FILENAME.test(item)) as
            | string
            | undefined) ?? null,
        mime:
          (siblings.find(
            (item) => typeof item === "string" && /^(image|video|application\/pdf)\//i.test(item),
          ) as string | undefined) ?? null,
      });
      return;
    }
    if (Array.isArray(value)) {
      for (const child of value) visit(child, value);
    }
  };
  visit(node);
  return refs;
}

export function formatMediaRefs(label: string, refs: MediaRef[]): string {
  if (refs.length === 0) return "";
  const lines = [label];
  refs.forEach((ref, index) => {
    const name = ref.filename || ref.mime || `media-${index + 1}`;
    const mime = ref.mime ? ` (${ref.mime})` : "";
    lines.push(`- [${name}](${ref.url})${mime}`);
  });
  return lines.join("\n");
}

export interface DeepResearchDocument {
  id: string | null;
  title: string | null;
  content: string;
}

/**
 * Deep Research 内联报告（`candidate[30][0]`）。
 * `[30]` 是通用附件块，只有研究文档会在 `[3]` 填任务 id，据此与其它卡片区分。
 */
export function extractDeepResearchDocument(candidate: unknown): DeepResearchDocument | null {
  const document = nested(candidate, [30, 0]);
  if (!Array.isArray(document)) return null;
  if (!nested(document, [3])) return null;

  const id = text(nested(document, [0], ""));
  const title = text(nested(document, [2], ""));
  const content = text(nested(document, [4], "")) || text(nested(document, [17, 0], ""));
  if (!id && !title && !content) return null;

  return { id: id || null, title: title || null, content };
}

export function normalizeTurn(cid: string, rawTurn: unknown, index: number): NormalizedTurn | null {
  const userMedia = extractMediaRefs(nested(rawTurn, [2], []));
  let userText = text(nested(rawTurn, [2, 0, 0], ""));
  if (userMedia.length > 0) {
    userText = [userText, formatMediaRefs("User attachments:", userMedia)]
      .filter(Boolean)
      .join("\n\n");
  }

  const rid = text(nested(rawTurn, [0, 1], "")) || `${cid}-turn-${index + 1}`;
  const parts: NormalizedPart[] = [];
  const seenAnswers = new Set<string>();
  const seenMediaBlocks = new Set<string>();
  const seenThoughts = new Set<string>();
  const seenReports = new Set<string>();

  const candidates = nested(rawTurn, [3, 0], []);
  if (Array.isArray(candidates)) {
    for (const candidate of candidates) {
      const thoughts = candidateThoughts(candidate);
      if (thoughts && !seenThoughts.has(thoughts)) {
        seenThoughts.add(thoughts);
        parts.push(
          normalizedPart("assistant", "text", {
            text: thoughts,
            metadata_json: metadata({
              type: "reasoning",
              format: "markdown",
              semantic_role: "reasoning",
            }),
          }),
        );
      }

      const answer = candidateText(candidate);
      if (answer && !seenAnswers.has(answer)) {
        seenAnswers.add(answer);
        parts.push(
          normalizedPart("assistant", "text", {
            text: answer,
            metadata_json: metadata({ type: "answer", format: "markdown" }),
          }),
        );
      }

      for (const part of extractArtifactParts(candidate)) parts.push(part);

      const report = extractDeepResearchDocument(candidate);
      if (report && report.content && !seenReports.has(report.content)) {
        seenReports.add(report.content);
        parts.push(
          normalizedPart("assistant", "text", {
            text: report.content,
            metadata_json: metadata(
              { type: "answer", format: "markdown" },
              { deep_research: { document_id: report.id, title: report.title } },
            ),
          }),
        );
      }

      const mediaText = formatMediaRefs("Gemini media:", extractMediaRefs(candidate));
      if (mediaText && !seenMediaBlocks.has(mediaText)) {
        seenMediaBlocks.add(mediaText);
        parts.push(
          normalizedPart("tool", "tool", {
            text: mediaText,
            status: "completed",
            metadata_json: metadata({ type: "result", format: "markdown" }),
          }),
        );
      }
    }
  }

  if (!userText) {
    if (parts.length === 0) return null;
    userText = CONTINUATION_PROMPT;
  }

  return {
    external_id: rid,
    turn_index: index,
    user_text: userText,
    title: null,
    started_at: null,
    ended_at: null,
    model: "gemini",
    parts,
  };
}

/** `body[0]` 为原始 turn 数组（逆序存放），按时间正序归一化并丢弃空轮次。 */
export function parseDetailBody(cid: string, body: unknown): NormalizedTurn[] {
  const rawTurns = nested(body, [0], []);
  if (!Array.isArray(rawTurns)) return [];
  const turns: NormalizedTurn[] = [];
  for (const rawTurn of rawTurns.slice().reverse()) {
    const turn = normalizeTurn(cid, rawTurn, turns.length);
    if (turn) turns.push(turn);
  }
  return turns;
}

