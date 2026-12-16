import { invoke } from "@tauri-apps/api/core";
import { isTauriRuntime } from "./runtime";
import type { TaskView } from "../types/taskCenter";
import { roundMoneyAmount } from "../types/usage";
import type {
  BaseModelEntry,
  ModelPriceEntry,
  ModelPricingCatalog,
  ModelPricingStatus,
  ModelTagDefinition,
  ModelTagUpsertInput,
  RawModelBindingEntry,
  RawModelMatchSource,
  UsageDashboardDto,
  UsageDashboardFilter,
} from "../types/usage";

export { isTauriRuntime };

const DEFAULT_MOCK_DASHBOARD: UsageDashboardDto = {
  hero: {
    totalTokens: 3330000000,
    totalInputTokens: 3322000000,
    totalOutputTokens: 7900000,
    cacheReadTokens: 3218000000,
    cacheWriteTokens: 0,
    reasoningTokens: 120000,
    requestsCount: 22938,
    costsByCurrency: [{ currency: "USD", amount: 555.6927 }],
    apiCostsByCurrency: [{ currency: "USD", amount: 584.0827 }],
    costCoveredTokens: 3330000000,
    costCoverageRatio: 1.0,
    costCoveredRequests: 22938,
  },
  dailyTrend: [
    {
      date: "2026-08-16",
      totalTokens: 85503000,
      requestsCount: 545,
      inputTokens: 85111000,
      outputTokens: 392000,
      cacheTokens: 82404000,
      costsByCurrency: [{ currency: "USD", amount: 14.2 }],
      apiCostsByCurrency: [{ currency: "USD", amount: 15.1 }],
    },
    {
      date: "2026-08-20",
      totalTokens: 328000000,
      requestsCount: 2271,
      inputTokens: 325000000,
      outputTokens: 639000,
      cacheTokens: 317000000,
      costsByCurrency: [{ currency: "USD", amount: 54.8 }],
      apiCostsByCurrency: [{ currency: "USD", amount: 57.6 }],
    },
    {
      date: "2026-08-25",
      totalTokens: 358000000,
      requestsCount: 2352,
      inputTokens: 356000000,
      outputTokens: 658000,
      cacheTokens: 346000000,
      costsByCurrency: [{ currency: "USD", amount: 59.2 }],
      apiCostsByCurrency: [{ currency: "USD", amount: 62.4 }],
    },
    {
      date: "2026-09-01",
      totalTokens: 348000000,
      requestsCount: 2235,
      inputTokens: 345000000,
      outputTokens: 787000,
      cacheTokens: 337000000,
      costsByCurrency: [{ currency: "USD", amount: 58.1 }],
      apiCostsByCurrency: [{ currency: "USD", amount: 61.3 }],
    },
    {
      date: "2026-09-08",
      totalTokens: 7257000,
      requestsCount: 48,
      inputTokens: 7220000,
      outputTokens: 37000,
      cacheTokens: 6849000,
      costsByCurrency: [{ currency: "USD", amount: 1.2 }],
      apiCostsByCurrency: [{ currency: "USD", amount: 1.4 }],
    },
    {
      date: "2026-09-11",
      totalTokens: 18735000,
      requestsCount: 148,
      inputTokens: 18674000,
      outputTokens: 61000,
      cacheTokens: 17895000,
      costsByCurrency: [{ currency: "USD", amount: 3.1 }],
      apiCostsByCurrency: [{ currency: "USD", amount: 3.5 }],
    },
    {
      date: "2026-09-14",
      totalTokens: 3788000,
      requestsCount: 52,
      inputTokens: 3751000,
      outputTokens: 38000,
      cacheTokens: 2832000,
      costsByCurrency: [{ currency: "USD", amount: 0.65 }],
      apiCostsByCurrency: [{ currency: "USD", amount: 0.8 }],
    },
  ],
  models: [
    {
      model: "gpt-5.0-turbo",
      matchedModelId: "gpt-5.0-turbo",
      rawModels: ["gpt-5.0-turbo", "gpt-5.0-turbo-2026-08-01"],
      provider: "openai",
      requestsCount: 18450,
      totalTokens: 2741000000,
      inputTokens: 2741000000,
      outputTokens: 5667000,
      reasoningTokens: 80000,
      cacheTokens: 2665000000,
      cost: 450.2,
      apiCost: 450.2,
      currency: "USD",
      costBasis: "official",
      apiCostBasis: "catalog_estimated",
      unitPricePerMillion: 18.13,
      apiUnitPricePerMillion: 18.13,
    },
    {
      model: "gemini-3.8-flash",
      matchedModelId: "gemini-3.8-flash",
      rawModels: [
        "Flash -N",
        "Gemini 3.8 Flash (High)",
        "gemini-3.8-flash-free",
      ],
      provider: "google",
      requestsCount: 3800,
      totalTokens: 561000000,
      inputTokens: 561000000,
      outputTokens: 2135000,
      reasoningTokens: 40000,
      cacheTokens: 535000000,
      cost: 95.4,
      apiCost: 95.4,
      currency: "USD",
      costBasis: "catalog_estimated",
      apiCostBasis: "catalog_estimated",
      unitPricePerMillion: 0.54,
      apiUnitPricePerMillion: 0.54,
    },
    {
      model: "qwen-2.5-free",
      matchedModelId: "qwen-2.5-free",
      rawModels: ["qwen-2.5-free"],
      provider: "qwen",
      requestsCount: 688,
      totalTokens: 28000000,
      inputTokens: 28000000,
      outputTokens: 98000,
      reasoningTokens: 0,
      cacheTokens: 18000000,
      cost: 0,
      apiCost: 28.39,
      currency: "CNY",
      costBasis: "catalog_estimated",
      apiCostBasis: "catalog_estimated",
      unitPricePerMillion: 0,
      apiUnitPricePerMillion: 1.0,
    },
  ],
  sources: [
    {
      adapterId: "codex",
      sourceId: "src_codex_default",
      sourceName: "默认实例",
      appName: "Codex",
      requestsCount: 21500,
      totalTokens: 3101000000,
      inputTokens: 3101000000,
      outputTokens: 7780000,
      cacheTokens: 3100000000,
      costsByCurrency: [{ currency: "USD", amount: 512.4 }],
      apiCostsByCurrency: [{ currency: "USD", amount: 540.79 }],
      status: "active",
    },
    {
      adapterId: "antigravity",
      sourceId: "src_antigravity_default",
      sourceName: "分支",
      appName: "Antigravity",
      requestsCount: 1438,
      totalTokens: 229000000,
      inputTokens: 229000000,
      outputTokens: 120000,
      cacheTokens: 118000000,
      costsByCurrency: [{ currency: "USD", amount: 43.29 }],
      apiCostsByCurrency: [{ currency: "USD", amount: 43.29 }],
      status: "active",
    },
  ],
  dates: [
    {
      date: "2026-09-14",
      requestsCount: 52,
      totalTokens: 3788000,
      inputTokens: 3751000,
      outputTokens: 38000,
      cacheTokens: 2832000,
      costsByCurrency: [{ currency: "USD", amount: 0.65 }],
      apiCostsByCurrency: [{ currency: "USD", amount: 0.8 }],
    },
    {
      date: "2026-09-11",
      requestsCount: 148,
      totalTokens: 18735000,
      inputTokens: 18674000,
      outputTokens: 61000,
      cacheTokens: 17895000,
      costsByCurrency: [{ currency: "USD", amount: 3.1 }],
      apiCostsByCurrency: [{ currency: "USD", amount: 3.5 }],
    },
    {
      date: "2026-09-10",
      requestsCount: 201,
      totalTokens: 20973000,
      inputTokens: 20788000,
      outputTokens: 187000,
      cacheTokens: 18938000,
      costsByCurrency: [{ currency: "USD", amount: 3.5 }],
      apiCostsByCurrency: [{ currency: "USD", amount: 3.9 }],
    },
    {
      date: "2026-09-09",
      requestsCount: 68,
      totalTokens: 6041000,
      inputTokens: 5991000,
      outputTokens: 50000,
      cacheTokens: 5218000,
      costsByCurrency: [{ currency: "USD", amount: 1.0 }],
      apiCostsByCurrency: [{ currency: "USD", amount: 1.15 }],
    },
    {
      date: "2026-09-08",
      requestsCount: 434,
      totalTokens: 84820000,
      inputTokens: 84471000,
      outputTokens: 348000,
      cacheTokens: 81480000,
      costsByCurrency: [{ currency: "USD", amount: 14.1 }],
      apiCostsByCurrency: [{ currency: "USD", amount: 14.8 }],
    },
    {
      date: "2026-09-07",
      requestsCount: 107,
      totalTokens: 9289000,
      inputTokens: 9227000,
      outputTokens: 62000,
      cacheTokens: 8352000,
      costsByCurrency: [{ currency: "USD", amount: 1.5 }],
      apiCostsByCurrency: [{ currency: "USD", amount: 1.7 }],
    },
    {
      date: "2026-09-06",
      requestsCount: 68,
      totalTokens: 7257000,
      inputTokens: 7220000,
      outputTokens: 37000,
      cacheTokens: 6849000,
      costsByCurrency: [{ currency: "USD", amount: 1.2 }],
      apiCostsByCurrency: [{ currency: "USD", amount: 1.4 }],
    },
    {
      date: "2026-09-05",
      requestsCount: 21,
      totalTokens: 1438000,
      inputTokens: 1422000,
      outputTokens: 14000,
      cacheTokens: 1330000,
      costsByCurrency: [{ currency: "USD", amount: 0.24 }],
      apiCostsByCurrency: [{ currency: "USD", amount: 0.3 }],
    },
    {
      date: "2026-09-04",
      requestsCount: 148,
      totalTokens: 18838000,
      inputTokens: 18742000,
      outputTokens: 94000,
      cacheTokens: 17317000,
      costsByCurrency: [{ currency: "USD", amount: 3.1 }],
      apiCostsByCurrency: [{ currency: "USD", amount: 3.45 }],
    },
    {
      date: "2026-09-03",
      requestsCount: 256,
      totalTokens: 32168000,
      inputTokens: 32022000,
      outputTokens: 144000,
      cacheTokens: 30313000,
      costsByCurrency: [{ currency: "USD", amount: 5.3 }],
      apiCostsByCurrency: [{ currency: "USD", amount: 5.85 }],
    },
    {
      date: "2026-08-25",
      requestsCount: 2352,
      totalTokens: 358000000,
      inputTokens: 356000000,
      outputTokens: 658000,
      cacheTokens: 346000000,
      costsByCurrency: [{ currency: "USD", amount: 59.2 }],
      apiCostsByCurrency: [{ currency: "USD", amount: 62.4 }],
    },
  ],
  projects: [
    {
      projectPath: "~/code-space/assetiweave",
      displayName: "assetiweave",
      isUnassigned: false,
      requestsCount: 22000,
      totalTokens: 3200000000,
      inputTokens: 3192000000,
      outputTokens: 8000000,
      cacheTokens: 3100000000,
      costsByCurrency: [{ currency: "USD", amount: 530.5 }],
      apiCostsByCurrency: [{ currency: "USD", amount: 558.89 }],
    },
    {
      projectPath: "__unassigned__",
      displayName: "未分配项目",
      isUnassigned: true,
      requestsCount: 938,
      totalTokens: 130000000,
      inputTokens: 129000000,
      outputTokens: 1000000,
      cacheTokens: 118000000,
      costsByCurrency: [{ currency: "USD", amount: 25.19 }],
      apiCostsByCurrency: [{ currency: "USD", amount: 25.19 }],
    },
  ],
};

