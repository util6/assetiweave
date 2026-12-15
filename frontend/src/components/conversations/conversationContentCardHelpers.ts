import type { Translator } from "../../i18n/I18nProvider";
import type { TranslationKey } from "../../i18n/messages";
import type { AiExecutionPhase } from "../../services/cardTranslation";
import {
  DEFAULT_RESULT_PREVIEW_LINE_LIMIT,
  type ConversationContentCardColorSettings,
} from "../../store/settings/settingsSchema";
import type {
  ConversationCardRenderer,
  ConversationContentType,
  ConversationPart,
  ConversationPartRole,
  ConversationTurnDetail,
} from "../../types";
import {
  ANSWER_CONVERSATION_CARD,
  conversationCardGroupKeyFor,
  isAnswerConversationCardKind,
  resolveConversationCardColor,
} from "./ConversationCardKindRegistry";
import type { SubagentDispatchPortalViewModel } from "./conversationSubagents";
import type { TranslationAvailabilityStatus } from "./useConversationContentController";

export type ConversationContentFormat = "plain" | "markdown";

export interface ConversationContentBlock {
  id: string;
  kind?: string;
  partId?: string;
  type: ConversationContentType;
  renderer?: ConversationCardRenderer;
  legacyAnchorIds?: string[];
  role: ConversationPartRole;
  text: string;
  format?: ConversationContentFormat;
  language?: string | null;
  cwd?: string | null;
  status?: string | null;
  exitCode?: number | null;
  translatedText?: string | null;
  commandLabel?: string | null;
  signal?: "ambient" | "focus" | string | null;
  filePath?: string | null;
  toolName?: string | null;
  /** 子代理锚点卡片的内联视图模型；仅 `subagent_portal` 渲染器使用。 */
  portal?: SubagentDispatchPortalViewModel | null;
}

export type ConversationContentBlockSeed = {
  node_id: string;
  part_id: string;
  adapter_id?: string;
  kind: string;
  semantic_role?: string | null;
  renderer: ConversationCardRenderer;
  role: ConversationPartRole;
  body: string;
  language?: string | null;
  cwd?: string | null;
  status?: string | null;
  exit_code?: number | null;
  translated_body?: string | null;
  command_label?: string | null;
  source_execution_id?: string | null;
  legacy_anchor_ids: string[];
};

export type ConversationDisplayNode =
  | {
      type: "card";
      turnId: string;
      block: ConversationContentBlock;
    }
  | {
      type: "execution";
      turnId: string;
      sourceExecutionId: string;
      commands: ConversationContentBlock[];
      results: ConversationContentBlock[];
    };

const adapterBrowseMarkerPattern =
  /\s*\[AssetIWeave adapter (?:truncated \d+ characters for browsing|compacted low-signal tool output for browsing; original \d+ characters)\.\]/g;

/**
 * Canonical aggregate key used to read and write content visibility.
 *
 * `answer` collapses onto the fixed skeleton key; the legacy `prompt_envelope`
 * accordion keeps its own structural identity (its `ambient` semantic role is a
 * backend fallback, not a declared process kind); every other card resolves onto
 * the aggregate group key, so one switch covers every host declaring the same
 * semantic role.
 */
export function conversationContentVisibilityKey(
  kind: string,
  semanticRole?: string | null,
): string {
  if (isAnswerConversationCardKind(kind, semanticRole)) {
    return ANSWER_CONVERSATION_CARD.groupKey;
  }
  if (kind === "prompt_envelope" || kind.endsWith(".prompt_envelope")) {
    return "prompt_envelope";
  }
  return conversationCardGroupKeyFor(kind, semanticRole);
}

/**
 * Card counts per aggregate visibility key in the given turns, in first-seen
 * order. Feeds the toolbar chip counts and the available-type set.
 */
export function conversationContentTypeCountsForTurns(
  turns: readonly ConversationTurnDetail[],
): Record<string, number> {
  const counts: Record<string, number> = {};
  for (const turnDetail of turns) {
    for (const node of turnDetail.projected_content_nodes) {
      const key = conversationContentVisibilityKey(
        node.node_type,
        node.semantic_role,
      );
      counts[key] = (counts[key] ?? 0) + 1;
    }
  }
  return counts;
}

export function conversationContentTypesForTurns(
  turns: readonly ConversationTurnDetail[],
): ConversationContentType[] {
  return Object.keys(conversationContentTypeCountsForTurns(turns));
}

export function conversationCardDomId(blockId: string) {
  return `conversation-card-${blockId}`;
}

/** Fixed skeleton and structural kinds own an i18n label; declared ones do not. */
const skeletonCardLabelKeys: Record<string, TranslationKey> = {
  answer: "conversation.content.answer",
};

