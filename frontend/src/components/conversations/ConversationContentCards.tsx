import {
  Check,
  CheckCircle2,
  ChevronDown,
  ChevronUp,
  Copy,
  ExternalLink,
  Eye,
  FileText,
  GitCompareArrows,
  GitFork,
  Languages,
  Layers,
  Search,
  X,
  XCircle,
} from "lucide-react";
import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import type { Translator } from "../../i18n/I18nProvider";
import type { TranslationKey } from "../../i18n/messages";
import {
  updateConversationPartTranslation,
  type AiSlotAvailability,
  type ConversationCardTranslationRequest,
  type ConversationTranslationResult,
  type ConversationPartTranslationUpdateRequest,
  type TranslationPhase,
} from "../../services/cardTranslation";
import { revealPath } from "../../services/catalog";
import { notify } from "../../store/notifications/notificationStore";
import { TruncatedText } from "../foundation/TruncatedText";
import {
  DEFAULT_CONVERSATION_CONTENT_VISIBILITY,
  type ConversationContentNode,
  type ConversationContentType,
  type ConversationContentVisibility,
  type ConversationPart,
  type ConversationRecordKind,
} from "../../types";
import {
  DEFAULT_CONVERSATION_CONTENT_CARD_COLORS,
  DEFAULT_CONVERSATION_TRANSLATION_TARGET_LANGUAGE,
  DEFAULT_RESULT_PREVIEW_LINE_LIMIT,
  normalizeConversationTranslationTargetLanguage,
  type ConversationContentCardColorSettings,
  type ResolvedConversationTranslationSettings,
  type ConversationTranslationTargetLanguage,
} from "../../store/settings/settingsSchema";

import { abbreviateHomePath } from "../../utils/path";
import { ShortIdChip } from "../common/ShortIdChip";
import { MarkdownContent } from "./ConversationMarkdown";
import {
  ConversationCardKindIcon,
  resolveConversationCardColor,
  useConversationCardKindRegistry,
  type ConversationCardGroup,
} from "./ConversationCardKindRegistry";
import type { SubagentDispatchPortalViewModel } from "./conversationSubagents";
import { SubagentPortalCard } from "./SubagentPortalCard";
import {
  ConversationDiff,
  summarizeConversationDiff,
} from "./ConversationDiff";
import {
  buildConversationCardPreview,
  clearCopiedResetTimer,
  conversationCardColor,
  conversationCardDomId,
  conversationCardLabel,
  conversationContentVisibilityKey,
  createDeclaredContentBlock,
  errorMessage,
  isFailedResult,
  isSuccessfulCommand,
  isSuccessfulResult,
  legacyRenderer,
  removeRecordKey,
  shouldDisplayContentBlock,
  translationButtonLabel,
  translationPhaseLabel,
  withAlpha,
  writeClipboardText,
  type ConversationContentBlock,
  type ConversationContentBlockSeed,
  type ConversationContentFormat,
  type ConversationDisplayNode,
} from "./conversationContentCardHelpers";

export {
  conversationCardColor,
  conversationCardDomId,
  conversationCardLabel,
  conversationContentVisibilityKey,
  type ConversationContentBlock,
  type ConversationContentBlockSeed,
  type ConversationContentFormat,
  type ConversationDisplayNode,
};

export { DEFAULT_CONVERSATION_CONTENT_VISIBILITY } from "../../types";
export type {
  ConversationContentType,
  ConversationContentVisibility,
} from "../../types";
import {
  useConversationContentController,
  type ConversationContentController,
  type ConversationTranslationTaskController,
  type TranslationAvailabilityStatus,
} from "./useConversationContentController";
import {
  isAmbientActionBlock,
  parseCompactActionItems,
  type ParsedCompactAction,
} from "./compactActionParser";

export type {
  ConversationTranslationTaskController,
  TranslationAvailabilityStatus,
} from "./useConversationContentController";

export function buildConversationContentBlocks(
  parts: ConversationPart[],
  projectedSeeds?: ConversationContentBlockSeed[],
): ConversationContentBlock[] {
  if (projectedSeeds?.length) {
    return projectedSeeds.map(conversationContentBlockSeedToBlock);
  }
  return parts.flatMap(createDeclaredContentBlock);
}

export function buildConversationContentBlocksFromNodes(
  nodes: ConversationContentNode[],
): ConversationContentBlock[] {
  return nodes.map(conversationContentNodeToBlock);
}

/**
 * Groups projected nodes by their source execution without reconstructing a Card index.
 * A single source execution may contain multiple projected command nodes.
 */
export function buildConversationDisplayNodesFromNodes(
  nodes: ConversationContentNode[],
): ConversationDisplayNode[] {
  const displayNodes: ConversationDisplayNode[] = [];
  const executions = new Map<
    string,
    Extract<ConversationDisplayNode, { type: "execution" }>
  >();

  for (const node of nodes) {
    const block = conversationContentNodeToBlock(node);
    if (!node.source_execution_id) {
      displayNodes.push({ type: "card", turnId: node.turn_id, block });
      continue;
    }

    const executionKey = `${node.turn_id}:${node.source_execution_id}`;
    let execution = executions.get(executionKey);
    if (!execution) {
      execution = {
        type: "execution",
        turnId: node.turn_id,
        sourceExecutionId: node.source_execution_id,
        commands: [],
        results: [],
      };
      executions.set(executionKey, execution);
      displayNodes.push(execution);
    }

    if (block.type === "result") {
      execution.results.push(block);
    } else {
      execution.commands.push(block);
    }
  }

  return displayNodes;
}

export function buildConversationDisplayNodesFromBlocks(
  blocks: ConversationContentBlock[],
): ConversationDisplayNode[] {
  return blocks.map((block) => ({ type: "card", turnId: "", block }));
}

function conversationContentBlockSeedToBlock(
  card: ConversationContentBlockSeed,
): ConversationContentBlock {
  return {
    id: card.node_id,
    kind: card.kind,
    partId: card.part_id,
    type: conversationContentVisibilityKey(card.kind, card.semantic_role),
    renderer: card.renderer,
    legacyAnchorIds: card.legacy_anchor_ids,
    role: card.role,
    text: card.body,
    language: card.language,
    cwd: card.cwd,
    status: card.status,
    exitCode: card.exit_code,
    commandLabel: card.command_label,
    translatedText: card.translated_body,
    format: card.renderer === "markdown" ? "markdown" : "plain",
    signal:
      card.renderer !== "accordion" &&
      (card.renderer === "compact_action" || card.semantic_role === "ambient")
        ? "ambient"
        : undefined,
  };
}

function conversationContentNodeToBlock(
  node: ConversationContentNode,
): ConversationContentBlock {
  return {
    id: node.node_id,
    kind: node.node_type,
    partId: node.part_id,
    type: conversationContentVisibilityKey(node.node_type, node.semantic_role),
    renderer: node.renderer,
    legacyAnchorIds: node.legacy_anchor_ids,
    role: node.role,
    text: node.content,
    language: node.language,
    cwd: node.cwd,
    status: node.status,
    exitCode: node.exit_code,
    commandLabel: node.command_label,
    translatedText: node.translated_content,
    format: node.renderer === "markdown" ? "markdown" : "plain",
    signal:
      node.renderer === "accordion"
        ? undefined
        : (node.signal ??
          (node.renderer === "compact_action" ||
          node.semantic_role === "ambient"
            ? "ambient"
            : undefined)),
    filePath: node.file_path,
    toolName: node.tool_name,
  };
}

