import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { formatErrorMessage } from "../../utils/error";
import type { Translator } from "../../i18n/I18nProvider";
import {
  checkConversationTranslationAvailability,
  extractTranslatedTextFromTask,
  startCardTranslationTask,
  translationPhaseFromTask,
  type AiSlotAvailability,
  type ConversationCardTranslationRequest,
  type ConversationPartTranslationUpdateRequest,
  type ConversationTranslationResult,
  type TranslationPhase,
} from "../../services/cardTranslation";
import {
  cancelPublicTask,
  getPublicTask,
  subscribeTaskUpdated,
} from "../../services/taskCenterService";
import { isActiveTaskState, type TaskView } from "../../types/taskCenter";
import type { ConversationContentBlock } from "./ConversationContentCards";
import type { ConversationRecordKind } from "../../types";
import type { ResolvedConversationTranslationSettings } from "../../store/settings/settingsSchema";
import { DEFAULT_CONVERSATION_TRANSLATION_TARGET_LANGUAGE } from "../../store/settings/settingsSchema";

export type TranslationAvailabilityStatus =
  "idle" | "checking" | "available" | "unavailable";

export interface ConversationTranslationTaskController {
  tasks: TaskView[];
  startTranslation: (
    request: ConversationCardTranslationRequest,
  ) => Promise<TaskView>;
  cancelTask: (taskId: string) => Promise<TaskView>;
}

export interface ConversationContentController {
  cancelTranslation(blockId: string): Promise<void>;
  copyBlock(block: ConversationContentBlock): Promise<void>;
  expandedBlockIds: ReadonlySet<string>;
  getTranslatedText(block: ConversationContentBlock): string | undefined;
  getTranslationPhase(blockId: string): TranslationPhase | undefined;
  isCopied(blockId: string): boolean;
  isTranslating(blockId: string): boolean;
  toggleExpanded(blockId: string): void;
  translateBlock(block: ConversationContentBlock): Promise<void>;
  translationAvailability: TranslationAvailabilityStatus;
}

export interface UseConversationContentControllerOptions {
  blocks: readonly ConversationContentBlock[];
  enabled?: boolean;
  onCopyError?: (message: string) => void;
  onTranslationError?: (message: string) => void;
  recordKind: ConversationRecordKind;
  scopeKey?: string;
  t: Translator;
  translationAvailabilityChecker?: () => Promise<AiSlotAvailability>;
  translationSaver?: (
    request: ConversationPartTranslationUpdateRequest,
  ) => Promise<void>;
  translationSettings: ResolvedConversationTranslationSettings;
  translationTaskController?: ConversationTranslationTaskController;
  translator?: (
    request: ConversationCardTranslationRequest,
  ) => Promise<ConversationTranslationResult>;
}

export const DEFAULT_TRANSLATION_SETTINGS: ResolvedConversationTranslationSettings =
  {
    customInstructions: null,
    provider: "cli",
    targetLanguage: DEFAULT_CONVERSATION_TRANSLATION_TARGET_LANGUAGE,
  };