export async function getConversationUsageDashboard(
  filter: UsageDashboardFilter = {},
): Promise<UsageDashboardDto> {
  if (!isTauriRuntime()) {
    if (filter.startDate || filter.endDate) {
      const start = filter.startDate || "1970-01-01";
      const end = filter.endDate || "2099-12-31";
      const filteredTrend = DEFAULT_MOCK_DASHBOARD.dailyTrend.filter(
        (d) => d.date >= start && d.date <= end,
      );
      const filteredDates = DEFAULT_MOCK_DASHBOARD.dates.filter(
        (d) => d.date >= start && d.date <= end,
      );
      const totalTokens = filteredTrend.reduce(
        (sum, d) => sum + d.totalTokens,
        0,
      );
      const requestsCount = filteredTrend.reduce(
        (sum, d) => sum + d.requestsCount,
        0,
      );
      return {
        ...DEFAULT_MOCK_DASHBOARD,
        hero: {
          ...DEFAULT_MOCK_DASHBOARD.hero,
          totalTokens: filteredTrend.length > 0 ? totalTokens : 0,
          requestsCount: filteredTrend.length > 0 ? requestsCount : 0,
        },
        dailyTrend: filteredTrend,
        dates: filteredDates,
      };
    }
    return DEFAULT_MOCK_DASHBOARD;
  }
  return invoke<UsageDashboardDto>("get_conversation_usage_dashboard", {
    filter: filter ?? {},
  });
}