function isAmbientBlock(block: ConversationContentBlock): boolean {
  return isAmbientActionBlock(block);
}

function isAmbientNode(node: ConversationDisplayNode): boolean {
  if (node.type === "card") {
    return isAmbientBlock(node.block);
  }
  return (
    node.commands.length > 0 &&
    node.commands.every(isAmbientBlock) &&
    node.results.every((r) => isAmbientBlock(r) || !r.text?.trim())
  );
}

function isBlockHighlighted(
  block: ConversationContentBlock,
  activeBlockId?: string | null,
): boolean {
  if (!activeBlockId) return false;
  return (
    activeBlockId === block.id ||
    block.legacyAnchorIds?.includes(activeBlockId) === true
  );
}

function isDisplayNodeHighlighted(
  node: ConversationDisplayNode,
  activeBlockId?: string | null,
): boolean {
  if (!activeBlockId) return false;
  if (node.type === "card") {
    return isBlockHighlighted(node.block, activeBlockId);
  }
  return (
    node.commands.some((b) => isBlockHighlighted(b, activeBlockId)) ||
    node.results.some((b) => isBlockHighlighted(b, activeBlockId))
  );
}

function CompactActionRowSummary({ item }: { item: ParsedCompactAction }) {
  return (
    <div className="flex min-w-0 items-center gap-2">
      {item.icon === "search" ? (
        <Search className="h-3.5 w-3.5 shrink-0 text-on-surface-muted group-hover:text-primary transition-colors" />
      ) : (
        <Eye className="h-3.5 w-3.5 shrink-0 text-on-surface-muted group-hover:text-primary transition-colors" />
      )}
      <span className="shrink-0 rounded-full bg-theme-control/60 px-2 py-0.5 text-label-caps font-mono text-on-surface-variant">
        {item.action}
      </span>
      <TruncatedText
        className="font-mono text-code-xs text-on-surface/90"
        tooltip={abbreviateHomePath(item.rawTarget ?? item.target)}
      >
        {item.target}
      </TruncatedText>
      {item.lineRange ? (
        <span className="shrink-0 rounded-full border border-theme-card-border/50 bg-theme-control/45 px-2 py-0.5 font-mono text-code-xs text-on-surface-muted">
          {item.lineRange}
        </span>
      ) : null}
    </div>
  );
}

const COMPACT_BATCH_PREVIEW_LIMIT = 4;

function CompactActionCard({
  block,
  copied,
  highlighted,
  onCopy,
  t,
}: {
  block: ConversationContentBlock;
  copied?: boolean;
  highlighted?: boolean;
  onCopy?: () => void;
  t: Translator;
}) {
  const [detailsExpanded, setDetailsExpanded] = useState(false);
  const [batchExpanded, setBatchExpanded] = useState(Boolean(highlighted));
  useEffect(() => {
    if (highlighted) {
      setBatchExpanded(true);
    }
  }, [highlighted]);
  const items = parseCompactActionItems(
    block.text || block.commandLabel || "",
    block,
    t,
  );
  const firstItem = items[0];
  const isBatch = items.length > 1;
  const hiddenCount =
    isBatch && !batchExpanded
      ? Math.max(0, items.length - COMPACT_BATCH_PREVIEW_LIMIT)
      : 0;
  const visibleItems =
    hiddenCount > 0 ? items.slice(0, COMPACT_BATCH_PREVIEW_LIMIT) : items;
  const isSuccess =
    block.status !== "failed" && (!block.exitCode || block.exitCode === 0);

  return (
    <div
      className={`group relative flex scroll-mt-32 flex-col rounded-xl border border-theme-card-border/60 bg-theme-card/50 backdrop-blur-xs transition-[background-color,border-color,box-shadow] duration-500 hover:border-theme-control-border hover:bg-theme-card/80 shadow-xs ${
        highlighted
          ? "ring-2 ring-primary/70 shadow-[0_0_0_4px_rgb(var(--color-primary)/0.16)]"
          : ""
      }`}
      data-content-type="compact_action"
      data-conversation-card-id={block.id}
      id={conversationCardDomId(block.id)}
    >
      {visibleItems.map((item, idx) => (
        <div
          className={`flex items-center justify-between gap-2.5 px-3 ${
            isBatch ? "h-8" : "h-9"
          }`}
          key={`${block.id}-row-${idx}`}
        >
          <CompactActionRowSummary item={item} />
          {idx === 0 ? (
            <div className="flex shrink-0 items-center gap-1.5">
              <ShortIdChip
                className="hidden opacity-0 transition-opacity group-hover:opacity-100 sm:inline-flex"
                id={block.partId ?? block.id}
                idKind="block"
                size="sm"
                t={t}
              />
              {isSuccess ? (
                <span
                  className="h-1.5 w-1.5 rounded-full bg-status-create"
                  title="Success"
                />
              ) : (
                <span className="flex items-center gap-1 font-mono text-label-caps text-status-remove">
                  <span className="h-1.5 w-1.5 rounded-full bg-status-remove" />
                  error
                </span>
              )}
              {onCopy && (
                <button
                  className="opacity-0 group-hover:opacity-100 rounded-lg p-1 text-on-surface-muted hover:text-on-surface hover:bg-theme-control/50 transition-all"
                  onClick={onCopy}
                  title={
                    copied ? t("conversation.content.copied") : t("common.copy")
                  }
                  type="button"
                >
                  {copied ? (
                    <Check className="h-3 w-3 text-status-create" />
                  ) : (
                    <Copy className="h-3 w-3" />
                  )}
                </button>
              )}
              {!isBatch && firstItem?.hasDetails && (
                <button
                  className="rounded-lg p-1 text-on-surface-muted hover:text-on-surface hover:bg-theme-control/50 transition-all"
                  onClick={() => setDetailsExpanded((prev) => !prev)}
                  type="button"
                >
                  {detailsExpanded ? (
                    <ChevronUp className="h-3 w-3" />
                  ) : (
                    <ChevronDown className="h-3 w-3" />
                  )}
                </button>
              )}
            </div>
          ) : null}
        </div>
      ))}
      {isBatch && items.length > COMPACT_BATCH_PREVIEW_LIMIT ? (
        <div className="flex items-center border-t border-theme-card-border/40 px-3 py-1">
          <button
            className="inline-flex items-center gap-1 rounded-full px-2 py-0.5 text-code-xs font-medium text-on-surface-muted hover:bg-theme-control/45 hover:text-on-surface transition-colors"
            onClick={() => setBatchExpanded((prev) => !prev)}
            type="button"
          >
            {batchExpanded ? (
              <>
                <ChevronUp className="h-3 w-3" />
                <span>{t("common.collapse")}</span>
              </>
            ) : (
              <>
                <ChevronDown className="h-3 w-3" />
                <span>
                  {t("common.expand")} (+{hiddenCount})
                </span>
              </>
            )}
          </button>
        </div>
      ) : null}
      {!isBatch && detailsExpanded && firstItem?.details ? (
        <div className="border-t border-theme-card-border/40 px-3 py-2 text-code-xs font-mono text-on-surface-variant bg-theme-card/30 whitespace-pre-wrap break-all">
          {firstItem.details}
        </div>
      ) : null}
    </div>
  );
}