/**
 * Label of a card kind for which no Adapter declaration is known. Declared
 * kinds must read their Manifest label (`ConversationCardGroup.displayLabel` or
 * `definition.label`); this helper only humanizes the aggregate key, so no
 * privileged kind whitelist is needed.
 */
export function conversationCardLabel(kind: string, t: Translator) {
  if (kind === "prompt_envelope" || kind.endsWith(".prompt_envelope")) {
    return t("conversation.content.promptEnvelope");
  }
  const key = conversationContentVisibilityKey(kind);
  const skeletonKey = skeletonCardLabelKeys[key];
  if (skeletonKey) return t(skeletonKey);
  const fallbackKey = `conversation.content.${key}` as TranslationKey;
  const translated = t(fallbackKey);
  if (translated && translated !== fallbackKey) return translated;
  const segments = key.split(".");
  const leaf = segments[segments.length - 1] ?? key;
  return (
    leaf
      .split(/[-_]+/)
      .filter(Boolean)
      .map((word) => word.charAt(0).toUpperCase() + word.slice(1))
      .join(" ") || kind
  );
}

/**
 * Aggregate accent color for a card kind: user-configured colors are keyed by
 * the aggregate group key, and everything else resolves through the
 * palette-bound derivation instead of a fixed per-kind color dictionary.
 */
export function conversationCardColor(
  kind: string,
  colors: ConversationContentCardColorSettings,
  semanticRole?: string | null,
) {
  return resolveConversationCardColor(
    conversationContentVisibilityKey(kind, semanticRole),
    colors,
  );
}

export function translationButtonLabel({
  hasTranslation,
  label,
  status,
  t,
  targetLanguage,
  translating,
}: {
  hasTranslation: boolean;
  label: string;
  status: TranslationAvailabilityStatus;
  t: Translator;
  targetLanguage: string;
  translating: boolean;
}) {
  if (translating) {
    return t("conversation.content.translating");
  }
  if (status === "checking" || status === "idle") {
    return t("conversation.content.translationChecking");
  }
  if (status === "unavailable") {
    return t("conversation.content.translationUnavailable");
  }
  return hasTranslation
    ? t("conversation.content.retranslate", {
        language: targetLanguage,
        type: label,
      })
    : t("conversation.content.translate", {
        language: targetLanguage,
        type: label,
      });
}

export function translationPhaseLabel(phase: AiExecutionPhase, t: Translator) {
  return t(`conversation.content.translationPhase.${phase}` as TranslationKey);
}

export function removeRecordKey<T>(record: Record<string, T>, key: string) {
  if (!(key in record)) return record;
  const next = { ...record };
  delete next[key];
  return next;
}

function normalizeResultPreviewText(value: string) {
  return value.replace(/\r\n?/g, "\n").trimEnd();
}

export function buildConversationCardPreview(
  value: string,
  lineLimit: number,
  expanded: boolean,
) {
  const safeLineLimit = Number.isFinite(lineLimit)
    ? Math.max(1, Math.round(lineLimit))
    : DEFAULT_RESULT_PREVIEW_LINE_LIMIT;
  const formattedValue = normalizeResultPreviewText(value);
  const lines = formattedValue.split("\n");
  const hasOverflow = lines.length > safeLineLimit;

  return {
    hasOverflow,
    lines,
    visibleLineCount: hasOverflow && !expanded ? safeLineLimit : lines.length,
    visibleValue:
      hasOverflow && !expanded
        ? lines.slice(0, safeLineLimit).join("\n")
        : formattedValue,
  };
}

export function clearCopiedResetTimer(timerRef: { current: number | null }) {
  if (timerRef.current === null) return;
  window.clearTimeout(timerRef.current);
  timerRef.current = null;
}

export async function writeClipboardText(value: string) {
  if (typeof navigator === "undefined" || !navigator.clipboard?.writeText) {
    throw new Error("Clipboard API is unavailable");
  }
  await navigator.clipboard.writeText(value);
}

export function errorMessage(error: unknown) {
  return error instanceof Error ? error.message : String(error);
}

export function withAlpha(hexColor: string, alpha: string) {
  return `${hexColor}${alpha}`;
}

export function isSuccessfulCommand(block: ConversationContentBlock) {
  if (block.type !== "command") return false;
  if (block.exitCode === 0) return true;
  return [
    "success",
    "succeeded",
    "completed",
    "complete",
    "done",
    "ok",
  ].includes(block.status?.toLowerCase() ?? "");
}

