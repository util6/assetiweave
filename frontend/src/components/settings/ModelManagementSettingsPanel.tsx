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
  ModelPricingStatus,
  ModelPricingSyncResult,
  ModelTagDefinition,
  ModelTagUpsertInput,
} from "@/types/usage";
import {
  deleteModelTag,
  getModelPricingCatalog,
  getModelPricingStatus,
  getModelPricingSyncTask,
  rebindModelPricingAlias,
  reorderModelTags,
  saveModelPriceEntry,
  setModelPricingExchangeRate,
  setModelPricingIgnored,
  setModelPricingLock,
  setModelTags,
  updateModelPricingCatalog,
  upsertModelTag,
} from "@/services/usage";
import { isActiveTaskState, type TaskView } from "@/types/taskCenter";
import { useOptionalTaskCenter } from "@/app/backgroundTasks/TaskCenterProvider";
import { taskInvalidationRegistry } from "@/app/backgroundTasks/taskInvalidationRegistry";
import type { SettingsPanelId } from "@/store/settings/settingsSchema";
import {
  classifyRawBinding,
  describePricingSyncProgress,
  isPricingSyncDegraded,
  isPricingSyncTask,
  PRICING_SYNC_CATEGORY,
  resolveCatalogViews,
} from "./modelManagementAdapters";
import { ModelPricingSyncCard } from "./ModelPricingSyncCard";
import type { PricingNoticeMessage } from "./ModelManagementPrimitives";
import { ModelBindingsTable } from "./ModelBindingsTable";
import { BaseModelPricingTable } from "./BaseModelPricingTable";
import { ModelTagManagerBar } from "./ModelTagManagerBar";
import { BaseModelTagsTable } from "./BaseModelTagsTable";

export type ModelManagementView = "bindings" | "pricing" | "tags";

const SYNC_POLL_INTERVAL_MS = 2000;

interface ModelManagementSettingsPanelProps {
  view: ModelManagementView;
  onOpenPanel?: (panelId: SettingsPanelId) => void;
}

export const ModelManagementSettingsPanel: React.FC<
  ModelManagementSettingsPanelProps