function AmbientActionGroup({
  hasHighlightedNode = false,
  nodes,
  renderNode,
  t,
}: {
  hasHighlightedNode?: boolean;
  nodes: ConversationDisplayNode[];
  renderNode: (node: ConversationDisplayNode) => ReactNode;
  t: Translator;
}) {
  const [expanded, setExpanded] = useState(hasHighlightedNode);
  const count = nodes.length;

  useEffect(() => {
    if (hasHighlightedNode) {
      setExpanded(true);
    }
  }, [hasHighlightedNode]);

  return (
    <div className="flex flex-col gap-1.5 overflow-hidden rounded-2xl border border-theme-card-border/70 bg-theme-card/35 p-2 backdrop-blur-xs transition-all shadow-xs">
      <div
        className="flex h-8 cursor-pointer items-center justify-between rounded-xl px-2.5 transition-colors hover:bg-theme-card/60"
        onClick={() => setExpanded((prev) => !prev)}
      >
        <div className="flex items-center gap-2">
          <Layers className="h-3.5 w-3.5 text-on-surface-muted" />
          <span className="text-body-xs font-medium text-on-surface-variant">
            {t("conversation.content.ambientActionCount", { count })}
          </span>
        </div>
        <button
          className="inline-flex items-center gap-1 rounded-full px-2.5 py-0.5 text-body-xs font-medium text-theme-control-fg hover:bg-theme-control/40 transition-colors"
          onClick={(e) => {
            e.stopPropagation();
            setExpanded((prev) => !prev);
          }}
          type="button"
        >
          <span>{expanded ? t("common.collapse") : t("common.expand")}</span>
          {expanded ? (
            <ChevronUp className="h-3 w-3" />
          ) : (
            <ChevronDown className="h-3 w-3" />
          )}
        </button>
      </div>
      {expanded ? (
        <div className="flex flex-col gap-1.5 pt-1">
          {nodes.map((n, idx) => (
            <div key={idx}>{renderNode(n)}</div>
          ))}
        </div>
      ) : null}
    </div>
  );
}