export function isSuccessfulResult(block: ConversationContentBlock) {
  if (block.type !== "result") return false;
  if (block.exitCode === 0) return true;
  return [
    "success",
    "succeeded",
    "completed",
    "complete",
    "done",
    "ok",
  ].includes(block.status?.toLowerCase() ?? "");
}

export function isFailedResult(block: ConversationContentBlock) {
  if (block.type !== "result") return false;
  if (block.exitCode != null && block.exitCode !== 0) return true;
  return [
    "error",
    "failed",
    "failure",
    "cancelled",
    "canceled",
    "interrupted",
    "timeout",
    "timed_out",
  ].includes(block.status?.toLowerCase() ?? "");
}

export function shouldDisplayContentBlock(block: ConversationContentBlock) {
  if (block.type !== "result") return true;
  const renderer = block.renderer ?? legacyRenderer(block.type, block.format);
  const text = block.text.trim();
  if (renderer === "diff") return text.length > 0;
  if (isSuccessfulResult(block)) return false;
  if (/^(?:\{\}|\[\]|null|undefined)$/i.test(text)) return false;
  return text.length > 0 || isFailedResult(block);
}

export function legacyRenderer(
  type: ConversationContentType,
  format?: ConversationContentFormat,
): ConversationCardRenderer {
  if (type === "command") return "command";
  if (type === "code") return "code";
  if (type === "result") return "terminal_output";
  if (format === "plain") return "plain";
  return "markdown";
}

function createBlock(
  part: ConversationPart,
  type: ConversationContentType,
  value?: string | null,
  suffix: string = type,
  metadataMode: "all" | "command" | "result" = "all",
  overrides: Partial<ConversationContentBlock> = {},
): ConversationContentBlock[] {
  const text = visibleCardText(value) ?? "";
  const hasOverride = (key: keyof ConversationContentBlock) =>
    Object.prototype.hasOwnProperty.call(overrides, key) &&
    overrides[key] !== undefined;
  const status = hasOverride("status") ? overrides.status : part.status;
  const exitCode = hasOverride("exitCode")
    ? overrides.exitCode
    : part.exit_code;
  const renderer = overrides.renderer ?? legacyRenderer(type, overrides.format);
  const statusOnlyResult =
    type === "result" &&
    (status != null || exitCode != null || renderer === "diff");
  if (!text && !statusOnlyResult) return [];

  const signal = overrides.signal ?? part.signal ?? null;
  const filePath = overrides.filePath ?? part.file_path ?? null;
  const toolName = overrides.toolName ?? part.tool_name ?? null;
  const commandLabel = part.command_label ?? null;

  return [
    {
      id: `${part.id}-${suffix}`,
      ...(overrides.kind !== undefined ? { kind: overrides.kind } : {}),
      partId: part.id,
      type,
      renderer,
      role: part.role,
      text,
      commandLabel,
      translatedText: part.translated_text,
      format: overrides.format,
      signal,
      filePath,
      toolName,
      language: hasOverride("language")
        ? overrides.language
        : metadataMode === "result"
          ? null
          : part.language,
      cwd: hasOverride("cwd")
        ? overrides.cwd
        : metadataMode === "result"
          ? null
          : part.cwd,
      status: hasOverride("status")
        ? overrides.status
        : metadataMode === "command"
          ? null
          : part.status,
      exitCode: hasOverride("exitCode")
        ? overrides.exitCode
        : metadataMode === "command"
          ? null
          : part.exit_code,
    },
  ];
}

export function createDeclaredContentBlock(
  part: ConversationPart,
): ConversationContentBlock[] {
  if (!part.content_card) return [];

  const renderer =
    part.content_card.renderer ??
    (part.content_card.kind.endsWith(".answer") ||
    part.content_card.semantic_role === "answer"
      ? "markdown"
      : "plain");
  const declaredType = contentTypeValue(part.content_card.kind);
  if (!declaredType) return [];
  const type = conversationContentVisibilityKey(
    declaredType,
    part.content_card.semantic_role,
  );
  return createBlock(
    part,
    type,
    defaultContentCardText(part, type),
    type,
    "all",
    {
      kind: declaredType,
      renderer,
      format: renderer === "markdown" ? "markdown" : "plain",
    },
  );
}

function contentTypeValue(value: unknown): ConversationContentType | null {
  return typeof value === "string" && /^[a-z0-9][a-z0-9._-]{0,127}$/.test(value)
    ? value
    : null;
}

function defaultContentCardText(
  part: ConversationPart,
  type: ConversationContentType,
) {
  if (type === "command") {
    return part.command?.trim() || part.text;
  }
  return part.text ?? part.command;
}

function visibleCardText(value?: string | null) {
  const text = value?.replace(adapterBrowseMarkerPattern, "").trim();
  return text || undefined;
}