const MOCK_REFERENCE_MODELS: ModelPriceEntry[] = [
  {
    provider: "openai",
    modelPatterns: ["gpt-4o", "gpt-4o-*"],
    rawModel: "gpt-4o",
    matchedModelId: "gpt-4o",
    matchSource: "reference",
    priceLocked: false,
    isIgnored: false,
    isManualRebind: false,
    currency: "CNY",
    inputPerMillion: 18.13,
    cacheReadPerMillion: 9.06,
    cacheWritePerMillion: 18.13,
    outputPerMillion: 72.5,
    reasoningPerMillion: 0,
    rawCurrency: "USD",
    rawInputPerMillion: 2.5,
    rawOutputPerMillion: 10.0,
  },
  {
    provider: "openai",
    modelPatterns: ["gpt-5.0-turbo"],
    rawModel: "gpt-5.0-turbo",
    matchedModelId: "gpt-5.0-turbo",
    matchSource: "reference",
    priceLocked: false,
    isIgnored: false,
    isManualRebind: false,
    currency: "CNY",
    inputPerMillion: 18.13,
    cacheReadPerMillion: 9.06,
    cacheWritePerMillion: 18.13,
    outputPerMillion: 72.5,
    reasoningPerMillion: 0,
    rawCurrency: "USD",
    rawInputPerMillion: 2.5,
    rawOutputPerMillion: 10.0,
  },
  {
    provider: "anthropic",
    modelPatterns: ["claude-3-7-sonnet*"],
    rawModel: "claude-3-7-sonnet*",
    matchedModelId: "claude-3-7-sonnet*",
    matchSource: "reference",
    priceLocked: false,
    isIgnored: false,
    isManualRebind: false,
    currency: "CNY",
    inputPerMillion: 21.75,
    cacheReadPerMillion: 2.18,
    cacheWritePerMillion: 27.19,
    outputPerMillion: 108.75,
    reasoningPerMillion: 108.75,
    rawCurrency: "USD",
    rawInputPerMillion: 3.0,
    rawOutputPerMillion: 15.0,
  },
  {
    provider: "deepseek",
    modelPatterns: ["deepseek-chat", "deepseek-v3"],
    rawModel: "deepseek-chat",
    matchedModelId: "deepseek-chat",
    matchSource: "reference",
    priceLocked: false,
    isIgnored: false,
    isManualRebind: false,
    currency: "CNY",
    inputPerMillion: 2.0,
    cacheReadPerMillion: 0.5,
    cacheWritePerMillion: 2.0,
    outputPerMillion: 8.0,
    reasoningPerMillion: 0,
    rawCurrency: "CNY",
    rawInputPerMillion: 2.0,
    rawOutputPerMillion: 8.0,
  },
  {
    provider: "google",
    modelPatterns: ["gemini-3.8-flash"],
    rawModel: "gemini-3.8-flash",
    matchedModelId: "gemini-3.8-flash",
    matchSource: "reference",
    priceLocked: false,
    isIgnored: false,
    isManualRebind: false,
    currency: "CNY",
    inputPerMillion: 0.54,
    cacheReadPerMillion: 0.14,
    cacheWritePerMillion: 0.54,
    outputPerMillion: 2.18,
    reasoningPerMillion: 0,
    rawCurrency: "USD",
    rawInputPerMillion: 0.075,
    rawOutputPerMillion: 0.3,
  },
  {
    provider: "qwen",
    modelPatterns: ["qwen-2.5-free"],
    rawModel: "qwen-2.5-free",
    matchedModelId: "qwen-2.5-free",
    matchSource: "reference",
    priceLocked: false,
    isIgnored: false,
    isManualRebind: false,
    currency: "CNY",
    inputPerMillion: 1.0,
    cacheReadPerMillion: 0.25,
    cacheWritePerMillion: 1.0,
    outputPerMillion: 4.0,
    reasoningPerMillion: 0,
    rawCurrency: "CNY",
    rawInputPerMillion: 1.0,
    rawOutputPerMillion: 4.0,
  },
];