export function ConversationContentCards({
  activeBlockId,
  colors = DEFAULT_CONVERSATION_CONTENT_CARD_COLORS,
  controller,
  onCopyError,
  onCommandPartsVisible,
  onOpenSubagent,
  onTranslationError,
  nodes,
  recordKind = "session",
  resultPreviewLineLimit = DEFAULT_RESULT_PREVIEW_LINE_LIMIT,
  t,
  translationAvailabilityChecker,
  translationSaver = updateConversationPartTranslation,
  translationSettings = DEFAULT_TRANSLATION_SETTINGS,
  translationTaskController,
  translator,
  visibility,
}: {
  activeBlockId?: string | null;
  colors?: ConversationContentCardColorSettings;
  controller?: ConversationContentController;
  onCopyError?: (message: string) => void;
  onCommandPartsVisible?: (partIds: string[]) => void;
  onOpenSubagent?: (portal: SubagentDispatchPortalViewModel) => void;
  onTranslationError?: (message: string) => void;
  nodes: ConversationDisplayNode[];
  recordKind?: ConversationRecordKind;
  resultPreviewLineLimit?: number;
  t: Translator;
  translationAvailabilityChecker?: () => Promise<AiSlotAvailability>;
  translationSaver?: (
    request: ConversationPartTranslationUpdateRequest,
  ) => Promise<void>;
  translationSettings?: ResolvedConversationTranslationSettings;
  translationTaskController?: ConversationTranslationTaskController;
  translator?: (
    request: ConversationCardTranslationRequest,
  ) => Promise<ConversationTranslationResult>;
  visibility: ConversationContentVisibility;
}) {
  const displayNodes = nodes;
  // Resolve every card to its aggregate key first, so a shared switch turns off
  // the same semantic content in every host.
  const isBlockVisible = (block: ConversationContentBlock) =>
    visibility[conversationContentVisibilityKey(block.type)] ?? true;
  const visibleNodes = displayNodes.flatMap(
    (node): ConversationDisplayNode[] => {
      if (node.type === "card") {
        return isBlockVisible(node.block) &&
          shouldDisplayContentBlock(node.block)
          ? [node]
          : [];
      }
      const commands = node.commands.filter(isBlockVisible);
      const results = node.results.filter(
        (block) => isBlockVisible(block) && shouldDisplayContentBlock(block),
      );
      if (commands.length === 1 && results.length === 0) {
        return commands.map((command) => ({
          type: "card",
          turnId: node.turnId,
          block: command,
        }));
      }
      return commands.length > 0 || results.length > 0
        ? [{ ...node, commands, results }]
        : [];
    },
  );
  // Group consecutive ambient nodes BEFORE paginating so runs crossing the
  // 12-item page boundary are never split into two separate groups.
  const allGroupedDisplayItems: (
    | { type: "single"; node: ConversationDisplayNode }
    | { type: "ambient_group"; key: string; nodes: ConversationDisplayNode[] }
  )[] = [];

  let currentAmbientGroup: ConversationDisplayNode[] = [];
  for (const node of visibleNodes) {
    if (isAmbientNode(node)) {
      currentAmbientGroup.push(node);
    } else {
      if (currentAmbientGroup.length >= 2) {
        allGroupedDisplayItems.push({
          type: "ambient_group",
          key: `ambient-group-${allGroupedDisplayItems.length}`,
          nodes: [...currentAmbientGroup],
        });
      } else if (currentAmbientGroup.length === 1) {
        allGroupedDisplayItems.push({
          type: "single",
          node: currentAmbientGroup[0],
        });
      }
      currentAmbientGroup = [];
      allGroupedDisplayItems.push({ type: "single", node });
    }
  }
  if (currentAmbientGroup.length >= 2) {
    allGroupedDisplayItems.push({
      type: "ambient_group",
      key: `ambient-group-${allGroupedDisplayItems.length}`,
      nodes: [...currentAmbientGroup],
    });
  } else if (currentAmbientGroup.length === 1) {
    allGroupedDisplayItems.push({
      type: "single",
      node: currentAmbientGroup[0],
    });
  }

  const [activeBlockGroupIndex, setActiveBlockGroupIndex] = useState(-1);
  const effectiveActiveBlockGroupIndex = useMemo(() => {
    if (!activeBlockId) return -1;
    return allGroupedDisplayItems.findIndex((item) =>
      item.type === "ambient_group"
        ? item.nodes.some((node) =>
            isDisplayNodeHighlighted(node, activeBlockId),
          )
        : isDisplayNodeHighlighted(item.node, activeBlockId),
    );
  }, [activeBlockId, allGroupedDisplayItems]);
  const requiredRenderLimit =
    effectiveActiveBlockGroupIndex >= 0
      ? effectiveActiveBlockGroupIndex + 1
      : activeBlockGroupIndex >= 0
        ? activeBlockGroupIndex + 1
        : 0;
  const [groupRenderLimit, setGroupRenderLimit] = useState(12);
  const effectiveGroupRenderLimit = Math.max(
    groupRenderLimit,
    requiredRenderLimit,
  );
  useEffect(() => {
    if (effectiveActiveBlockGroupIndex < 0) return;
    setActiveBlockGroupIndex((current) =>
      Math.max(current, effectiveActiveBlockGroupIndex),
    );
    setGroupRenderLimit((current) =>
      Math.max(current, effectiveActiveBlockGroupIndex + 1),
    );
  }, [effectiveActiveBlockGroupIndex]);
  const nodeLoadMoreRef = useRef<HTMLDivElement>(null);
  const groupedDisplayItems = allGroupedDisplayItems.slice(
    0,
    effectiveGroupRenderLimit,
  );
  const hasMoreItems =
    groupedDisplayItems.length < allGroupedDisplayItems.length;
  const renderedNodes = groupedDisplayItems.flatMap((item) =>
    item.type === "ambient_group" ? item.nodes : [item.node],
  );
  const visibleBlocks = renderedNodes.flatMap((node) =>
    node.type === "card" ? [node.block] : [...node.commands, ...node.results],
  );

  useEffect(() => {
    if (!onCommandPartsVisible) return;
    const partIds = new Set<string>();
    for (const node of renderedNodes) {
      const commands = node.type === "card" ? [node.block] : node.commands;
      for (const command of commands) {
        if (command.type === "command" && command.partId)
          partIds.add(command.partId);
      }
    }
    if (partIds.size > 0) onCommandPartsVisible([...partIds]);
  }, [onCommandPartsVisible, renderedNodes]);

  useEffect(() => {
    if (!hasMoreItems || typeof IntersectionObserver === "undefined") return;
    const target = nodeLoadMoreRef.current;
    if (!target) return;
    const observer = new IntersectionObserver(
      (entries) => {
        if (!entries.some((entry) => entry.isIntersecting)) return;
        setGroupRenderLimit((current) =>
          Math.min(current + 12, allGroupedDisplayItems.length),
        );
      },
      { rootMargin: "480px 0px" },
    );
    observer.observe(target);
    return () => observer.disconnect();
  }, [allGroupedDisplayItems.length, groupedDisplayItems.length, hasMoreItems]);
  const fallbackController = useConversationContentController({
    blocks: visibleBlocks,
    enabled: controller == null,
    onCopyError,
    onTranslationError,
    recordKind,
    t,
    translationAvailabilityChecker,
    translationSaver,
    translationSettings,
    translationTaskController,
    translator,
  });
  const contentController = controller ?? fallbackController;

  if (visibleBlocks.length === 0) {
    return (
      <div className="rounded-xl border border-dashed border-theme-card-border p-6 text-center text-body-sm text-on-surface-variant">
        {t("conversation.content.hidden")}
      </div>
    );
  }

  return (
    // 显式声明单列 minmax(0, 1fr)：隐式 auto 轨道会被卡片正文里的超长不可断 token
    // （哈希、base64、单行日志）按 min-content 撑宽，导致整个卡片列溢出内容面板。
    <div className="grid grid-cols-[minmax(0,1fr)] gap-3">
      {groupedDisplayItems.map((item) => {
        if (item.type === "ambient_group") {
          return (
            <AmbientActionGroup
              hasHighlightedNode={item.nodes.some((node) =>
                isDisplayNodeHighlighted(node, activeBlockId),
              )}
              key={item.key}
              nodes={item.nodes}
              renderNode={renderDisplayNode}
              t={t}
            />
          );
        }
        return renderDisplayNode(item.node);
      })}
      {hasMoreItems ? (
        <div className="flex justify-center py-2" ref={nodeLoadMoreRef}>
          <button
            className="rounded-xl border border-theme-control-border bg-theme-control/80 px-3 py-1.5 text-body-sm font-semibold text-theme-control-fg transition-colors hover:bg-theme-control-hover"
            onClick={() =>
              setGroupRenderLimit((current) =>
                Math.min(current + 12, allGroupedDisplayItems.length),
              )
            }
            type="button"
          >
            {t("conversation.content.loadMoreActivities")}
          </button>
        </div>
      ) : null}
    </div>
  );

  function renderDisplayNode(node: ConversationDisplayNode) {
    if (node.type === "card") {
      if (node.block.renderer === "subagent_portal" && node.block.portal) {
        return (
          <div
            className="scroll-mt-32"
            data-conversation-card-id={node.block.id}
            id={conversationCardDomId(node.block.id)}
            key={node.block.id}
          >
            <SubagentPortalCard
              onOpen={onOpenSubagent}
              portal={node.block.portal}
              t={t}
            />
          </div>
        );
      }
      if (isAmbientBlock(node.block)) {
        return (
          <CompactActionCard
            block={node.block}
            copied={contentController.isCopied(node.block.id)}
            highlighted={isBlockHighlighted(node.block, activeBlockId)}
            key={node.block.id}
            onCopy={() => void contentController.copyBlock(node.block)}
            t={t}
          />
        );
      }
      return renderContentCard(node.block);
    }
    const executionKey = `${node.turnId}:${node.sourceExecutionId}`;
    if (isAmbientNode(node)) {
      const firstCommand = node.commands[0];
      if (firstCommand) {
        return (
          <CompactActionCard
            block={firstCommand}
            copied={contentController.isCopied(firstCommand.id)}
            highlighted={isDisplayNodeHighlighted(node, activeBlockId)}
            key={executionKey}
            onCopy={() => void contentController.copyBlock(firstCommand)}
            t={t}
          />
        );
      }
    }
    return (
      <ConversationExecutionContent
        key={executionKey}
        node={node}
        renderContentCard={renderContentCard}
        t={t}
      />
    );
  }

  function renderContentCard(block: ConversationContentBlock) {
    return (
      <ConversationContentCard
        block={block}
        colors={colors}
        copied={contentController.isCopied(block.id)}
        expanded={contentController.expandedBlockIds.has(block.id)}
        highlighted={isBlockHighlighted(block, activeBlockId)}
        key={block.id}
        onCopy={() => void contentController.copyBlock(block)}
        onCancelTranslation={() =>
          void contentController.cancelTranslation(block.id)
        }
        onToggleExpanded={() => contentController.toggleExpanded(block.id)}
        onTranslate={() => void contentController.translateBlock(block)}
        resultPreviewLineLimit={resultPreviewLineLimit}
        t={t}
        translatedText={contentController.getTranslatedText(block)}
        translating={contentController.isTranslating(block.id)}
        translationAvailability={contentController.translationAvailability}
        translationPhase={contentController.getTranslationPhase(block.id)}
        translationTargetLanguage={translationSettings.targetLanguage}
      />
    );
  }
}

const COMMAND_RENDER_BATCH_SIZE = 6;
const RESULT_RENDER_BATCH_SIZE = 6;

