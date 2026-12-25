import { roundMoneyAmount } from "../types/usage";
import type {
  BaseModelEntry,
  ModelPriceEntry,
  ModelPricingCatalog,
  ModelPricingStatus,
  ModelTagDefinition,
  RawModelBindingEntry,
  RawModelMatchSource,
} from "../types/usage";
import {
  MOCK_LOCAL_SEEDS,
  MOCK_REFERENCE_MODELS,
  type MockReferenceSeed,
} from "./usagePricingMockData";

export interface MockCustomPriceRecord {
  provider: string;
  currency: "USD" | "CNY";
  inputPerMillion: number;
  cacheReadPerMillion: number;
  cacheWritePerMillion: number;
  reasoningPerMillion: number;
  outputPerMillion: number;
}

export const mockPricingState: {
  exchangeRate: number;
  activeChannel: string;
  catalogVersion: string;
  lastUpdatedAt: string;
  manualAliases: Record<string, string>;
  customOverrides: Record<string, MockCustomPriceRecord>;
  ignoredRawModels: Record<string, boolean>;
  modelTags: ModelTagDefinition[];
  modelTagAssignments: Record<string, string[]>;
} = {
  exchangeRate: 7.25,
  activeChannel: "litellm",
  catalogVersion: "litellm-2026-10-05",
  lastUpdatedAt: new Date().toISOString(),
  manualAliases: {},
  customOverrides: {
    "qwen-2.5-free": {
      provider: "qwen",
      currency: "CNY",
      inputPerMillion: 0,
      cacheReadPerMillion: 0,
      cacheWritePerMillion: 0,
      reasoningPerMillion: 0,
      outputPerMillion: 0,
    },
  },
  ignoredRawModels: {
    'ERROR: {"model":"broken"} line\nbreak': true,
  },
  modelTags: [],
  modelTagAssignments: {},
};

function multiplierFor(currency: string): number {
  return currency.toUpperCase() === "USD" ? mockPricingState.exchangeRate : 1;
}