> = ({ view, onOpenPanel }) => {
  const [loading, setLoading] = useState<boolean>(true);
  const [status, setStatus] = useState<ModelPricingStatus | null>(null);
  const [catalog, setCatalog] = useState<ModelPricingCatalog | null>(null);

  const [rateInput, setRateInput] = useState<string>("7.25");
  const [savingRate, setSavingRate] = useState<boolean>(false);
  const [rateNotice, setRateNotice] = useState<PricingNoticeMessage | null>(
    null,
  );

  const [syncing, setSyncing] = useState<boolean>(false);
  const [syncNotice, setSyncNotice] = useState<PricingNoticeMessage | null>(
    null,
  );

  const [savingModel, setSavingModel] = useState<boolean>(false);
  const [modelNotice, setModelNotice] = useState<string | null>(null);
  const [savingTag, setSavingTag] = useState<boolean>(false);

  const queryClient = useContext(QueryClientContext);

  const invalidateConversationQueries = useCallback(() => {
    if (queryClient) {
      void queryClient.invalidateQueries({ queryKey: ["tenant"] });
    }
  }, [queryClient]);

  const loadData = useCallback(async () => {
    setLoading(true);
    try {
      const [st, cat] = await Promise.all([
        getModelPricingStatus(),
        getModelPricingCatalog(),
      ]);
      setStatus(st);
      setCatalog(cat);
      setRateInput(String(st.exchangeRate || 7.25));
    } catch (err) {
      setSyncNotice({
        type: "error",
        text: err instanceof Error ? err.message : String(err),
      });
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void loadData();
  }, [loadData]);

  useEffect(() => {
    setModelNotice(null);
  }, [view]);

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
        const detail = (task.result ?? null) as ModelPricingSyncResult | null;
        setSyncNotice({
          type: isPricingSyncDegraded(detail) ? "info" : "success",
          text: detail
            ? `价格同步完成：渠道「${detail.channelUsed}」，更新 ${detail.modelsCount} 款模型参考价（汇率 1 USD = ¥${detail.exchangeRate.toFixed(2)}）${detail.warning ? ` · ${detail.warning}` : ""}`
            : "价格同步完成，已更新本地模型参考价",
        });
        void loadData();
        invalidateConversationQueries();
        return;
      }

      setSyncNotice({
        type: "error",
        text:
          task.errorSummary ||
          (task.state === "canceled"
            ? "价格同步已取消"
            : "网络同步模型价格失败"),
      });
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
      setRateNotice({ type: "error", text: "请输入有效的正数汇率" });
      return;
    }
    setSavingRate(true);
    setRateNotice(null);
    try {
      const updated = await setModelPricingExchangeRate(val);
      setStatus(updated);
      setRateNotice({
        type: "success",
        text: "参考汇率已更新，未锁定底座单价已重算并持久化",
      });
      await loadData();
      invalidateConversationQueries();
    } catch (err) {
      setRateNotice({
        type: "error",
        text: err instanceof Error ? err.message : String(err),
      });
    } finally {
      setSavingRate(false);
    }
  };

  const handleTriggerSync = async () => {
    if (syncing) return;
    setSyncing(true);
    setSyncNotice(null);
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
        setSyncNotice({
          type: "success",
          text: `同步完成：当前渠道「${st.activeChannel}」，汇率 1 USD = ${st.exchangeRate} CNY`,
        });
        invalidateConversationQueries();
      }
    } catch (err) {
      setSyncing(false);
      setSyncProgressText(null);
      setSyncNotice({
        type: "error",
        text: err instanceof Error ? err.message : String(err),
      });
    }
  };

  const runModelMutation = async (
    mutation: () => Promise<unknown>,
    successText: string,
  ) => {
    setSavingModel(true);
    setModelNotice(null);
    try {
      await mutation();
      setModelNotice(successText);
      await loadData();
      invalidateConversationQueries();
    } finally {
      setSavingModel(false);
    }
  };

  const handleSaveModel = (entry: ModelPriceEntry) => {
    const targetId =
      entry.matchedModelId || entry.rawModel || entry.modelPatterns[0] || "";
    return runModelMutation(
      () => saveModelPriceEntry(entry),
      `已更新并锁定底座「${targetId}」的自定义人民币单价`,
    );
  };

  const handleRebindModel = (
    rawModel: string,
    targetModelId: string | null,
  ) =>
    runModelMutation(
      () => rebindModelPricingAlias(rawModel, targetModelId),
      targetModelId
        ? `已将「${rawModel}」手动改绑至底座「${targetModelId}」`
        : `已恢复「${rawModel}」的自动匹配`,
    );

  const handleSetPriceLock = (modelId: string, locked: boolean) =>
    runModelMutation(
      () => setModelPricingLock(modelId, locked),
      locked
        ? `已锁定底座「${modelId}」的当前价格`
        : `已解锁底座「${modelId}」，价格已回落为参考价`,
    );

  const handleSetModelIgnored = (
    rawModel: string,
    provider: string | null,
    ignored: boolean,
  ) =>
    runModelMutation(
      () => setModelPricingIgnored(rawModel, provider, ignored),
      ignored ? `已忽略原始模型「${rawModel}」` : `已恢复原始模型「${rawModel}」`,
    );

  const runTagMutation = async (
    mutation: () => Promise<ModelTagDefinition[]>,
    successText: string,
  ) => {
    setSavingTag(true);
    setModelNotice(null);
    try {
      const updatedTags = await mutation();
      setCatalog((prev) => (prev ? { ...prev, modelTags: updatedTags } : prev));
      setModelNotice(successText);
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
    runTagMutation(
      () => deleteModelTag(tagId),
      "已删除模型标签并清理关联底座",
    );

  const handleReorderModelTags = (tagIds: string[]) =>
    runTagMutation(() => reorderModelTags(tagIds), "已更新模型标签展示优先级");

  const handleSetModelTags = async (baseModelId: string, tagIds: string[]) => {
    setSavingTag(true);
    setModelNotice(null);
    try {
      await setModelTags(baseModelId, tagIds);
      setModelNotice(`已更新底座「${baseModelId}」的模型标签`);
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
          notice={modelNotice}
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
            rateNotice={rateNotice}
            syncNotice={syncNotice}
            onRateInputChange={setRateInput}
            onSaveRate={() => void handleSaveRate()}
            onTriggerSync={() => void handleTriggerSync()}
          />
          <BaseModelPricingTable
            baseModels={baseModels}
            unmatchedRawCount={unmatchedRawCount}
            savingModel={savingModel || savingTag}
            notice={modelNotice}
            onOpenBindings={
              onOpenPanel ? () => onOpenPanel("models.bindings") : undefined
            }
            onSaveModel={handleSaveModel}
            onSetPriceLock={handleSetPriceLock}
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
            unmatchedRawCount={unmatchedRawCount}
            saving={savingTag || savingModel}
            notice={modelNotice}
            onOpenBindings={
              onOpenPanel ? () => onOpenPanel("models.bindings") : undefined
            }
            onSetModelTags={handleSetModelTags}
            onUpsertTag={handleUpsertModelTag}
          />
        </>
      )}
    </div>
  );
};

export default ModelManagementSettingsPanel;