function ConversationExecutionContent({
  node,
  renderContentCard,
  t,
}: {
  node: Extract<ConversationDisplayNode, { type: "execution" }>;
  renderContentCard: (block: ConversationContentBlock) => ReactNode;
  t: Translator;
}) {
  const [expanded, setExpanded] = useState(false);
  const [renderLimit, setRenderLimit] = useState(COMMAND_RENDER_BATCH_SIZE);
  const [resultRenderLimit, setResultRenderLimit] = useState(
    RESULT_RENDER_BATCH_SIZE,
  );
  const loadMoreRef = useRef<HTMLDivElement>(null);
  const loadMoreResultsRef = useRef<HTMLDivElement>(null);
  const hasFoldedCommands = node.commands.length > 1;
  const visibleCommandCount = expanded
    ? Math.min(renderLimit, node.commands.length)
    : Math.min(1, node.commands.length);
  const hasMore = expanded && visibleCommandCount < node.commands.length;
  const visibleResultCount = Math.min(resultRenderLimit, node.results.length);
  const hasMoreResults = visibleResultCount < node.results.length;

  useEffect(() => {
    if (!hasMore || typeof IntersectionObserver === "undefined") return;
    const target = loadMoreRef.current;
    if (!target) return;
    const observer = new IntersectionObserver(
      (entries) => {
        if (!entries.some((entry) => entry.isIntersecting)) return;
        setRenderLimit((current) =>
          Math.min(current + COMMAND_RENDER_BATCH_SIZE, node.commands.length),
        );
      },
      { rootMargin: "320px 0px" },
    );
    observer.observe(target);
    return () => observer.disconnect();
  }, [hasMore, node.commands.length, visibleCommandCount]);

  useEffect(() => {
    if (!hasMoreResults || typeof IntersectionObserver === "undefined") return;
    const target = loadMoreResultsRef.current;
    if (!target) return;
    const observer = new IntersectionObserver(
      (entries) => {
        if (!entries.some((entry) => entry.isIntersecting)) return;
        setResultRenderLimit((current) =>
          Math.min(current + RESULT_RENDER_BATCH_SIZE, node.results.length),
        );
      },
      { rootMargin: "320px 0px" },
    );
    observer.observe(target);
    return () => observer.disconnect();
  }, [hasMoreResults, node.results.length, visibleResultCount]);

  return (
    <>
      {node.commands.slice(0, visibleCommandCount).map(renderContentCard)}
      {hasFoldedCommands ? (
        <div className="flex justify-end py-1">
          <button
            aria-expanded={expanded}
            className="inline-flex items-center gap-1.5 rounded-md border border-theme-control-border bg-theme-control/80 px-2.5 py-1 text-body-sm font-semibold text-theme-control-fg transition-colors hover:bg-theme-control-hover"
            onClick={() => {
              setExpanded((current) => !current);
              setRenderLimit(COMMAND_RENDER_BATCH_SIZE);
            }}
            type="button"
          >
            {expanded ? <ChevronUp size={15} /> : <ChevronDown size={15} />}
            {expanded
              ? t("conversation.content.collapseCommands")
              : t("conversation.content.expandCommands", {
                  count: node.commands.length - 1,
                })}
          </button>
        </div>
      ) : null}
      {hasMore ? (
        <div className="flex justify-center py-1" ref={loadMoreRef}>
          <button
            className="rounded-md border border-theme-control-border bg-theme-control/80 px-3 py-1.5 text-body-sm font-semibold text-theme-control-fg transition-colors hover:bg-theme-control-hover"
            onClick={() =>
              setRenderLimit((current) =>
                Math.min(
                  current + COMMAND_RENDER_BATCH_SIZE,
                  node.commands.length,
                ),
              )
            }
            type="button"
          >
            {t("conversation.content.loadMoreCommands")}
          </button>
        </div>
      ) : null}
      {node.results.slice(0, visibleResultCount).map(renderContentCard)}
      {hasMoreResults ? (
        <div className="flex justify-center py-1" ref={loadMoreResultsRef}>
          <button
            className="rounded-md border border-theme-control-border bg-theme-control/80 px-3 py-1.5 text-body-sm font-semibold text-theme-control-fg transition-colors hover:bg-theme-control-hover"
            onClick={() =>
              setResultRenderLimit((current) =>
                Math.min(
                  current + RESULT_RENDER_BATCH_SIZE,
                  node.results.length,
                ),
              )
            }
            type="button"
          >
            {t("conversation.content.loadMoreResults")}
          </button>
        </div>
      ) : null}
    </>
  );
}

const DEFAULT_TRANSLATION_SETTINGS: ResolvedConversationTranslationSettings = {
  customInstructions: null,
  provider: "cli",
  targetLanguage: DEFAULT_CONVERSATION_TRANSLATION_TARGET_LANGUAGE,
};