interface MockLocalUsageSeed {
  rawModel: string;
  provider: string;
}

const MOCK_LOCAL_SEEDS: MockLocalUsageSeed[] = [
  { rawModel: "custom-new-model-x", provider: "custom" },
  { rawModel: "Gemini 3.8 Flash (High)", provider: "google" },
  { rawModel: "Gemini 3.8 Flash (Low)", provider: "google" },
  { rawModel: "gpt-4o", provider: "openai" },
  { rawModel: "qwen-2.5-free", provider: "qwen" },
  { rawModel: 'ERROR: {"model":"broken"} line\nbreak', provider: "unknown" },
];

const mockPricingState: {
  exchangeRate: number;
  activeChannel: string;
  catalogVersion: string;
  lastUpdatedAt: string;
  manualAliases: Record<string, string>;
  lockedOverrides: Record<string, ModelPriceEntry>;
  ignoredRawModels: Record<string, boolean>;
  modelTags: ModelTagDefinition[];
  modelTagAssignments: Record<string, string[]>;
} = {
  exchangeRate: 7.25,
  activeChannel: "litellm",
  catalogVersion: "litellm-2026-10-05",
  lastUpdatedAt: new Date().toISOString(),
  manualAliases: {},
  lockedOverrides: {
    "qwen-2.5-free": {
      provider: "qwen",
      modelPatterns: ["qwen-2.5-free"],
      rawModel: "qwen-2.5-free",
      matchedModelId: "qwen-2.5-free",
      matchSource: "user_override",
      priceLocked: true,
      isIgnored: false,
      isManualRebind: false,
      currency: "CNY",
      inputPerMillion: 0,
      cacheReadPerMillion: 0,
      cacheWritePerMillion: 0,
      outputPerMillion: 0,
      reasoningPerMillion: 0,
    },
  },
  ignoredRawModels: {
    'ERROR: {"model":"broken"} line\nbreak': true,
  },
  modelTags: [],
  modelTagAssignments: {},
};

function getOrderedMockTagIds(
  baseModelId: string | null | undefined,
): string[] {
  if (!baseModelId) return [];
  const raw = mockPricingState.modelTagAssignments[baseModelId] ?? [];
  if (raw.length === 0 || mockPricingState.modelTags.length === 0) return [];
  const selected = new Set(raw);
  return mockPricingState.modelTags
    .filter((tag) => selected.has(tag.id))
    .map((tag) => tag.id);
}

function findMockReferenceById(modelId: string): ModelPriceEntry | undefined {
  return MOCK_REFERENCE_MODELS.find(
    (m) =>
      m.matchedModelId === modelId ||
      m.rawModel === modelId ||
      m.modelPatterns[0] === modelId,
  );
}

function findMockPatternMatch(
  normalizedName: string,
): ModelPriceEntry | undefined {
  return MOCK_REFERENCE_MODELS.find((m) =>
    m.modelPatterns.some((pat) => {
      const p = pat.toLowerCase();
      if (p.endsWith("*")) {
        return normalizedName.startsWith(p.slice(0, -1));
      }
      return p === normalizedName;
    }),
  );
}

