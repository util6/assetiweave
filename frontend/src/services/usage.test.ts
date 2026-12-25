import { afterEach, describe, expect, it, vi } from "vitest";
import { getConversationUsageDashboard, isTauriRuntime } from "./usage";
import {
  formatDisplayMoney,
  formatMoneyAmount,
  formatUsageCosts,
} from "../types/usage";
import { parseMoneyInput } from "../components/settings/modelManagementAdapters";

const invokeMock = vi.hoisted(() => vi.fn());

vi.mock("@tauri-apps/api/core", () => ({
  invoke: invokeMock,
}));

afterEach(() => {
  vi.unstubAllGlobals();
});

describe("usage service in browser / mock mode", () => {
  it("detects non-tauri runtime correctly in node/vitest", () => {
    expect(isTauriRuntime()).toBe(false);
  });

  it("returns mock dashboard when outside tauri", async () => {
    const data = await getConversationUsageDashboard();
    expect(data).toBeDefined();
    expect(data.hero.totalTokens).toBeGreaterThan(0);
    expect(data.models.length).toBeGreaterThan(0);
    expect(data.sources.length).toBeGreaterThan(0);
    expect(data.dailyTrend.length).toBeGreaterThan(0);
    expect(data.dates.length).toBeGreaterThan(0);
    expect(data.hero.costsByCurrency.length).toBeGreaterThan(0);
    expect("scanStatus" in data).toBe(false);
  });

  it("returns mock model pricing catalog outside tauri", async () => {
    const catalog = await (await import("./usage")).getModelPricingCatalog();
    expect(catalog).toBeDefined();
    expect(catalog.localModels.length).toBeGreaterThan(0);
    expect("models" in catalog).toBe(false);
    expect(catalog.usdToCnyRate).toBeGreaterThan(6.0);
    expect(catalog.activeChannel).toBeDefined();
    const gpt = catalog.localModels.find((m) =>
      m.modelPatterns.some((p) => p.includes("gpt-4o")),
    );
    expect(gpt).toBeDefined();
  });

  it("returns mock pricing status and triggers pricing update task outside tauri", async () => {
    const { getModelPricingStatus, updateModelPricingCatalog } =
      await import("./usage");
    const status = await getModelPricingStatus();
    expect(status).toBeDefined();
    expect(status?.localModelsCount).toBeGreaterThan(0);

    const snapshot = await updateModelPricingCatalog();
    expect(snapshot).toBeDefined();
    expect(snapshot.id).toBeDefined();
    expect(snapshot.state).toBe("succeeded");

    const selectiveSnapshot = await updateModelPricingCatalog(false, [
      "gpt-5.6-luna",
      "gemini-3.8-flash",
    ]);
    expect(selectiveSnapshot.id).toBeDefined();
  });

  it("supports setModelPricingExchangeRate and saveModelPriceEntry outside tauri", async () => {
    const {
      clearModelCustomPrice,
      setModelPricingExchangeRate,
      saveModelPriceEntry,
    } = await import("./usage");
    try {
      const updated = await setModelPricingExchangeRate(7.35);
      expect(updated).toBeDefined();
      expect(updated.exchangeRate).toBe(7.35);

      const saved = await saveModelPriceEntry({
        provider: "openai",
        modelPatterns: ["gpt-4o"],
        currency: "CNY",
        inputPerMillion: 19.0,
        cacheReadPerMillion: 9.5,
        cacheWritePerMillion: 19.0,
        outputPerMillion: 76.0,
        reasoningPerMillion: 0,
      });
      expect(saved).toBeDefined();
    } finally {
      await clearModelCustomPrice("gpt-4o");
      await setModelPricingExchangeRate(7.25);
    }
  });

  it("keeps status.localModelsCount consistent with catalog.localModels.length and provides rich localModels & rawModels", async () => {
    const {
      getModelPricingStatus,
      getModelPricingCatalog,
      getConversationUsageDashboard,
    } = await import("./usage");

    const [status, catalog, dashboard] = await Promise.all([
      getModelPricingStatus(),
      getModelPricingCatalog(),
      getConversationUsageDashboard(),
    ]);

    expect("models" in catalog).toBe(false);
    expect("modelsCount" in status).toBe(false);
    expect(catalog.localModels.length).toBeGreaterThanOrEqual(4);
    expect(status.localModelsCount).toBe(catalog.localModels.length);
    expect(catalog.rawModels?.length).toBeGreaterThanOrEqual(4);
    expect(status.rawModelsCount).toBe(catalog.rawModels?.length);
    expect(catalog.baseModels?.length).toBeGreaterThanOrEqual(3);
    expect(status.baseModelsCount).toBe(catalog.baseModels?.length);

    // Multi-alias raw models deduplicate into one BaseModelEntry
    const geminiBase = catalog.baseModels?.find(
      (b) => b.baseModelId === "gemini-3.8-flash",
    );
    expect(geminiBase).toBeDefined();
    expect(geminiBase?.rawModels.length).toBeGreaterThanOrEqual(2);

    // Unmatched entry sorted at top
    const first = catalog.localModels[0];
    expect(first.matchSource).toBe("unmatched");
    expect(first.matchedModelId).toBeNull();

    // Includes explicit free custom ¥0, auto_matched variant, and ignored dirty string
    expect(
      catalog.localModels.some(
        (m) =>
          m.hasCustomPrice === true &&
          m.inputPerMillion === 0 &&
          m.outputPerMillion === 0 &&
          !m.isIgnored,
      ),
    ).toBe(true);
    expect(
      catalog.localModels.some(
        (m) => m.isIgnored === true && m.matchSource === "ignored",
      ),
    ).toBe(true);
    expect(
      catalog.localModels.some(
        (m) =>
          m.matchSource === "auto_matched" &&
          Boolean(m.rawModel) &&
          Boolean(m.matchedModelId) &&
          m.rawModel !== m.matchedModelId,
      ),
    ).toBe(true);

    // Dashboard models include rawModels arrays
    expect(
      dashboard.models.some(
        (m) => Array.isArray(m.rawModels) && m.rawModels.length > 1,
      ),
    ).toBe(true);
  });

  it("supports rebindModelPricingAlias, clearModelCustomPrice, fillMissingCustomPricesFromApi, and setModelPricingIgnored in mock mode", async () => {
    const {
      clearModelCustomPrice,
      fillMissingCustomPricesFromApi,
      getModelPricingCatalog,
      rebindModelPricingAlias,
      saveModelPriceEntry,
      setModelPricingExchangeRate,
      setModelPricingIgnored,
    } = await import("./usage");

    const before = await getModelPricingCatalog();
    const unmatched = before.localModels!.find(
      (m) => m.matchSource === "unmatched",
    )!;
    expect(unmatched).toBeDefined();
    const rawName = unmatched.rawModel || unmatched.modelPatterns[0];

    // 1. Rebind to an existing reference model
    await rebindModelPricingAlias(rawName, "deepseek-chat");
    let after = await getModelPricingCatalog();
    let rebound = after.localModels!.find(
      (m) => (m.rawModel || m.modelPatterns[0]) === rawName,
    )!;
    expect(rebound.matchedModelId).toBe("deepseek-chat");
    expect(rebound.matchSource).toBe("manual_rebind");
    expect(rebound.isManualRebind).toBe(true);
    expect(rebound.inputPerMillion).toBe(2.0);

    // 2. Edit price -> saves custom price without lock
    await saveModelPriceEntry({
      ...rebound,
      currency: "CNY",
      inputPerMillion: 3.5,
      outputPerMillion: 9.0,
    });
    after = await getModelPricingCatalog();
    rebound = after.localModels!.find(
      (m) => (m.rawModel || m.modelPatterns[0]) === rawName,
    )!;
    expect(rebound.hasCustomPrice).toBe(true);
    expect(rebound.inputPerMillion).toBe(3.5);

    // 3. Clear custom -> reverts to API price
    await clearModelCustomPrice("deepseek-chat");
    after = await getModelPricingCatalog();
    rebound = after.localModels!.find(
      (m) => (m.rawModel || m.modelPatterns[0]) === rawName,
    )!;
    expect(rebound.hasCustomPrice).toBe(false);
    expect(rebound.inputPerMillion).toBe(2.0);

    // 4. Fill missing copies USD API rates verbatim and responds to exchange rate
    await setModelPricingExchangeRate(10.0);
    const fillRes = await fillMissingCustomPricesFromApi();
    expect(fillRes.filledCount).toBeGreaterThanOrEqual(1);
    const filledCatalog = await getModelPricingCatalog();
    const gptBase = filledCatalog.baseModels!.find(
      (b) => b.baseModelId === "gpt-4o",
    )!;
    expect(gptBase.hasCustomPrice).toBe(true);
    expect(gptBase.customCurrency).toBe("USD");
    expect(gptBase.inputPerMillion).toBe(25.0);
    await clearModelCustomPrice("gpt-4o");
    await setModelPricingExchangeRate(7.25);

    // 5. Unbind manual alias -> returns to unmatched
    await rebindModelPricingAlias(rawName, null);
    after = await getModelPricingCatalog();
    rebound = after.localModels!.find(
      (m) => (m.rawModel || m.modelPatterns[0]) === rawName,
    )!;
    expect(rebound.isManualRebind).toBe(false);
    expect(rebound.matchedModelId).toBeNull();
    expect(rebound.matchSource).toBe("unmatched");

    // 6. Ignore and restore
    await setModelPricingIgnored(rawName, unmatched.provider, true);
    after = await getModelPricingCatalog();
    rebound = after.localModels!.find(
      (m) => (m.rawModel || m.modelPatterns[0]) === rawName,
    )!;
    expect(rebound.isIgnored).toBe(true);
    expect(rebound.matchSource).toBe("ignored");

    await setModelPricingIgnored(rawName, unmatched.provider, false);
    after = await getModelPricingCatalog();
    rebound = after.localModels!.find(
      (m) => (m.rawModel || m.modelPatterns[0]) === rawName,
    )!;
    expect(rebound.isIgnored).toBe(false);
    expect(rebound.matchSource).toBe("unmatched");
  });

  it("supports model tag CRUD, reordering, base-model tagging, and cascade delete in mock mode", async () => {
    const {
      deleteModelTag,
      getModelPricingCatalog,
      listModelTags,
      reorderModelTags,
      setModelTags,
      upsertModelTag,
    } = await import("./usage");

    expect(await listModelTags()).toEqual([]);

    const afterCreate1 = await upsertModelTag({
      name: "规划",
      colorTone: "primary",
    });
    expect(afterCreate1).toHaveLength(1);
    const planId = afterCreate1[0].id;

    const afterCreate2 = await upsertModelTag({
      name: "执行",
      colorTone: "neutral",
    });
    expect(afterCreate2).toHaveLength(2);
    const execId = afterCreate2[1].id;

    // 重排顺序
    const reordered = await reorderModelTags([execId, planId]);
    expect(reordered.map((t) => t.id)).toEqual([execId, planId]);

    // 给底座打标（按词典顺序 [execId, planId] 输出）
    await setModelTags("gpt-4o", [planId, execId]);
    let catalog = await getModelPricingCatalog();
    expect(catalog.modelTags?.map((t) => t.id)).toEqual([execId, planId]);
    const gptEntry = catalog.localModels.find((m) => m.rawModel === "gpt-4o");
    expect(gptEntry?.tagIds).toEqual([execId, planId]);

    // 编辑名称
    const renamed = await upsertModelTag({
      id: planId,
      name: "架构规划",
      colorTone: "create",
    });
    expect(renamed.find((t) => t.id === planId)?.name).toBe("架构规划");

    // 级联删除清理词典和模型挂载
    await deleteModelTag(execId);
    catalog = await getModelPricingCatalog();
    expect(
      catalog.localModels.find((m) => m.rawModel === "gpt-4o")?.tagIds,
    ).toEqual([planId]);

    await deleteModelTag(planId);
    catalog = await getModelPricingCatalog();
    expect(catalog.modelTags).toEqual([]);
    expect(
      catalog.localModels.find((m) => m.rawModel === "gpt-4o")?.tagIds,
    ).toEqual([]);
  });

  it("keeps qwen-2.5-free consistent across rawModels and baseModels and hides superseded locked bases on rebind", async () => {
    const { getModelPricingCatalog, rebindModelPricingAlias } =
      await import("./usage");

    const before = await getModelPricingCatalog();
    const rawQwen = before.rawModels?.find(
      (r) => r.rawModel === "qwen-2.5-free",
    );
    expect(rawQwen).toBeDefined();
    expect(rawQwen?.matchSource).toBe("auto_matched");
    expect(rawQwen?.matchedModelId).toBe("qwen-2.5-free");

    const baseQwen = before.baseModels?.find(
      (b) => b.baseModelId === "qwen-2.5-free",
    );
    expect(baseQwen).toBeDefined();
    expect(baseQwen?.rawModels).toEqual(["qwen-2.5-free"]);
    expect(baseQwen?.hasCustomPrice).toBe(true);

    try {
      await rebindModelPricingAlias("qwen-2.5-free", "deepseek-chat");
      const reboundCatalog = await getModelPricingCatalog();
      expect(
        reboundCatalog.baseModels?.some(
          (b) => b.baseModelId === "qwen-2.5-free",
        ),
      ).toBe(false);
      const deepseekBase = reboundCatalog.baseModels?.find(
        (b) => b.baseModelId === "deepseek-chat",
      );
      expect(deepseekBase?.rawModels).toContain("qwen-2.5-free");
    } finally {
      await rebindModelPricingAlias("qwen-2.5-free", null);
    }
  });

  it("supports get/set/reset model pricing catalog source outside tauri", async () => {
    const {
      DEFAULT_MODEL_PRICING_SOURCE,
      getModelPricingCatalogSource,
      resetModelPricingCatalogSource,
      setModelPricingCatalogSource,
    } = await import("./modelPricingSource");

    const initial = await getModelPricingCatalogSource();
    expect(initial.origin).toBe("default");
    expect(initial.source).toBe(DEFAULT_MODEL_PRICING_SOURCE);

    const updated = await setModelPricingCatalogSource(
      "https://models.dev/api.json",
    );
    expect(updated.origin).toBe("database");
    expect(updated.source).toBe("https://models.dev/api.json");

    const reset = await resetModelPricingCatalogSource();
    expect(reset.origin).toBe("default");
    expect(reset.source).toBe(DEFAULT_MODEL_PRICING_SOURCE);
  });
});

describe("money precision formatting", () => {
  it("keeps at least 2 and at most 6 decimals while trimming trailing zeros", () => {
    expect(formatMoneyAmount(18.13)).toBe("18.13");
    expect(formatMoneyAmount(0)).toBe("0.00");
    expect(formatMoneyAmount(0.005)).toBe("0.005");
    expect(formatMoneyAmount(0.000725)).toBe("0.000725");
    expect(formatMoneyAmount(18.125)).toBe("18.125");
    expect(formatMoneyAmount(1.2345674)).toBe("1.234567");
    expect(formatDisplayMoney(18.13)).toBe("18.13");
    expect(formatDisplayMoney(0.000725)).toBe("0.00");
    expect(formatUsageCosts([{ currency: "CNY", amount: 0.000725 }])).toBe(
      "¥0.00",
    );
    expect(formatUsageCosts([])).toBe("-");
  });

  it("validates price input up to 6 decimals", () => {
    expect(parseMoneyInput("0.000725")).toBe(0.000725);
    expect(parseMoneyInput("18.13")).toBe(18.13);
    expect(parseMoneyInput("0.1234567")).toBeNull();
    expect(parseMoneyInput("-1")).toBeNull();
    expect(parseMoneyInput("abc")).toBeNull();
  });
});