function ConversationContentCard({
  block,
  colors,
  copied,
  expanded,
  highlighted,
  onCancelTranslation,
  onCopy,
  onToggleExpanded,
  onTranslate,
  resultPreviewLineLimit,
  t,
  translatedText,
  translating,
  translationAvailability,
  translationPhase,
  translationTargetLanguage,
}: {
  block: ConversationContentBlock;
  colors: ConversationContentCardColorSettings;
  copied: boolean;
  expanded: boolean;
  highlighted: boolean;
  onCancelTranslation: () => void;
  onCopy: () => void;
  onToggleExpanded: () => void;
  onTranslate: () => void;
  resultPreviewLineLimit: number;
  t: Translator;
  translatedText?: string;
  translating: boolean;
  translationAvailability: TranslationAvailabilityStatus;
  translationPhase?: TranslationPhase;
  translationTargetLanguage: ConversationTranslationTargetLanguage;
}) {
  const renderer = block.renderer ?? legacyRenderer(block.type, block.format);
  const { definitions, groups } = useConversationCardKindRegistry();
  const visibilityKey = conversationContentVisibilityKey(block.type);
  const group: ConversationCardGroup | null =
    groups.find((entry) => entry.groupKey === visibilityKey) ?? null;
  const definition =
    (block.kind ? definitions.get(block.kind) : undefined) ??
    definitions.get(visibilityKey) ??
    (block.type ? definitions.get(block.type) : undefined);
  const label =
    group?.displayLabel ??
    definition?.label ??
    conversationCardLabel(block.type, t);
  const role = t(`conversation.part.role.${block.role}` as TranslationKey);
  const accentColor = resolveConversationCardColor(
    visibilityKey,
    colors,
    group,
  );
  const copyLabel = copied
    ? t("conversation.content.copied")
    : t("conversation.content.copy", { type: label });
  const translationTargetLabel = normalizeConversationTranslationTargetLanguage(
    translationTargetLanguage,
  );
  const translateDisabled =
    renderer === "path" ||
    translationAvailability !== "available" ||
    translating;
  const translateLabel = translationButtonLabel({
    hasTranslation: Boolean(translatedText),
    label,
    status: translationAvailability,
    t,
    targetLanguage: translationTargetLabel,
    translating,
  });
  const resultPresentation =
    block.type === "result" ? describeResultPresentation(block) : undefined;
  const diffSummary =
    renderer === "diff" ? summarizeConversationDiff(block.text) : undefined;
  const preview =
    resultPresentation?.type === "file-change"
      ? {
          hasOverflow: false,
          lines: [],
          visibleLineCount: 0,
          visibleValue: "",
        }
      : buildConversationCardPreview(
          block.text,
          resultPreviewLineLimit,
          expanded,
        );
  const canExpandDiff =
    resultPresentation?.type === "file-change" && block.text.trim().length > 0;
  const canExpandResult =
    canExpandDiff ||
    (resultPresentation?.type !== "success" && preview.hasOverflow);

  return (
    <section
      className={`scroll-mt-32 overflow-hidden rounded-xl border transition-shadow ${
        highlighted
          ? "ring-2 ring-primary/70 shadow-[0_0_0_4px_rgb(var(--color-primary)/0.16)]"
          : ""
      }`}
      data-content-type={block.type}
      data-conversation-card-id={block.id}
      id={conversationCardDomId(block.id)}
      style={{
        backgroundColor: withAlpha(accentColor, "12"),
        borderColor: withAlpha(accentColor, "66"),
      }}
    >
      <header className="conversation-content-header flex flex-wrap items-center justify-between gap-2 px-4 py-2.5">
        <div
          className="flex min-w-0 flex-wrap items-center gap-2 text-label-caps"
          style={{ color: accentColor }}
        >
          {isSuccessfulCommand(block) ? (
            <CheckCircle2 aria-hidden="true" size={15} />
          ) : (
            <ConversationCardKindIcon
              iconHint={definition?.icon_hint}
              kind={block.kind ?? block.type}
              renderer={renderer}
            />
          )}
          <span>{label}</span>
          {block.toolName ? (
            <span
              className="inline-flex items-center rounded-full border border-inherit bg-theme-control/80 px-2 py-0.5 font-mono text-label-caps text-on-surface-variant"
              title={block.toolName}
            >
              {block.toolName}
            </span>
          ) : null}
          {block.commandLabel ? (
            <TruncatedText
              className="max-w-72 rounded-full border border-status-create/55 bg-status-create/10 px-2.5 py-0.5 text-label-caps text-status-create sm:max-w-96"
              data-command-label={block.commandLabel}
              inline
            >
              {block.commandLabel}
            </TruncatedText>
          ) : null}
          {block.type === "command" && block.exitCode != null ? (
            block.exitCode === 0 ? (
              <span
                className="inline-flex items-center gap-1 rounded-full border border-status-create/35 bg-status-create/15 px-2 py-0.5 text-label-caps normal-case text-status-create"
                data-command-status="success"
                data-exit-code={block.exitCode}
                title={t("conversation.content.exitCode", {
                  code: block.exitCode,
                })}
              >
                <Check aria-hidden="true" className="size-3" />
                <span>{t("conversation.content.commandSuccess")}</span>
              </span>
            ) : (
              <span
                className="inline-flex items-center gap-1 rounded-full border border-status-remove/40 bg-status-remove/15 px-2 py-0.5 text-label-caps normal-case text-status-remove"
                data-command-status="failure"
                data-exit-code={block.exitCode}
                title={t("conversation.content.exitCode", {
                  code: block.exitCode,
                })}
              >
                <X aria-hidden="true" className="size-3" />
                <span>{t("conversation.content.commandFailed")}</span>
              </span>
            )
          ) : null}
        </div>
        <div className="flex items-center gap-1.5 text-label-caps">
          <ShortIdChip
            id={block.partId ?? block.id}
            idKind="block"
            size="sm"
            t={t}
          />
          <span className="text-label-caps text-on-surface-muted">{role}</span>
          <button
            aria-label={copyLabel}
            className="inline-grid size-[1em] shrink-0 place-items-center rounded-[3px] text-on-surface-muted transition-colors hover:text-on-surface focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/55"
            onClick={onCopy}
            title={copyLabel}
            type="button"
          >
            {copied ? (
              <Check className="size-[1em]" />
            ) : (
              <Copy className="size-[1em]" />
            )}
          </button>
          <button
            aria-label={translateLabel}
            className="inline-grid size-[1em] shrink-0 place-items-center rounded-[3px] text-on-surface-muted transition-colors enabled:hover:text-on-surface disabled:cursor-not-allowed disabled:opacity-45 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/55"
            disabled={translateDisabled}
            onClick={onTranslate}
            title={translateLabel}
            type="button"
          >
            <Languages
              className={
                translating ? "size-[1em] animate-pulse" : "size-[1em]"
              }
            />
          </button>
        </div>
      </header>
      <div className="px-4 py-3">
        <ConversationCardBody
          block={block}
          label={label}
          text={
            resultPresentation?.type === "file-change"
              ? block.text
              : preview.visibleValue
          }
          expanded={expanded}
          diffSummary={diffSummary}
          resultPresentation={resultPresentation}
          t={t}
        />
        {canExpandResult ? (
          <div className="mt-3 flex flex-wrap items-center justify-between gap-2 rounded-xl border border-inherit bg-theme-card/35 px-3 py-2">
            {canExpandDiff ? (
              <span className="text-code-sm text-on-surface-muted">
                {t("conversation.content.diffSummaryFiles", {
                  count: resultPresentation.summary.files.length,
                })}
              </span>
            ) : (
              <span className="text-code-sm text-on-surface-muted">
                {t("conversation.content.resultPreviewLines", {
                  shown: preview.visibleLineCount,
                  total: preview.lines.length,
                })}
              </span>
            )}
            <button
              aria-expanded={expanded}
              className="rounded-xl border border-theme-control-border bg-theme-control/80 px-2.5 py-1 text-body-sm font-semibold text-theme-control-fg transition-[transform,background-color,border-color,color] duration-200 hover:-translate-y-px hover:bg-theme-control-hover hover:text-on-surface active:translate-y-0"
              onClick={onToggleExpanded}
              type="button"
            >
              {expanded
                ? t("conversation.content.collapseResult")
                : canExpandDiff
                  ? t("conversation.content.viewDiff")
                  : t("conversation.content.expandResult")}
            </button>
          </div>
        ) : null}
        {translatedText ? (
          <div className="mt-3 rounded-xl border border-inherit bg-theme-card/45 px-3 py-3">
            <div className="mb-2 text-label-caps text-on-surface-muted">
              {t("conversation.content.translation", {
                language: translationTargetLabel,
              })}
            </div>
            <MarkdownContent value={translatedText} />
          </div>
        ) : null}
        {translationPhase ? (
          <div
            className="mt-3 flex flex-wrap items-center justify-between gap-2 rounded-xl border border-inherit bg-theme-card/35 px-3 py-2 text-body-sm text-on-surface-variant"
            data-testid={`translation-progress-${block.id}`}
            role="status"
          >
            <span>{translationPhaseLabel(translationPhase, t)}</span>
            <button
              aria-label={t("conversation.content.translationCancel")}
              className="rounded-md border border-theme-control-border bg-theme-control/80 px-2.5 py-1 text-body-sm font-semibold text-theme-control-fg transition-colors hover:bg-theme-control-hover disabled:cursor-not-allowed disabled:opacity-50"
              disabled={
                translationPhase === "cancelling" ||
                translationPhase === "cleaning_up"
              }
              onClick={onCancelTranslation}
              type="button"
            >
              {translationPhase === "cancelling"
                ? t("conversation.content.translationCancelling")
                : t("common.cancel")}
            </button>
          </div>
        ) : null}
        <BlockMetadata block={block} t={t} />
      </div>
    </section>
  );
}

