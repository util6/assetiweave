import React, {
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { QueryClientContext } from "@tanstack/react-query";
import { AppSkeleton } from "@/components/foundation/skeleton";
import type {
  ModelPriceEntry,
  ModelPricingCatalog,
  ModelPricingSource,
  ModelPricingStatus,
  ModelTagDefinition,
  ModelTagUpsertInput,
} from "@/types/usage";
import { notify } from "@/store/notifications/notificationStore";
import {
  clearModelCustomPrice,
  deleteModelTag,
  fillMissingCustomPricesFromApi,
  getModelPricingCatalog,
  getModelPricingStatus,
  getModelPricingSyncTask,
  rebindModelPricingAlias,
  reorderModelTags,
  saveModelPriceEntry,
  setModelPricingExchangeRate,
  setModelPricingIgnored,
  setModelTags,
  updateModelPricingCatalog,
  upsertModelTag,
} from "@/services/usage";
import {
  getModelPricingCatalogSource,
  resetModelPricingCatalogSource,
  setModelPricingCatalogSource,
} from "@/services/modelPricingSource";
import { isActiveTaskState, type TaskView } from "@/types/taskCenter";
import { useOptionalTaskCenter } from "@/app/backgroundTasks/TaskCenterProvider";
import { taskInvalidationRegistry } from "@/app/backgroundTasks/taskInvalidationRegistry";
import {
  classifyRawBinding,
  describePricingSyncProgress,
  isPricingSyncTask,
  PRICING_SYNC_CATEGORY,
  resolveCatalogViews,
} from "./modelManagementAdapters";
import { conversationKeys } from "@/app/query/conversationQueries";
import { usageKeys } from "@/app/query/usageQueries";
import { ModelPricingSyncCard } from "./ModelPricingSyncCard";
import { ModelBindingsTable } from "./ModelBindingsTable";
import { BaseModelPricingTable } from "./BaseModelPricingTable";
import { ModelTagManagerBar } from "./ModelTagManagerBar";
import { BaseModelTagsTable } from "./BaseModelTagsTable";

export type ModelManagementView = "bindings" | "pricing" | "tags";

const SYNC_POLL_INTERVAL_MS = 2000;

interface ModelManagementSettingsPanelProps {
  view: ModelManagementView;
  onUnmatchedCountChange?: (count: number) => void;
}

export const ModelManagementSettingsPanel: React.FC<
  ModelManagementSettingsPanelProps
> = ({ view, onUnmatchedCountChange }) => {
  const [loading, setLoading] = useState<boolean>(true);
  const [status, setStatus] = useState<ModelPricingStatus | null>(null);
  const [catalog, setCatalog] = useState<ModelPricingCatalog | null>(null);

  const [rateInput, setRateInput] = useState<string>("7.25");
  const [savingRate, setSavingRate] = useState<boolean>(false);

  const [sourceConfig, setSourceConfig] = useState<ModelPricingSource | null>(
    null,
  );
  const [sourceDraft, setSourceDraft] = useState<string>("");
  const [savingSource, setSavingSource] = useState<boolean>(false);

  const [syncing, setSyncing] = useState<boolean>(false);

  const [savingModel, setSavingModel] = useState<boolean>(false);
  const [savingTag, setSavingTag] = useState<boolean>(false);

  const queryClient = useContext(QueryClientContext);

  const invalidateConversationQueries = useCallback(() => {
    if (queryClient) {
      void queryClient.invalidateQueries({ queryKey: conversationKeys.root() });
      void queryClient.invalidateQueries({ queryKey: usageKeys.root() });
    }
  }, [queryClient]);

  const loadData = useCallback(async () => {
    setLoading(true);
    try {
      const [st, cat, src] = await Promise.all([
        getModelPricingStatus(),
        getModelPricingCatalog(),
        getModelPricingCatalogSource(),
      ]);
      setStatus(st);
      setCatalog(cat);
      setRateInput(String(st.exchangeRate || 7.25));
      setSourceConfig(src);
      setSourceDraft(src.source);
    } catch (err) {
      notify.error(err instanceof Error ? err.message : String(err), {
        dedupeKey: "model-pricing-load-error",
      });
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void loadData();
  }, [loadData]);

  const taskCenter = useOptionalTaskCenter();
  const [syncProgressText, setSyncProgressText] = useState<string | null>(null);
  const watchedTaskIdRef = useRef<string | null>(null);
  const finalizedTaskIdsRef = useRef<Set<string>>(new Set());

  const pricingSyncTasks = useMemo(
    () => (taskCenter?.tasks ?? []).filter(isPricingSyncTask),
    [taskCenter?.tasks],
  );

  const applyTerminalTask = useCallback(
    (task: TaskView) => {
      if (finalizedTaskIdsRef.current.has(task.id)) return;
      finalizedTaskIdsRef.current.add(task.id);
      watchedTaskIdRef.current = null;
      setSyncing(false);
      setSyncProgressText(null);

      if (task.state === "succeeded") {
        void loadData();
        invalidateConversationQueries();
      }
    },
    [loadData, invalidateConversationQueries],
  );

  useEffect(() => {
    const running = pricingSyncTasks.find((task) =>
      isActiveTaskState(task.state),
    );
    if (running) {
      watchedTaskIdRef.current = running.id;
      setSyncing(true);
      setSyncProgressText(describePricingSyncProgress(running));
      return;
    }

    const watchedId = watchedTaskIdRef.current;
    if (!watchedId) {
      setSyncing(false);
      setSyncProgressText(null);
      return;
    }
    const finished = pricingSyncTasks.find((task) => task.id === watchedId);
    if (!finished || isActiveTaskState(finished.state)) return;
    applyTerminalTask(finished);
  }, [pricingSyncTasks, applyTerminalTask]);

  useEffect(() => {
    if (taskCenter) return;
    let cancelled = false;
    void (async () => {
      const task = await getModelPricingSyncTask();
      if (cancelled || !task) return;
      if (isActiveTaskState(task.state)) {
        watchedTaskIdRef.current = task.id;
        setSyncing(true);
        setSyncProgressText(describePricingSyncProgress(task));
      } else if (watchedTaskIdRef.current === task.id) {
        applyTerminalTask(task);
      }
    })().catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [taskCenter, applyTerminalTask]);

  useEffect(() => {
    if (!syncing) return;
    const interval = window.setInterval(() => {
      void (async () => {
        try {
          const task = await getModelPricingSyncTask();
          if (!task) return;
          if (isActiveTaskState(task.state)) {
            setSyncProgressText(describePricingSyncProgress(task));
            return;
          }
          applyTerminalTask(task);
        } catch {
          // 轮询失败不打扰用户，等待下一次 tick 或事件恢复。
        }
      })();
    }, SYNC_POLL_INTERVAL_MS);
    return () => window.clearInterval(interval);
  }, [syncing, applyTerminalTask]);

  useEffect(
    () =>
      taskInvalidationRegistry.register(PRICING_SYNC_CATEGORY, async () => {
        await loadData();
        invalidateConversationQueries();
      }),
    [loadData, invalidateConversationQueries],
  );

  const handleSaveRate = async () => {
    const val = parseFloat(rateInput);
    if (Number.isNaN(val) || val <= 0) {
      notify.error("请输入有效的正数汇率", {
        dedupeKey: "model-pricing-rate-error",
      });
      return;
    }
    setSavingRate(true);
    try {
      const updated = await setModelPricingExchangeRate(val);
      setStatus(updated);
      notify.success(
        "参考汇率已更新，所有 USD 的 API 与自定义单价将按新汇率实时折算",
        {
          dedupeKey: "model-pricing-rate-success",
        },
      );
      await loadData();
      invalidateConversationQueries();
    } catch (err) {
      notify.error(err instanceof Error ? err.message : String(err), {
        dedupeKey: "model-pricing-rate-error",
      });
    } finally {
      setSavingRate(false);
    }
  };

  const handleTriggerSync = async () => {
    if (syncing) return;
    setSyncing(true);
    try {
      const task = await updateModelPricingCatalog(true);
      watchedTaskIdRef.current = task.id;
      const running = isActiveTaskState(task.state);
      setSyncing(running);
      if (!running) {
        finalizedTaskIdsRef.current.add(task.id);
        watchedTaskIdRef.current = null;
        setSyncProgressText(null);
        const [st, cat] = await Promise.all([
          getModelPricingStatus(),
          getModelPricingCatalog(),
        ]);
        setStatus(st);
        setCatalog(cat);
        invalidateConversationQueries();
      }
    } catch (err) {
      setSyncing(false);
      setSyncProgressText(null);
      notify.error(err instanceof Error ? err.message : String(err), {
        dedupeKey: "model-pricing-sync-error",
      });
    }
  };

  const applySourceChange = async (
    action: () => Promise<ModelPricingSource>,
    successMessage: string,
  ) => {
    setSavingSource(true);
    try {
      const updated = await action();
      setSourceConfig(updated);
      setSourceDraft(updated.source);
      notify.success(successMessage, {
        dedupeKey: "model-pricing-source-success",
      });
      await handleTriggerSync();
    } catch (err) {
      notify.error(err instanceof Error ? err.message : String(err), {
        dedupeKey: "model-pricing-source-error",
      });
    } finally {
      setSavingSource(false);
    }
  };

  const handleSaveSource = () => {
    const trimmed = sourceDraft.trim();
    if (!trimmed) {
      notify.error("价格源地址不能为空", {
        dedupeKey: "model-pricing-source-error",
      });
      return;
    }
    return applySourceChange(
      () => setModelPricingCatalogSource(trimmed),
      "模型价格目录源已保存，正在同步最新价格",
    );
  };

  const handleResetSource = () =>
    applySourceChange(
      () => resetModelPricingCatalogSource(),
      "已恢复默认模型价格目录源，正在同步最新价格",
    );

  const runModelMutation = async (
    mutation: () => Promise<unknown>,
    successText: string,
  ) => {
    setSavingModel(true);
    try {
      await mutation();
      notify.success(successText, { dedupeKey: "model-management-success" });
      await loadData();
      invalidateConversationQueries();
    } finally {
      setSavingModel(false);
    }
  };

  const handleSaveModel = (entry: ModelPriceEntry) => {
    const targetId =
      entry.matchedModelId || entry.rawModel || entry.modelPatterns[0] || "";
    const curLabel = entry.currency === "USD" ? "USD" : "CNY";
    return runModelMutation(
      () => saveModelPriceEntry(entry),
      `已保存底座「${targetId}」的自定义 ${curLabel} 单价`,
    );
  };

  const handleRebindModel = (rawModel: string, targetModelId: string | null) =>
    runModelMutation(
      () => rebindModelPricingAlias(rawModel, targetModelId),
      targetModelId
        ? `已将「${rawModel}」手动改绑至底座「${targetModelId}」`
        : `已恢复「${rawModel}」的自动匹配`,
    );

  const handleClearCustomPrice = (modelId: string) =>
    runModelMutation(
      () => clearModelCustomPrice(modelId),
      `已清空底座「${modelId}」的自定义价`,
    );

  const handleFillMissingCustomPrices = async () => {
    setSavingModel(true);
    try {
      const result = await fillMissingCustomPricesFromApi();
      notify.success(
        result.filledCount > 0
          ? `已为 ${result.filledCount} 个未自定义底座填入 API 参考价`
          : "暂无可填入 API 参考价的未自定义底座",
        { dedupeKey: "model-management-success" },
      );
      await loadData();
      invalidateConversationQueries();
    } finally {
      setSavingModel(false);
    }
  };

  const handleSetModelIgnored = (
    rawModel: string,
    provider: string | null,
    ignored: boolean,
  ) =>
    runModelMutation(
      () => setModelPricingIgnored(rawModel, provider, ignored),
      ignored
        ? `已忽略原始模型「${rawModel}」`
        : `已恢复原始模型「${rawModel}」`,
    );

  const runTagMutation = async (
    mutation: () => Promise<ModelTagDefinition[]>,
    successText: string,
  ) => {
    setSavingTag(true);
    try {
      const updatedTags = await mutation();
      setCatalog((prev) => (prev ? { ...prev, modelTags: updatedTags } : prev));
      notify.success(successText, { dedupeKey: "model-management-success" });
      await loadData();
      invalidateConversationQueries();
    } finally {
      setSavingTag(false);
    }
  };

  const handleUpsertModelTag = (input: ModelTagUpsertInput) =>
    runTagMutation(
      () => upsertModelTag(input),
      input.id ? `已更新标签「${input.name}」` : `已创建标签「${input.name}」`,
    );

  const handleDeleteModelTag = (tagId: string) =>
    runTagMutation(() => deleteModelTag(tagId), "已删除模型标签并清理关联底座");

  const handleReorderModelTags = (tagIds: string[]) =>
    runTagMutation(() => reorderModelTags(tagIds), "已更新模型标签展示优先级");

  const handleSetModelTags = async (baseModelId: string, tagIds: string[]) => {
    setSavingTag(true);
    try {
      await setModelTags(baseModelId, tagIds);
      notify.success(`已更新底座「${baseModelId}」的模型标签`, {
        dedupeKey: "model-management-success",
      });
      await loadData();
      invalidateConversationQueries();
    } finally {
      setSavingTag(false);
    }
  };

  const { rawModels, baseModels } = useMemo(
    () => resolveCatalogViews(catalog),
    [catalog],
  );

  const unmatchedRawCount = useMemo(
    () =>
      rawModels.filter((item) => classifyRawBinding(item) === "unmatched")
        .length,
    [rawModels],
  );

  useEffect(() => {
    if (!catalog) return;
    onUnmatchedCountChange?.(unmatchedRawCount);
  }, [catalog, onUnmatchedCountChange, unmatchedRawCount]);

  if (loading && !catalog) {
    return (
      <div className="mx-auto w-full max-w-5xl py-8">
        <AppSkeleton layout="cards" label="正在装载模型管理配置..." />
      </div>
    );
  }

  return (
    <div className="mx-auto w-full max-w-5xl space-y-5 pb-8">
      {view === "bindings" && (
        <ModelBindingsTable
          rawModels={rawModels}
          baseModels={baseModels}
          savingModel={savingModel || savingTag}
          onRebindModel={handleRebindModel}
          onSetModelIgnored={handleSetModelIgnored}
        />
      )}

      {view === "pricing" && (
        <>
          <ModelPricingSyncCard
            status={status}
            baseModelsCount={baseModels.length}
            rateInput={rateInput}
            savingRate={savingRate}
            syncing={syncing}
            syncProgressText={syncProgressText}
            onRateInputChange={setRateInput}
            onSaveRate={() => void handleSaveRate()}
            onTriggerSync={() => void handleTriggerSync()}
            sourceConfig={sourceConfig}
            sourceDraft={sourceDraft}
            savingSource={savingSource}
            onSourceDraftChange={setSourceDraft}
            onSaveSource={() => void handleSaveSource()}
            onResetSource={() => void handleResetSource()}
          />
          <BaseModelPricingTable
            baseModels={baseModels}
            savingModel={savingModel || savingTag}
            onSaveModel={handleSaveModel}
            onClearCustomPrice={handleClearCustomPrice}
            onFillMissingCustomPrices={handleFillMissingCustomPrices}
          />
        </>
      )}

      {view === "tags" && (
        <>
          <ModelTagManagerBar
            modelTags={catalog?.modelTags ?? []}
            baseModels={baseModels}
            saving={savingTag || savingModel}
            onUpsertTag={handleUpsertModelTag}
            onDeleteTag={handleDeleteModelTag}
            onReorderTags={handleReorderModelTags}
          />
          <BaseModelTagsTable
            baseModels={baseModels}
            modelTags={catalog?.modelTags ?? []}
            saving={savingTag || savingModel}
            onSetModelTags={handleSetModelTags}
            onUpsertTag={handleUpsertModelTag}
          />
        </>
      )}
    </div>
  );
};

export default ModelManagementSettingsPanel;