export function useConversationContentController({
  blocks,
  enabled = true,
  onCopyError,
  onTranslationError,
  recordKind,
  scopeKey,
  t,
  translationAvailabilityChecker,
  translationSaver,
  translationSettings = DEFAULT_TRANSLATION_SETTINGS,
  translationTaskController,
  translator,
}: UseConversationContentControllerOptions): ConversationContentController {
  const [expandedBlockIds, setExpandedBlockIds] = useState<Set<string>>(
    new Set(),
  );
  const [copiedBlockId, setCopiedBlockId] = useState<string | null>(null);
  const [translatedBlocks, setTranslatedBlocks] = useState<
    Record<string, string>
  >({});
  const [translatingBlockIds, setTranslatingBlockIds] = useState<Set<string>>(
    new Set(),
  );
  const [translationTaskByBlockId, setTranslationTaskByBlockId] = useState<
    Record<string, string>
  >({});
  const [liveTaskById, setLiveTaskById] = useState<Record<string, TaskView>>(
    {},
  );
  const [translationAvailability, setTranslationAvailability] =
    useState<TranslationAvailabilityStatus>("idle");
  const copiedResetTimerRef = useRef<number | null>(null);
  const handledTerminalTaskIdsRef = useRef(new Set<string>());
  const previousScopeKeyRef = useRef(scopeKey);

  useEffect(() => {
    return () => {
      clearCopiedResetTimer(copiedResetTimerRef);
    };
  }, []);

  useEffect(() => {
    if (previousScopeKeyRef.current === scopeKey) return;
    previousScopeKeyRef.current = scopeKey;
    setExpandedBlockIds(new Set());
    setCopiedBlockId(null);
    setTranslatedBlocks({});
    setTranslatingBlockIds(new Set());
    setTranslationTaskByBlockId({});
    setLiveTaskById({});
    setTranslationAvailability("idle");
    handledTerminalTaskIdsRef.current.clear();
  }, [scopeKey]);

  useEffect(() => {
    if (!enabled || blocks.length === 0) return;
    let cancelled = false;
    setTranslationAvailability("checking");
    const checkAvailability =
      translationAvailabilityChecker ??
      checkConversationTranslationAvailability;
    checkAvailability()
      .then((availability) => {
        if (!cancelled)
          setTranslationAvailability(
            availability.available ? "available" : "unavailable",
          );
      })
      .catch(() => {
        if (!cancelled) setTranslationAvailability("unavailable");
      });
    return () => {
      cancelled = true;
    };
  }, [blocks.length, enabled, scopeKey, translationAvailabilityChecker]);

  // Listen to unified `task-updated` snapshots for silent card-translation pipelines.
  useEffect(() => {
    if (!enabled || translationTaskController) return;
    let active = true;
    let unlisten: (() => void) | undefined;
    void subscribeTaskUpdated((task) => {
      if (!active || task.kind !== "aiexecution") return;
      setLiveTaskById((current) => ({ ...current, [task.id]: task }));
    })
      .then((fn) => {
        if (active) unlisten = fn;
        else fn();
      })
      .catch(() => undefined);
    return () => {
      active = false;
      unlisten?.();
    };
  }, [enabled, translationTaskController]);

  // Safety poll while silent tasks are active so fast terminal transitions that complete
  // before `subscribeTaskUpdated` finishes attaching never hang in `translatingBlockIds`.
  useEffect(() => {
    if (!enabled || translationTaskController) return;
    const pendingTaskIds = Object.values(translationTaskByBlockId);
    if (pendingTaskIds.length === 0) return;
    let cancelled = false;
    const poll = () => {
      for (const taskId of pendingTaskIds) {
        void getPublicTask(taskId)
          .then((snapshot) => {
            if (cancelled || !snapshot) return;
            setLiveTaskById((current) => ({
              ...current,
              [snapshot.id]: snapshot,
            }));
          })
          .catch(() => undefined);
      }
    };
    const timer = window.setInterval(poll, 1000);
    return () => {
      cancelled = true;
      window.clearInterval(timer);
    };
  }, [enabled, translationTaskByBlockId, translationTaskController]);

  const controllerTasks = translationTaskController?.tasks;
  const findTask = useCallback(
    (taskId: string): TaskView | undefined => {
      if (controllerTasks) {
        return controllerTasks.find((candidate) => candidate.id === taskId);
      }
      return liveTaskById[taskId];
    },
    [controllerTasks, liveTaskById],
  );

  // Reflect terminal TaskPipeline results in local UI.
  // Persistence already happened atomically inside the Rust pipeline commit stage
  // (which bumps `StateDomain::Conversations`), so zero frontend write-back happens here.
  useEffect(() => {
    if (!enabled) return;
    for (const [blockId, taskId] of Object.entries(translationTaskByBlockId)) {
      const task = findTask(taskId);
      if (!task || isActiveTaskState(task.state)) continue;
      if (handledTerminalTaskIdsRef.current.has(task.id)) continue;
      handledTerminalTaskIdsRef.current.add(task.id);

      setTranslationTaskByBlockId((current) => {
        if (current[blockId] !== taskId) return current;
        const next = { ...current };
        delete next[blockId];
        return next;
      });
      setTranslatingBlockIds((current) => {
        const next = new Set(current);
        next.delete(blockId);
        return next;
      });

      if (task.state === "canceled") {
        continue;
      }
      const translatedText = extractTranslatedTextFromTask(task);
      const persistedWithoutInlineText =
        task.state === "succeeded" &&
        (!translatedText || translatedText.length === 0) &&
        Boolean(
          task.result &&
          typeof task.result === "object" &&
          (task.result as Record<string, unknown>).persisted === true,
        );
      if (persistedWithoutInlineText) {
        // Large translations (>32 KiB) were persisted atomically in SQLite; skip inline error.
        continue;
      }
      if (task.state === "failed" || translatedText === null) {
        const message =
          task.state === "failed"
            ? (task.errorSummary ??
              task.error_summary ??
              t("conversation.content.translationUnknownError"))
            : t("conversation.content.translationUnknownError");
        onTranslationError?.(
          t("conversation.content.translationFailed", { message }),
        );
        continue;
      }
      setTranslatedBlocks((current) => ({
        ...current,
        [blockId]: translatedText,
      }));
    }
  }, [
    controllerTasks,
    enabled,
    findTask,
    onTranslationError,
    t,
    translationTaskByBlockId,
  ]);

  const copyBlock = useCallback(
    async (block: ConversationContentBlock) => {
      try {
        await writeClipboardText(block.text);
        clearCopiedResetTimer(copiedResetTimerRef);
        setCopiedBlockId(block.id);
        copiedResetTimerRef.current = window.setTimeout(() => {
          setCopiedBlockId((current) =>
            current === block.id ? null : current,
          );
          copiedResetTimerRef.current = null;
        }, 1400);
      } catch (error) {
        onCopyError?.(
          t("conversation.content.copyFailed", {
            message: errorMessage(error),
          }),
        );
      }
    },
    [onCopyError, t],
  );

  const translateBlock = useCallback(
    async (block: ConversationContentBlock) => {
      if (!enabled || translationAvailability !== "available") return;
      setTranslatingBlockIds((current) => new Set(current).add(block.id));
      const request: ConversationCardTranslationRequest = {
        customInstructions: translationSettings.customInstructions,
        partId: block.partId ?? null,
        persist: Boolean(block.partId),
        recordKind,
        targetLanguage: translationSettings.targetLanguage,
        text: block.text,
      };
      try {
        if (translator) {
          const result = await translator(request);
          setTranslatedBlocks((current) => ({
            ...current,
            [block.id]: result.translated_text,
          }));
          if (block.partId && !result.persisted && translationSaver) {
            try {
              await translationSaver({
                partId: block.partId,
                recordKind,
                translatedText: result.translated_text,
              });
            } catch (error) {
              const message = errorMessage(error);
              onTranslationError?.(
                t("conversation.content.translationSaveFailed", { message }),
              );
            }
          }
          return;
        }
        const startTask = translationTaskController
          ? translationTaskController.startTranslation
          : startCardTranslationTask;
        const snapshot = await startTask(request);
        handledTerminalTaskIdsRef.current.delete(snapshot.id);
        if (!translationTaskController) {
          setLiveTaskById((current) => ({
            ...current,
            [snapshot.id]: snapshot,
          }));
        }
        setTranslationTaskByBlockId((current) => ({
          ...current,
          [block.id]: snapshot.id,
        }));
      } catch (error) {
        setTranslatingBlockIds((current) => {
          const next = new Set(current);
          next.delete(block.id);
          return next;
        });
        const message = errorMessage(error);
        onTranslationError?.(
          t("conversation.content.translationFailed", { message }),
        );
      } finally {
        if (translator) {
          setTranslatingBlockIds((current) => {
            const next = new Set(current);
            next.delete(block.id);
            return next;
          });
        }
      }
    },
    [
      enabled,
      onTranslationError,
      recordKind,
      t,
      translationAvailability,
      translationSaver,
      translationSettings.customInstructions,
      translationSettings.targetLanguage,
      translationTaskController,
      translator,
    ],
  );

  const cancelTranslation = useCallback(
    async (blockId: string) => {
      const taskId = translationTaskByBlockId[blockId];
      if (!taskId) return;
      try {
        if (translationTaskController) {
          await translationTaskController.cancelTask(taskId);
        } else {
          const updated = await cancelPublicTask(taskId);
          setLiveTaskById((current) => ({ ...current, [updated.id]: updated }));
        }
      } catch (error) {
        const message = errorMessage(error);
        onTranslationError?.(
          t("conversation.content.translationFailed", { message }),
        );
      }
    },
    [
      onTranslationError,
      t,
      translationTaskController,
      translationTaskByBlockId,
    ],
  );

  const toggleExpanded = useCallback((blockId: string) => {
    setExpandedBlockIds((current) => {
      const next = new Set(current);
      if (next.has(blockId)) next.delete(blockId);
      else next.add(blockId);
      return next;
    });
  }, []);

  return useMemo(
    () => ({
      cancelTranslation,
      copyBlock,
      expandedBlockIds,
      getTranslatedText: (block: ConversationContentBlock) =>
        translatedBlocks[block.id] ?? block.translatedText ?? undefined,
      getTranslationPhase: (blockId: string) => {
        const taskId = translationTaskByBlockId[blockId];
        const task = taskId ? findTask(taskId) : undefined;
        return task && isActiveTaskState(task.state)
          ? translationPhaseFromTask(task)
          : undefined;
      },
      isCopied: (blockId: string) => copiedBlockId === blockId,
      isTranslating: (blockId: string) => {
        const taskId = translationTaskByBlockId[blockId];
        const task = taskId ? findTask(taskId) : undefined;
        return (
          translatingBlockIds.has(blockId) ||
          Boolean(task && isActiveTaskState(task.state))
        );
      },
      toggleExpanded,
      translateBlock,
      translationAvailability,
    }),
    [
      cancelTranslation,
      copiedBlockId,
      copyBlock,
      expandedBlockIds,
      findTask,
      translatedBlocks,
      translatingBlockIds,
      translationAvailability,
      translationTaskByBlockId,
      toggleExpanded,
      translateBlock,
    ],
  );
}

function clearCopiedResetTimer(timerRef: { current: number | null }) {
  if (timerRef.current === null) return;
  window.clearTimeout(timerRef.current);
  timerRef.current = null;
}

async function writeClipboardText(value: string) {
  if (typeof navigator === "undefined" || !navigator.clipboard?.writeText) {
    throw new Error("Clipboard API is unavailable");
  }
  await navigator.clipboard.writeText(value);
}

function errorMessage(error: unknown) {
  return formatErrorMessage(error);
}