function autoMatchMockReference(rawModel: string): ModelPriceEntry | undefined {
  if (/["{}\n\r]/.test(rawModel)) return undefined;
  const normalizedBase = rawModel
    .replace(/\s*\((high|medium|low|minimal|thinking)\)\s*$/i, "")
    .trim()
    .toLowerCase()
    .replace(/\s+/g, "-");
  const stripped = normalizedBase.replace(/(-n|-tail|-free)$/i, "");
  return (
    findMockPatternMatch(normalizedBase) ??
    (stripped !== normalizedBase ? findMockPatternMatch(stripped) : undefined)
  );
}

function sortMockLocalEntries(entries: ModelPriceEntry[]): ModelPriceEntry[] {
  return [...entries].sort((a, b) => {
    const aUnpriced = !a.isIgnored && !a.matchedModelId ? 0 : 1;
    const bUnpriced = !b.isIgnored && !b.matchedModelId ? 0 : 1;
    if (aUnpriced !== bUnpriced) return aUnpriced - bUnpriced;
    const pCmp = a.provider.localeCompare(b.provider);
    if (pCmp !== 0) return pCmp;
    const aName = a.rawModel || a.modelPatterns[0] || "";
    const bName = b.rawModel || b.modelPatterns[0] || "";
    return aName.localeCompare(bName);
  });
}

function buildMockLocalModels(): ModelPriceEntry[] {
  const entries: ModelPriceEntry[] = MOCK_LOCAL_SEEDS.map((seed) => {
    if (mockPricingState.ignoredRawModels[seed.rawModel]) {
      return {
        provider: seed.provider,
        modelPatterns: [seed.rawModel],
        rawModel: seed.rawModel,
        matchedModelId: null,
        matchSource: "ignored",
        priceLocked: true,
        isIgnored: true,
        isManualRebind: false,
        tagIds: [],
        currency: "CNY",
        inputPerMillion: 0,
        cacheReadPerMillion: 0,
        cacheWritePerMillion: 0,
        outputPerMillion: 0,
        reasoningPerMillion: 0,
      };
    }

    const manualTargetId = mockPricingState.manualAliases[seed.rawModel];
    if (manualTargetId) {
      const locked = mockPricingState.lockedOverrides[manualTargetId];
      const ref = findMockReferenceById(manualTargetId);
      const source = locked ?? ref;
      return {
        provider: source?.provider ?? seed.provider,
        modelPatterns: [seed.rawModel],
        rawModel: seed.rawModel,
        matchedModelId: manualTargetId,
        matchSource: "manual_rebind",
        priceLocked: Boolean(locked?.priceLocked),
        isIgnored: false,
        isManualRebind: true,
        tagIds: getOrderedMockTagIds(manualTargetId),
        currency: "CNY",
        inputPerMillion: source?.inputPerMillion ?? 0,
        cacheReadPerMillion: source?.cacheReadPerMillion ?? 0,
        cacheWritePerMillion: source?.cacheWritePerMillion ?? 0,
        outputPerMillion: source?.outputPerMillion ?? 0,
        reasoningPerMillion: source?.reasoningPerMillion ?? 0,
      };
    }

    const directLocked = mockPricingState.lockedOverrides[seed.rawModel];
    if (directLocked) {
      const baseId = directLocked.matchedModelId ?? seed.rawModel;
      return {
        ...directLocked,
        rawModel: seed.rawModel,
        modelPatterns: [seed.rawModel],
        matchedModelId: baseId,
        matchSource: "user_override",
        priceLocked: true,
        isIgnored: false,
        isManualRebind: false,
        tagIds: getOrderedMockTagIds(baseId),
      };
    }

    const autoRef = autoMatchMockReference(seed.rawModel);
    if (autoRef) {
      const baseId = autoRef.matchedModelId ?? autoRef.modelPatterns[0];
      const baseLocked = mockPricingState.lockedOverrides[baseId];
      const effective = baseLocked ?? autoRef;
      return {
        provider: effective.provider,
        modelPatterns: [seed.rawModel],
        rawModel: seed.rawModel,
        matchedModelId: baseId,
        matchSource: baseLocked ? "user_override" : "auto_matched",
        priceLocked: Boolean(baseLocked?.priceLocked),
        isIgnored: false,
        isManualRebind: false,
        tagIds: getOrderedMockTagIds(baseId),
        currency: "CNY",
        inputPerMillion: effective.inputPerMillion,
        cacheReadPerMillion: effective.cacheReadPerMillion,
        cacheWritePerMillion: effective.cacheWritePerMillion,
        outputPerMillion: effective.outputPerMillion,
        reasoningPerMillion: effective.reasoningPerMillion,
      };
    }

    return {
      provider: seed.provider,
      modelPatterns: [seed.rawModel],
      rawModel: seed.rawModel,
      matchedModelId: null,
      matchSource: "unmatched",
      priceLocked: false,
      isIgnored: false,
      isManualRebind: false,
      tagIds: [],
      currency: "CNY",
      inputPerMillion: 0,
      cacheReadPerMillion: 0,
      cacheWritePerMillion: 0,
      outputPerMillion: 0,
      reasoningPerMillion: 0,
    };
  });

  return sortMockLocalEntries(entries);
}

function buildMockRawModels(): RawModelBindingEntry[] {
  const rawEntries: RawModelBindingEntry[] = MOCK_LOCAL_SEEDS.map((seed) => {
    if (mockPricingState.ignoredRawModels[seed.rawModel]) {
      return {
        provider: seed.provider,
        rawModel: seed.rawModel,
        matchedModelId: null,
        matchSource: "ignored" satisfies RawModelMatchSource,
        isIgnored: true,
        isManualRebind: false,
      };
    }

    const manualTargetId = mockPricingState.manualAliases[seed.rawModel];
    if (manualTargetId) {
      const ref = findMockReferenceById(manualTargetId);
      const locked = mockPricingState.lockedOverrides[manualTargetId];
      return {
        provider: (locked ?? ref)?.provider ?? seed.provider,
        rawModel: seed.rawModel,
        matchedModelId: manualTargetId,
        matchSource: "manual_rebind" satisfies RawModelMatchSource,
        isIgnored: false,
        isManualRebind: true,
      };
    }

    const autoRef = autoMatchMockReference(seed.rawModel);
    if (autoRef) {
      const baseId = autoRef.matchedModelId ?? autoRef.modelPatterns[0];
      return {
        provider: autoRef.provider,
        rawModel: seed.rawModel,
        matchedModelId: baseId,
        matchSource: "auto_matched" satisfies RawModelMatchSource,
        isIgnored: false,
        isManualRebind: false,
      };
    }

    return {
      provider: seed.provider,
      rawModel: seed.rawModel,
      matchedModelId: null,
      matchSource: "unmatched" satisfies RawModelMatchSource,
      isIgnored: false,
      isManualRebind: false,
    };
  });

  const rank = (entry: RawModelBindingEntry): number => {
    if (!entry.isIgnored && !entry.matchedModelId) return 0;
    if (!entry.isIgnored) return 1;
    return 2;
  };
  return rawEntries.sort((a, b) => {
    const r = rank(a) - rank(b);
    if (r !== 0) return r;
    const p = a.provider.localeCompare(b.provider);
    if (p !== 0) return p;
    return a.rawModel.localeCompare(b.rawModel);
  });
}

function buildMockBaseModels(
  rawModels: RawModelBindingEntry[],
): BaseModelEntry[] {
  const byBase = new Map<string, { provider: string; rawModels: string[] }>();

  for (const raw of rawModels) {
    if (raw.isIgnored || !raw.matchedModelId) continue;
    const baseId = raw.matchedModelId;
    const existing = byBase.get(baseId);
    if (existing) {
      if (!existing.provider && raw.provider) existing.provider = raw.provider;
      if (!existing.rawModels.includes(raw.rawModel)) {
        existing.rawModels.push(raw.rawModel);
      }
    } else {
      byBase.set(baseId, {
        provider: raw.provider,
        rawModels: [raw.rawModel],
      });
    }
  }

  const supersededRawNorms = new Set(
    rawModels
      .filter((entry) => entry.isIgnored || entry.isManualRebind)
      .map((entry) => entry.rawModel.trim().toLowerCase()),
  );

  for (const [baseId, locked] of Object.entries(
    mockPricingState.lockedOverrides,
  )) {
    if (
      !byBase.has(baseId) &&
      !supersededRawNorms.has(baseId.trim().toLowerCase())
    ) {
      byBase.set(baseId, {
        provider: locked.provider,
        rawModels: [],
      });
    }
  }

  for (const [baseId, tagIds] of Object.entries(
    mockPricingState.modelTagAssignments,
  )) {
    if (
      tagIds.length > 0 &&
      !byBase.has(baseId) &&
      !supersededRawNorms.has(baseId.trim().toLowerCase())
    ) {
      const ref = findMockReferenceById(baseId);
      byBase.set(baseId, {
        provider: ref?.provider ?? "custom",
        rawModels: [],
      });
    }
  }

  const baseEntries: BaseModelEntry[] = [];
  for (const [baseModelId, info] of byBase.entries()) {
    const locked = mockPricingState.lockedOverrides[baseModelId];
    const ref = findMockReferenceById(baseModelId);
    const source = locked ?? ref;
    baseEntries.push({
      baseModelId,
      provider: source?.provider || info.provider || "",
      rawModels: [...info.rawModels].sort((a, b) => a.localeCompare(b)),
      currency: "CNY",
      inputPerMillion: source?.inputPerMillion ?? 0,
      cacheReadPerMillion: source?.cacheReadPerMillion ?? 0,
      cacheWritePerMillion: source?.cacheWritePerMillion ?? 0,
      outputPerMillion: source?.outputPerMillion ?? 0,
      reasoningPerMillion: source?.reasoningPerMillion ?? 0,
      rawCurrency: source?.rawCurrency ?? null,
      rawInputPerMillion: source?.rawInputPerMillion ?? null,
      rawOutputPerMillion: source?.rawOutputPerMillion ?? null,
      priceLocked: Boolean(locked?.priceLocked),
      tagIds: getOrderedMockTagIds(baseModelId),
    });
  }

  const isUnpriced = (entry: BaseModelEntry) =>
    !entry.priceLocked &&
    entry.inputPerMillion <= 0 &&
    entry.outputPerMillion <= 0;

  return baseEntries.sort((a, b) => {
    const u = Number(isUnpriced(b)) - Number(isUnpriced(a));
    if (u !== 0) return u;
    const p = a.provider.localeCompare(b.provider);
    if (p !== 0) return p;
    return a.baseModelId.localeCompare(b.baseModelId);
  });
}

function buildMockPricingStatus(): ModelPricingStatus {
  const localModels = buildMockLocalModels();
  const rawModels = buildMockRawModels();
  const baseModels = buildMockBaseModels(rawModels);
  return {
    localModelsCount: localModels.length,
    rawModelsCount: rawModels.length,
    baseModelsCount: baseModels.length,
    exchangeRate: mockPricingState.exchangeRate,
    activeChannel: mockPricingState.activeChannel,
    catalogVersion: mockPricingState.catalogVersion,
    lastUpdatedAt: mockPricingState.lastUpdatedAt,
  };
}

/** 查询最近一次模型价格同步任务（任务中心不可用时的兜底）。 */
export async function getModelPricingSyncTask(): Promise<TaskView | null> {
  if (!isTauriRuntime()) {
    return null;
  }
  return invoke<TaskView | null>("get_model_pricing_sync_task");
}

export interface PricingSyncTaskHandle {
  id: string;
  state: string;
}

export async function updateModelPricingCatalog(
  force = false,
  models?: string[],
): Promise<PricingSyncTaskHandle> {
  if (!isTauriRuntime()) {
    return { id: "mock-task-pricing-sync", state: "succeeded" };
  }
  return invoke<PricingSyncTaskHandle>("update_model_pricing_catalog", {
    force,
    models,
  });
}

export async function getModelPricingStatus(): Promise<ModelPricingStatus> {
  if (!isTauriRuntime()) {
    return buildMockPricingStatus();
  }
  return invoke<ModelPricingStatus>("get_model_pricing_status");
}

export async function getModelPricingCatalog(): Promise<ModelPricingCatalog> {
  if (!isTauriRuntime()) {
    const rawModels = buildMockRawModels();
    const baseModels = buildMockBaseModels(rawModels);
    return {
      catalogVersion: mockPricingState.catalogVersion,
      updatedAt: mockPricingState.lastUpdatedAt,
      usdToCnyRate: mockPricingState.exchangeRate,
      activeChannel: mockPricingState.activeChannel,
      localModels: buildMockLocalModels(),
      rawModels,
      baseModels,
      modelTags: [...mockPricingState.modelTags],
    };
  }
  return invoke<ModelPricingCatalog>("get_model_pricing_catalog");
}

export async function setModelPricingExchangeRate(
  rate: number,
): Promise<ModelPricingStatus> {
  if (!isTauriRuntime()) {
    mockPricingState.exchangeRate = rate;
    mockPricingState.activeChannel = "custom";
    mockPricingState.catalogVersion = "custom";
    mockPricingState.lastUpdatedAt = new Date().toISOString();
    return buildMockPricingStatus();
  }
  return invoke<ModelPricingStatus>("set_model_pricing_exchange_rate", {
    rate,
  });
}

export async function saveModelPriceEntry(
  entry: ModelPriceEntry,
): Promise<ModelPricingStatus> {
  if (!isTauriRuntime()) {
    const baseId =
      entry.matchedModelId || entry.rawModel || entry.modelPatterns[0];
    if (baseId) {
      mockPricingState.lockedOverrides[baseId] = {
        ...entry,
        modelPatterns: [baseId],
        matchedModelId: baseId,
        matchSource: "user_override",
        priceLocked: true,
        isIgnored: false,
        inputPerMillion: roundMoneyAmount(entry.inputPerMillion),
        cacheReadPerMillion: roundMoneyAmount(entry.cacheReadPerMillion),
        cacheWritePerMillion: roundMoneyAmount(entry.cacheWritePerMillion),
        outputPerMillion: roundMoneyAmount(entry.outputPerMillion),
        reasoningPerMillion: roundMoneyAmount(entry.reasoningPerMillion),
      };
    }
    mockPricingState.activeChannel = "custom";
    mockPricingState.catalogVersion = "custom";
    mockPricingState.lastUpdatedAt = new Date().toISOString();
    return buildMockPricingStatus();
  }
  return invoke<ModelPricingStatus>("save_model_price_entry", {
    entry,
  });
}

export async function rebindModelPricingAlias(
  rawModel: string,
  targetModelId: string | null,
): Promise<ModelPricingStatus> {
  if (!isTauriRuntime()) {
    if (targetModelId === null) {
      delete mockPricingState.manualAliases[rawModel];
    } else {
      delete mockPricingState.ignoredRawModels[rawModel];
      mockPricingState.manualAliases[rawModel] = targetModelId;
    }
    mockPricingState.lastUpdatedAt = new Date().toISOString();
    return buildMockPricingStatus();
  }
  return invoke<ModelPricingStatus>("rebind_model_pricing_alias", {
    rawModel,
    targetModelId,
  });
}

export async function setModelPricingLock(
  modelId: string,
  locked: boolean,
): Promise<ModelPricingStatus> {
  if (!isTauriRuntime()) {
    if (!locked) {
      delete mockPricingState.lockedOverrides[modelId];
    } else if (!mockPricingState.lockedOverrides[modelId]) {
      const ref = findMockReferenceById(modelId);
      if (ref) {
        mockPricingState.lockedOverrides[modelId] = {
          ...ref,
          matchedModelId: modelId,
          matchSource: "user_override",
          priceLocked: true,
        };
      }
    }
    mockPricingState.lastUpdatedAt = new Date().toISOString();
    return buildMockPricingStatus();
  }
  return invoke<ModelPricingStatus>("set_model_pricing_lock", {
    modelId,
    locked,
  });
}

export async function setModelPricingIgnored(
  rawModel: string,
  provider: string | null,
  ignored: boolean,
): Promise<ModelPricingStatus> {
  if (!isTauriRuntime()) {
    if (ignored) {
      delete mockPricingState.manualAliases[rawModel];
      mockPricingState.ignoredRawModels[rawModel] = true;
    } else {
      delete mockPricingState.ignoredRawModels[rawModel];
    }
    mockPricingState.lastUpdatedAt = new Date().toISOString();
    return buildMockPricingStatus();
  }
  return invoke<ModelPricingStatus>("set_model_pricing_ignored", {
    rawModel,
    provider,
    ignored,
  });
}

export async function listModelTags(): Promise<ModelTagDefinition[]> {
  if (!isTauriRuntime()) {
    return [...mockPricingState.modelTags];
  }
  return invoke<ModelTagDefinition[]>("list_model_tags");
}

export async function upsertModelTag(
  input: ModelTagUpsertInput,
): Promise<ModelTagDefinition[]> {
  if (!isTauriRuntime()) {
    const name = input.name.trim();
    if (!name) {
      throw new Error("标签名称不能为空");
    }
    if (Array.from(name).length > 32) {
      throw new Error("标签名称不能超过 32 个字符");
    }
    const editId = input.id?.trim() || null;
    const duplicate = mockPricingState.modelTags.some(
      (tag) =>
        tag.id !== editId && tag.name.toLowerCase() === name.toLowerCase(),
    );
    if (duplicate) {
      throw new Error(`标签名称「${name}」已存在`);
    }
    if (editId) {
      const idx = mockPricingState.modelTags.findIndex(
        (tag) => tag.id === editId,
      );
      if (idx === -1) {
        throw new Error(`未找到模型标签: ${editId}`);
      }
      mockPricingState.modelTags[idx] = {
        ...mockPricingState.modelTags[idx],
        name,
        colorTone: input.colorTone,
      };
    } else {
      if (mockPricingState.modelTags.length >= 50) {
        throw new Error("最多只能创建 50 个模型标签");
      }
      const generatedId = `tag_${Math.random().toString(36).slice(2, 10)}`;
      mockPricingState.modelTags.push({
        id: generatedId,
        name,
        colorTone: input.colorTone,
      });
    }
    mockPricingState.lastUpdatedAt = new Date().toISOString();
    return [...mockPricingState.modelTags];
  }
  return invoke<ModelTagDefinition[]>("upsert_model_tag", { input });
}

export async function deleteModelTag(
  tagId: string,
): Promise<ModelTagDefinition[]> {
  if (!isTauriRuntime()) {
    const cleanId = tagId.trim();
    const idx = mockPricingState.modelTags.findIndex(
      (tag) => tag.id === cleanId,
    );
    if (idx === -1) {
      throw new Error(`未找到模型标签: ${cleanId}`);
    }
    mockPricingState.modelTags.splice(idx, 1);
    for (const [baseId, ids] of Object.entries(
      mockPricingState.modelTagAssignments,
    )) {
      const next = ids.filter((id) => id !== cleanId);
      if (next.length === 0) {
        delete mockPricingState.modelTagAssignments[baseId];
      } else {
        mockPricingState.modelTagAssignments[baseId] = next;
      }
    }
    mockPricingState.lastUpdatedAt = new Date().toISOString();
    return [...mockPricingState.modelTags];
  }
  return invoke<ModelTagDefinition[]>("delete_model_tag", { tagId });
}

export async function reorderModelTags(
  tagIds: string[],
): Promise<ModelTagDefinition[]> {
  if (!isTauriRuntime()) {
    const cleaned = Array.from(
      new Set(tagIds.map((id) => id.trim()).filter(Boolean)),
    );
    if (cleaned.length !== mockPricingState.modelTags.length) {
      throw new Error("重排标签列表与当前标签集合不一致");
    }
    const byId = new Map(mockPricingState.modelTags.map((t) => [t.id, t]));
    const reordered: ModelTagDefinition[] = [];
    for (const id of cleaned) {
      const found = byId.get(id);
      if (!found) {
        throw new Error(`未知的模型标签 ID: ${id}`);
      }
      reordered.push(found);
    }
    mockPricingState.modelTags = reordered;
    mockPricingState.lastUpdatedAt = new Date().toISOString();
    return [...mockPricingState.modelTags];
  }
  return invoke<ModelTagDefinition[]>("reorder_model_tags", { tagIds });
}

export async function setModelTags(
  modelId: string,
  tagIds: string[],
): Promise<ModelPricingStatus> {
  if (!isTauriRuntime()) {
    const cleanModelId = modelId.trim();
    if (!cleanModelId) {
      throw new Error("模型标识不能为空");
    }
    if (mockPricingState.ignoredRawModels[cleanModelId]) {
      throw new Error("已忽略的模型不能设置标签");
    }
    const baseId =
      mockPricingState.manualAliases[cleanModelId] ||
      findMockReferenceById(cleanModelId)?.matchedModelId ||
      autoMatchMockReference(cleanModelId)?.matchedModelId ||
      (/["{}\n\r]/.test(cleanModelId) ? null : cleanModelId);
    if (!baseId) {
      throw new Error("该模型尚未归并到规范底座，请先手动改绑底座后再打标签");
    }
    const validSet = new Set(mockPricingState.modelTags.map((t) => t.id));
    const requested = new Set<string>();
    for (const rawId of tagIds) {
      const id = rawId.trim();
      if (!id) continue;
      if (!validSet.has(id)) {
        throw new Error(`未知的模型标签 ID: ${id}`);
      }
      requested.add(id);
    }
    const ordered = mockPricingState.modelTags
      .filter((t) => requested.has(t.id))
      .map((t) => t.id);
    if (ordered.length === 0) {
      delete mockPricingState.modelTagAssignments[baseId];
    } else {
      mockPricingState.modelTagAssignments[baseId] = ordered;
    }
    mockPricingState.lastUpdatedAt = new Date().toISOString();
    return buildMockPricingStatus();
  }
  return invoke<ModelPricingStatus>("set_model_tags", {
    modelId,
    tagIds,
  });
}