function ConversationCardBody({
  block,
  diffSummary,
  expanded,
  label,
  resultPresentation,
  text,
  t,
}: {
  block: ConversationContentBlock;
  diffSummary?: ReturnType<typeof summarizeConversationDiff>;
  expanded: boolean;
  label: string;
  resultPresentation?: ConversationResultPresentation;
  text: string;
  t: Translator;
}) {
  if (resultPresentation) {
    return (
      <ConversationResultBody
        block={block}
        expanded={expanded}
        diffSummary={diffSummary}
        presentation={resultPresentation}
        text={text}
        t={t}
      />
    );
  }

  return (
    <ConversationStandardCardBody
      block={block}
      diffSummary={diffSummary}
      expanded={expanded}
      label={label}
      text={text}
      t={t}
    />
  );
}

interface SubagentPayload {
  agent_role?: string;
  task?: string;
  child_session_id?: string;
  status?: string;
  model?: string;
  type_name?: string;
  total_subagents?: number;
}

function parseSubagentPayload(text: string): {
  payload: SubagentPayload | null;
  raw: string;
} {
  try {
    const parsed = JSON.parse(text);
    if (parsed && typeof parsed === "object" && !Array.isArray(parsed)) {
      return { payload: parsed as SubagentPayload, raw: text };
    }
  } catch {
    // not JSON
  }
  return { payload: null, raw: text };
}

function SubagentTreeCard({
  block,
  label,
  text,
  t,
}: {
  block: ConversationContentBlock;
  label: string;
  text: string;
  t: Translator;
}) {
  const [open, setOpen] = useState(true);
  const { payload } = parseSubagentPayload(text);
  const roleName =
    payload?.agent_role || payload?.type_name || label || "Subagent";
  const taskText = payload?.task || (payload ? "" : text);
  const status = payload?.status || block.status || "completed";
  const childSessionId = payload?.child_session_id;

  return (
    <div className="overflow-hidden rounded-2xl border border-border/60 bg-theme-card/45 p-3.5 space-y-3 transition-[border-color,background-color] duration-150">
      <div className="flex items-center justify-between gap-3">
        <div className="flex items-center gap-2.5 min-w-0">
          <span className="grid size-7 shrink-0 place-items-center rounded-xl bg-theme-control text-on-surface-variant border border-border/40">
            <GitFork size={14} />
          </span>
          <div className="flex items-center gap-2 min-w-0">
            <TruncatedText className="text-body-sm font-semibold text-on-surface">
              {roleName}
            </TruncatedText>
            <span className="inline-flex items-center gap-1 rounded-full px-2 py-0.5 text-label-caps bg-theme-control/80 text-on-surface-variant border border-border/30">
              <span className="size-1.5 rounded-full bg-status-create" />
              <span>{status}</span>
            </span>
          </div>
        </div>
        <button
          type="button"
          aria-label={
            open ? "Collapse subagent details" : "Expand subagent details"
          }
          onClick={() => setOpen((prev) => !prev)}
          className="inline-flex size-7 shrink-0 items-center justify-center rounded-lg text-on-surface-variant hover:bg-theme-control-hover/70 transition-colors duration-150"
        >
          <ChevronDown
            size={15}
            className={`transition-transform duration-200 ${open ? "rotate-180" : ""}`}
          />
        </button>
      </div>

      {taskText ? (
        <div className="rounded-xl border border-border/40 bg-theme-card/30 p-2.5 text-body-sm text-on-surface-variant">
          <div className="text-label-caps text-on-surface-muted mb-1 font-medium">
            Task
          </div>
          {block.format === "markdown" ? (
            <MarkdownContent value={taskText} />
          ) : (
            <div className="whitespace-pre-wrap break-words [overflow-wrap:anywhere] text-body-sm leading-relaxed">
              {taskText}
            </div>
          )}
        </div>
      ) : null}

      {childSessionId ? (
        <div className="flex items-center gap-2 text-body-sm">
          <span className="text-on-surface-muted text-label-caps">
            Child Session:
          </span>
          <ShortIdChip id={childSessionId} idKind="session" size="sm" t={t} />
        </div>
      ) : null}

      {open && (!taskText || payload) ? (
        <div className="border-t border-border/30 pt-2.5 text-code-sm text-on-surface-variant">
          <pre className="max-h-[24rem] overflow-auto whitespace-pre-wrap break-words rounded-xl bg-theme-card/25 p-2.5 font-mono leading-5">
            <code>{text}</code>
          </pre>
        </div>
      ) : null}
    </div>
  );
}

function ConversationStandardCardBody({
  block,
  diffSummary,
  expanded,
  label,
  text,
  t,
}: {
  block: ConversationContentBlock;
  diffSummary?: ReturnType<typeof summarizeConversationDiff>;
  expanded: boolean;
  label: string;
  text: string;
  t: Translator;
}) {
  const renderer = block.renderer ?? legacyRenderer(block.type, block.format);
  switch (renderer) {
    case "diff":
      return <ConversationDiff summary={diffSummary} value={text} />;
    case "markdown":
      return <MarkdownContent value={text} />;
    case "terminal_output":
      if (block.format === "markdown") {
        return (
          <div
            className="rounded-xl border border-inherit bg-theme-card/45 px-3 py-3"
            data-result-format="markdown"
          >
            <MarkdownContent value={text} />
          </div>
        );
      }
      return (
        <pre className="max-h-[38rem] overflow-auto whitespace-pre-wrap break-words rounded-xl border border-inherit bg-theme-card/45 p-3 text-code-sm leading-6 text-on-surface">
          <code>{text}</code>
        </pre>
      );
    case "path":
      return <LocalPathCardBody label={label} path={text} t={t} />;
    case "json":
    case "code":
      return (
        <pre className="overflow-auto whitespace-pre-wrap break-words text-code-sm leading-6 text-on-surface">
          <code>{text}</code>
        </pre>
      );
    case "command":
    case "plain":
      return (
        <pre className="overflow-auto whitespace-pre-wrap break-words text-code-sm leading-6 text-on-surface">
          <code>{text}</code>
        </pre>
      );
    case "compact_action":
      return <CompactActionCard block={block} t={t} />;
    case "accordion":
      return (
        <details className="group rounded-xl border border-inherit bg-theme-card/35 p-3 transition-colors duration-150 open:bg-theme-card/55">
          <summary className="cursor-pointer list-none flex items-center justify-between text-body-sm font-medium text-on-surface select-none">
            <span>{label}</span>
            <ChevronDown className="size-4 text-on-surface-variant transition-transform duration-200 group-open:rotate-180" />
          </summary>
          <div className="mt-2.5 pt-2 border-t border-border/40 text-body-sm text-on-surface-variant">
            {block.format === "markdown" ? (
              <MarkdownContent value={text} />
            ) : (
              <pre className="overflow-auto whitespace-pre-wrap break-words text-code-sm leading-6 text-on-surface">
                <code>{text}</code>
              </pre>
            )}
          </div>
        </details>
      );
    case "subagent_tree":
      return <SubagentTreeCard block={block} label={label} text={text} t={t} />;
    default: {
      let prettyText = text;
      try {
        prettyText = JSON.stringify(JSON.parse(text), null, 2);
      } catch {
        // keep text as is
      }
      return (
        <div className="rounded-xl border border-border/50 bg-theme-card/30 p-3 space-y-1.5 text-body-sm">
          <div className="flex items-center gap-1.5 text-label-caps text-on-surface-variant font-mono">
            <span>[inspect: {String(renderer)}]</span>
          </div>
          <pre className="max-h-[30rem] overflow-auto whitespace-pre-wrap break-words text-code-sm leading-5 text-on-surface font-mono">
            <code>{prettyText}</code>
          </pre>
        </div>
      );
    }
  }
}