export function getOrderedMockTagIds(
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

export function findMockReferenceById(
  modelId: string,
): MockReferenceSeed | undefined {
  return MOCK_REFERENCE_MODELS.find(
    (m) =>
      m.matchedModelId === modelId ||
      m.rawModel === modelId ||
      m.modelPatterns[0] === modelId,
  );
}

function findMockPatternMatch(
  normalizedName: string,
): MockReferenceSeed | undefined {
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

export function autoMatchMockReference(
  rawModel: string,
): MockReferenceSeed | undefined {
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

function convertCustom(record: MockCustomPriceRecord) {
  const m = multiplierFor(record.currency);
  return {
    inputPerMillion: roundMoneyAmount(record.inputPerMillion * m),
    cacheReadPerMillion: roundMoneyAmount(record.cacheReadPerMillion * m),
    cacheWritePerMillion: roundMoneyAmount(record.cacheWritePerMillion * m),
    reasoningPerMillion: roundMoneyAmount(record.reasoningPerMillion * m),
    outputPerMillion: roundMoneyAmount(record.outputPerMillion * m),
  };
}

function convertApi(ref: MockReferenceSeed) {
  const m = multiplierFor(ref.apiRawCurrency);
  return {
    inputPerMillion: roundMoneyAmount(ref.apiRawInputPerMillion * m),
    cacheReadPerMillion: roundMoneyAmount(ref.apiRawCacheReadPerMillion * m),
    cacheWritePerMillion: roundMoneyAmount(ref.apiRawCacheWritePerMillion * m),
    reasoningPerMillion: roundMoneyAmount(ref.apiRawReasoningPerMillion * m),
    outputPerMillion: roundMoneyAmount(ref.apiRawOutputPerMillion * m),
  };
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

function buildEffectiveEntry(
  rawModel: string,
  fallbackProvider: string,
  baseId: string,
  matchSource: string,
  isManualRebind: boolean,
): ModelPriceEntry {
  const custom = mockPricingState.customOverrides[baseId];
  const ref = findMockReferenceById(baseId);
  const cny = custom
    ? convertCustom(custom)
    : ref
      ? convertApi(ref)
      : {
          inputPerMillion: 0,
          cacheReadPerMillion: 0,
          cacheWritePerMillion: 0,
          reasoningPerMillion: 0,
          outputPerMillion: 0,
        };
  return {
    provider: custom?.provider || ref?.provider || fallbackProvider,
    modelPatterns: [rawModel],
    rawModel,
    matchedModelId: baseId,
    matchSource,
    hasCustomPrice: Boolean(custom),
    isIgnored: false,
    isManualRebind,
    tagIds: getOrderedMockTagIds(baseId),
    currency: "CNY",
    ...cny,
    rawCurrency: custom ? custom.currency : (ref?.apiRawCurrency ?? null),
    rawInputPerMillion: custom
      ? custom.inputPerMillion
      : (ref?.apiRawInputPerMillion ?? null),
    rawOutputPerMillion: custom
      ? custom.outputPerMillion
      : (ref?.apiRawOutputPerMillion ?? null),
  };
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
        hasCustomPrice: false,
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
      return buildEffectiveEntry(
        seed.rawModel,
        seed.provider,
        manualTargetId,
        "manual_rebind",
        true,
      );
    }

    const autoRef = autoMatchMockReference(seed.rawModel);
    if (autoRef) {
      const baseId = autoRef.matchedModelId ?? autoRef.modelPatterns[0];
      const hasCustom = Boolean(mockPricingState.customOverrides[baseId]);
      return buildEffectiveEntry(
        seed.rawModel,
        seed.provider,
        baseId,
        hasCustom ? "user_override" : "auto_matched",
        false,
      );
    }

    const directCustom = mockPricingState.customOverrides[seed.rawModel];
    if (directCustom) {
      return buildEffectiveEntry(
        seed.rawModel,
        seed.provider,
        seed.rawModel,
        "user_override",
        false,
      );
    }

    return {
      provider: seed.provider,
      modelPatterns: [seed.rawModel],
      rawModel: seed.rawModel,
      matchedModelId: null,
      matchSource: "unmatched",
      hasCustomPrice: false,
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
      const custom = mockPricingState.customOverrides[manualTargetId];
      return {
        provider: custom?.provider || ref?.provider || seed.provider,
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

  for (const [baseId, custom] of Object.entries(
    mockPricingState.customOverrides,
  )) {
    if (
      !byBase.has(baseId) &&
      !supersededRawNorms.has(baseId.trim().toLowerCase())
    ) {
      byBase.set(baseId, {
        provider: custom.provider,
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
    const custom = mockPricingState.customOverrides[baseModelId];
    const ref = findMockReferenceById(baseModelId);
    const hasCustomPrice = Boolean(custom);
    const hasApiPrice = Boolean(
      ref && (ref.apiRawInputPerMillion > 0 || ref.apiRawOutputPerMillion > 0),
    );
    const cny = custom
      ? convertCustom(custom)
      : ref
        ? convertApi(ref)
        : {
            inputPerMillion: 0,
            cacheReadPerMillion: 0,
            cacheWritePerMillion: 0,
            reasoningPerMillion: 0,
            outputPerMillion: 0,
          };

    baseEntries.push({
      baseModelId,
      provider: custom?.provider || ref?.provider || info.provider || "",
      rawModels: [...info.rawModels].sort((a, b) => a.localeCompare(b)),
      currency: "CNY",
      ...cny,
      rawCurrency: custom ? custom.currency : (ref?.apiRawCurrency ?? null),
      rawInputPerMillion: custom
        ? custom.inputPerMillion
        : (ref?.apiRawInputPerMillion ?? null),
      rawOutputPerMillion: custom
        ? custom.outputPerMillion
        : (ref?.apiRawOutputPerMillion ?? null),
      hasCustomPrice,
      hasApiPrice,
      customCurrency: custom?.currency ?? null,
      customInputPerMillion: custom?.inputPerMillion ?? null,
      customCacheReadPerMillion: custom?.cacheReadPerMillion ?? null,
      customCacheWritePerMillion: custom?.cacheWritePerMillion ?? null,
      customReasoningPerMillion: custom?.reasoningPerMillion ?? null,
      customOutputPerMillion: custom?.outputPerMillion ?? null,
      apiRawCurrency: ref?.apiRawCurrency ?? null,
      apiRawInputPerMillion: ref?.apiRawInputPerMillion ?? null,
      apiRawCacheReadPerMillion: ref?.apiRawCacheReadPerMillion ?? null,
      apiRawCacheWritePerMillion: ref?.apiRawCacheWritePerMillion ?? null,
      apiRawReasoningPerMillion: ref?.apiRawReasoningPerMillion ?? null,
      apiRawOutputPerMillion: ref?.apiRawOutputPerMillion ?? null,
      tagIds: getOrderedMockTagIds(baseModelId),
    });
  }

  const isUnpriced = (entry: BaseModelEntry) =>
    !entry.hasCustomPrice && !entry.hasApiPrice;

  return baseEntries.sort((a, b) => {
    const u = Number(isUnpriced(b)) - Number(isUnpriced(a));
    if (u !== 0) return u;
    const p = a.provider.localeCompare(b.provider);
    if (p !== 0) return p;
    return a.baseModelId.localeCompare(b.baseModelId);
  });
}

export function buildMockPricingStatus(): ModelPricingStatus {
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

export function buildMockPricingCatalog(): ModelPricingCatalog {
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