type ConversationResultPresentation =
  | {
      type: "file-change";
      summary: ReturnType<typeof summarizeConversationDiff>;
    }
  | {
      type: "success";
    }
  | {
      type: "failure";
    };

function describeResultPresentation(
  block: ConversationContentBlock,
): ConversationResultPresentation | undefined {
  const renderer = block.renderer ?? legacyRenderer(block.type, block.format);
  if (renderer === "diff") {
    return {
      type: "file-change",
      summary: summarizeConversationDiff(block.text),
    };
  }
  if (isSuccessfulResult(block)) return { type: "success" };
  if (isFailedResult(block)) return { type: "failure" };
  return undefined;
}

function ConversationResultBody({
  block,
  diffSummary,
  expanded,
  presentation,
  text,
  t,
}: {
  block: ConversationContentBlock;
  diffSummary?: ReturnType<typeof summarizeConversationDiff>;
  expanded: boolean;
  presentation: ConversationResultPresentation;
  text: string;
  t: Translator;
}) {
  if (presentation.type === "file-change") {
    return expanded ? (
      <ConversationDiff
        summary={diffSummary ?? presentation.summary}
        value={block.text}
      />
    ) : (
      <FileChangeResultSummary summary={presentation.summary} t={t} />
    );
  }

  if (presentation.type === "success") {
    return (
      <div
        className="flex items-center gap-2 rounded-xl border border-status-create/30 bg-status-create/10 px-3 py-2.5 text-body-sm text-status-create"
        data-result-summary="success"
      >
        <CheckCircle2 aria-hidden="true" size={16} />
        <span>{t("conversation.content.resultSuccess")}</span>
        {block.exitCode != null ? (
          <span>
            · {t("conversation.content.exitCode", { code: block.exitCode })}
          </span>
        ) : null}
      </div>
    );
  }

  return (
    <div className="grid gap-2" data-result-summary="failure">
      <div className="flex items-center gap-2 rounded-xl border border-status-remove/30 bg-status-remove/10 px-3 py-2.5 text-body-sm text-status-remove">
        <XCircle aria-hidden="true" size={16} />
        <span>{t("conversation.content.resultFailed")}</span>
        {block.exitCode != null ? (
          <span>
            · {t("conversation.content.exitCode", { code: block.exitCode })}
          </span>
        ) : null}
      </div>
      {text ? (
        <pre className="max-h-[24rem] overflow-auto whitespace-pre-wrap break-words rounded-xl border border-status-remove/20 bg-status-remove/[0.06] p-3 text-code-sm leading-6 text-on-surface">
          <code>{text}</code>
        </pre>
      ) : null}
    </div>
  );
}

function FileChangeResultSummary({
  summary,
  t,
}: {
  summary: ReturnType<typeof summarizeConversationDiff>;
  t: Translator;
}) {
  return (
    <div className="grid gap-2" data-result-summary="file-change">
      <div className="flex items-center gap-2 text-body-sm font-semibold text-on-surface">
        <GitCompareArrows
          aria-hidden="true"
          size={16}
          className="text-status-update"
        />
        <span>
          {t("conversation.content.changedFiles", {
            count: summary.files.length,
          })}
          <span className="ml-2 font-mono text-code-sm font-normal text-status-create">
            +{summary.additions}
          </span>
          <span className="ml-1 font-mono text-code-sm font-normal text-status-remove">
            -{summary.deletions}
          </span>
        </span>
      </div>
      {summary.files.length > 0 ? (
        <div className="grid gap-1.5 overflow-hidden rounded-xl border border-theme-card-border/55 bg-theme-card/35 p-1.5">
          {summary.files.map((file) => (
            <div
              className="flex items-center gap-3 rounded-md bg-theme-card-header/35 px-3 py-2 font-mono text-code-sm"
              data-diff-summary-file={file.path}
              key={file.path}
            >
              <span className="w-4 shrink-0 text-center text-on-surface-muted">
                {fileStatusMark(file.status, file.binary)}
              </span>
              <TruncatedText className="min-w-0 flex-1 text-on-surface">
                {abbreviateHomePath(file.path)}
              </TruncatedText>
              <span className="shrink-0 text-status-create">
                +{file.additions}
              </span>
              <span className="shrink-0 text-status-remove">
                -{file.deletions}
              </span>
            </div>
          ))}
        </div>
      ) : (
        <div className="rounded-xl border border-theme-card-border bg-theme-card/45 px-3 py-2 text-code-sm text-on-surface-muted">
          {t("conversation.content.diffSummaryUnavailable")}
        </div>
      )}
    </div>
  );
}

function fileStatusMark(
  status: "added" | "deleted" | "modified" | "renamed",
  binary: boolean,
) {
  if (binary) return "B";
  if (status === "added") return "A";
  if (status === "deleted") return "D";
  if (status === "renamed") return "R";
  return "M";
}

function LocalPathCardBody({
  label,
  path,
  t,
}: {
  label: string;
  path: string;
  t: Translator;
}) {
  const revealLabel = t("conversation.content.revealPath", { type: label });

  async function handleReveal() {
    try {
      await revealPath(path);
    } catch (revealError) {
      notify.error(
        t("conversation.content.revealPathFailed", {
          message: errorMessage(revealError),
        }),
        { dedupeKey: `conversation:reveal-path:${path}` },
      );
    }
  }

  return (
    <div className="grid gap-2">
      <button
        aria-label={revealLabel}
        className="flex min-w-0 items-center rounded-xl border border-inherit bg-theme-card/45 px-3 py-2.5 text-left font-mono text-code-sm text-primary transition-[transform,background-color,border-color,color] duration-200 hover:-translate-y-px hover:bg-theme-control hover:text-primary-strong active:translate-y-0 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-primary/55"
        onClick={() => void handleReveal()}
        type="button"
      >
        <TruncatedText>{abbreviateHomePath(path)}</TruncatedText>
      </button>
    </div>
  );
}

function BlockMetadata({
  block,
  t,
}: {
  block: ConversationContentBlock;
  t: Translator;
}) {
  const details = [
    block.language,
    block.cwd ? abbreviateHomePath(block.cwd) : null,
    block.type === "command" ? null : block.status,
    block.type === "command" || block.exitCode == null
      ? null
      : t("conversation.content.exitCode", { code: block.exitCode }),
  ].filter(Boolean);

  if (details.length === 0) return null;

  return (
    <div className="conversation-meta-row mt-3 flex flex-wrap gap-2 pt-3">
      {details.map((detail) => (
        <span
          className="rounded-full border border-inherit bg-theme-card/45 px-2 py-1 font-mono text-code-sm text-on-surface-variant"
          key={String(detail)}
        >
          {detail}
        </span>
      ))}
    </div>
  );
}
