import { roundMoneyAmount } from "@/types/usage";
import type {
  BaseModelEntry,
  ModelPriceEntry,
  ModelPricingCatalog,
  ModelPricingSyncResult,
  ModelTagDefinition,
  RawModelBindingEntry,
} from "@/types/usage";
import type { TaskView } from "@/types/taskCenter";

export const PRICING_SYNC_KIND = "modelpricingsync";
export const PRICING_SYNC_CATEGORY = "conversation/pricing_sync";

export function isPricingSyncTask(task: TaskView): boolean {
  return (
    task.kind === PRICING_SYNC_KIND || task.category === PRICING_SYNC_CATEGORY
  );
}

export function describePricingSyncProgress(task: TaskView): string {
  const total = task.stages.length;
  if (total === 0) return "正在同步模型价格...";
  const finished = task.stages.filter(
    (stage) =>
      stage.status === "succeeded" ||
      stage.status === "partial_success" ||
      stage.status === "skipped" ||
      stage.status === "failed" ||
      stage.status === "canceled",
  ).length;
  const current =
    task.stages.find((stage) => stage.status === "running") ??
    task.stages.find((stage) => stage.status === "pending");
  return `${finished}/${total} 阶段${current ? ` · ${current.name}` : ""}`;
}

export function isPricingSyncDegraded(
  result: ModelPricingSyncResult | null,
): boolean {
  if (!result) return false;
  return (
    result.downgraded === true ||
    Boolean(result.warning) ||
    result.channelUsed === "cache" ||
    result.channelUsed === "bundled"
  );
}

export interface ResolvedCatalogViews {
  rawModels: RawModelBindingEntry[];
  baseModels: BaseModelEntry[];
}

export interface RawMatchSourceMeta {
  label: string;
  tone: "neutral" | "primary" | "create" | "update" | "conflict";
}

export interface BasePricingStatusMeta {
  label: string;
  tone: "neutral" | "primary" | "create" | "conflict";
  locked: boolean;
}

function compareAsciiCi(left: string, right: string): number {
  const l = left.toLowerCase();
  const r = right.toLowerCase();
  if (l < r) return -1;
  if (l > r) return 1;
  if (left < right) return -1;
  if (left > right) return 1;
  return 0;
}

function isLegacyOrphanSelfEntry(entry: ModelPriceEntry): boolean {
  const raw = (entry.rawModel ?? "").trim();
  const matched = (entry.matchedModelId ?? "").trim();
  return !raw && Boolean(matched);
}

/**
 * 优先直接读取后端权威 `rawModels` 与 `baseModels`；
 * 若兼容测试 fixture 仅提供旧 `localModels`，则在内存中派生两套视图以保持向下兼容。
 */
export function resolveCatalogViews(
  catalog: ModelPricingCatalog | null,
): ResolvedCatalogViews {
  if (!catalog) {
    return { rawModels: [], baseModels: [] };
  }

  if (Array.isArray(catalog.rawModels) && Array.isArray(catalog.baseModels)) {
    return {
      rawModels: catalog.rawModels,
      baseModels: catalog.baseModels,
    };
  }

  const rawModels: RawModelBindingEntry[] = [];
  const baseAcc = new Map<
    string,
    {
      baseModelId: string;
      provider: string;
      rawModels: string[];
      sample: ModelPriceEntry;
      tagIds: Set<string>;
    }
  >();

  for (const entry of catalog.localModels ?? []) {
    const rawName = (entry.rawModel || entry.modelPatterns[0] || "").trim();
    const isIgnored = Boolean(
      entry.isIgnored || entry.matchSource === "ignored",
    );
    const isManualRebind = Boolean(
      !isIgnored &&
      (entry.isManualRebind || entry.matchSource === "manual_rebind"),
    );
    const matchedId = entry.matchedModelId?.trim() || null;

    if (rawName && !isLegacyOrphanSelfEntry(entry)) {
      let matchSource = "unmatched";
      if (isIgnored) {
        matchSource = "ignored";
      } else if (isManualRebind) {
        matchSource = "manual_rebind";
      } else if (matchedId) {
        matchSource = "auto_matched";
      }

      rawModels.push({
        provider: entry.provider,
        rawModel: rawName,
        matchedModelId: isIgnored ? null : matchedId,
        matchSource,
        isIgnored,
        isManualRebind,
      });
    }

    if (!isIgnored && matchedId) {
      const key = matchedId.toLowerCase();
      const existing = baseAcc.get(key);
      if (existing) {
        if (!existing.provider && entry.provider.trim()) {
          existing.provider = entry.provider.trim();
        }
        if (
          rawName &&
          !isLegacyOrphanSelfEntry(entry) &&
          !existing.rawModels.includes(rawName)
        ) {
          existing.rawModels.push(rawName);
        }
        for (const tagId of entry.tagIds ?? []) {
          existing.tagIds.add(tagId);
        }
      } else {
        baseAcc.set(key, {
          baseModelId: matchedId,
          provider: entry.provider.trim(),
          rawModels:
            rawName && !isLegacyOrphanSelfEntry(entry) ? [rawName] : [],
          sample: entry,
          tagIds: new Set(entry.tagIds ?? []),
        });
      }
    }
  }

  const rawRank = (item: RawModelBindingEntry): number => {
    if (!item.isIgnored && !item.matchedModelId) return 0;
    if (!item.isIgnored) return 1;
    return 2;
  };
  rawModels.sort(
    (a, b) =>
      rawRank(a) - rawRank(b) ||
      compareAsciiCi(a.provider, b.provider) ||
      compareAsciiCi(a.rawModel, b.rawModel),
  );

  const orderedTagIds = (ids: Set<string>): string[] => {
    const dict = catalog.modelTags ?? [];
    if (dict.length === 0) return Array.from(ids);
    return dict.filter((tag) => ids.has(tag.id)).map((tag) => tag.id);
  };

  const baseModels: BaseModelEntry[] = Array.from(baseAcc.values()).map(
    (item) => ({
      baseModelId: item.baseModelId,
      provider: item.provider,
      rawModels: [...item.rawModels].sort(compareAsciiCi),
      currency: item.sample.currency || "CNY",
      inputPerMillion: item.sample.inputPerMillion,
      cacheReadPerMillion: item.sample.cacheReadPerMillion,
      cacheWritePerMillion: item.sample.cacheWritePerMillion,
      outputPerMillion: item.sample.outputPerMillion,
      reasoningPerMillion: item.sample.reasoningPerMillion,
      rawCurrency: item.sample.rawCurrency ?? null,
      rawInputPerMillion: item.sample.rawInputPerMillion ?? null,
      rawOutputPerMillion: item.sample.rawOutputPerMillion ?? null,
      priceLocked: Boolean(item.sample.priceLocked),
      tagIds: orderedTagIds(item.tagIds),
    }),
  );

  baseModels.sort(
    (a, b) =>
      Number(isBaseModelUnpriced(b)) - Number(isBaseModelUnpriced(a)) ||
      compareAsciiCi(a.provider, b.provider) ||
      compareAsciiCi(a.baseModelId, b.baseModelId),
  );

  return { rawModels, baseModels };
}

export type RawBindingCategory =
  "ignored" | "unmatched" | "manual_rebind" | "auto_matched";

export function classifyRawBinding(
  entry: RawModelBindingEntry,
): RawBindingCategory {
  if (entry.isIgnored || entry.matchSource === "ignored") {
    return "ignored";
  }
  if (!entry.matchedModelId || entry.matchSource === "unmatched") {
    return "unmatched";
  }
  if (entry.isManualRebind || entry.matchSource === "manual_rebind") {
    return "manual_rebind";
  }
  return "auto_matched";
}

const RAW_MATCH_SOURCE_META: Record<RawBindingCategory, RawMatchSourceMeta> = {
  ignored: { label: "已忽略", tone: "neutral" },
  manual_rebind: { label: "手动改绑", tone: "update" },
  auto_matched: { label: "自动匹配", tone: "create" },
  unmatched: { label: "未匹配", tone: "conflict" },
};

export function getRawMatchSourceMeta(
  entry: RawModelBindingEntry,
): RawMatchSourceMeta {
  return RAW_MATCH_SOURCE_META[classifyRawBinding(entry)];
}

export function isBaseModelUnpriced(base: BaseModelEntry): boolean {
  return (
    !base.priceLocked && base.inputPerMillion <= 0 && base.outputPerMillion <= 0
  );
}

export function getBasePricingStatusMeta(
  base: BaseModelEntry,
): BasePricingStatusMeta {
  if (
    base.priceLocked &&
    base.inputPerMillion <= 0 &&
    base.outputPerMillion <= 0
  ) {
    return { label: "免费锁定", tone: "primary", locked: true };
  }
  if (base.priceLocked) {
    return { label: "自定义锁定", tone: "primary", locked: true };
  }
  if (base.inputPerMillion > 0 || base.outputPerMillion > 0) {
    return { label: "参考价生效", tone: "create", locked: false };
  }
  return { label: "未定价", tone: "conflict", locked: false };
}

export function matchesRawBindingQuery(
  entry: RawModelBindingEntry,
  normalizedQuery: string,
): boolean {
  if (!normalizedQuery) return true;
  return (
    entry.provider.toLowerCase().includes(normalizedQuery) ||
    entry.rawModel.toLowerCase().includes(normalizedQuery) ||
    (entry.matchedModelId ?? "").toLowerCase().includes(normalizedQuery)
  );
}

export function matchesBaseModelQuery(
  base: BaseModelEntry,
  normalizedQuery: string,
  modelTags?: ModelTagDefinition[],
): boolean {
  if (!normalizedQuery) return true;
  if (
    base.provider.toLowerCase().includes(normalizedQuery) ||
    base.baseModelId.toLowerCase().includes(normalizedQuery) ||
    base.rawModels.some((raw) => raw.toLowerCase().includes(normalizedQuery))
  ) {
    return true;
  }
  if (modelTags && modelTags.length > 0 && base.tagIds.length > 0) {
    const tagMap = new Map(modelTags.map((t) => [t.id, t.name.toLowerCase()]));
    return base.tagIds.some((id) => tagMap.get(id)?.includes(normalizedQuery));
  }
  return false;
}

/** Parses a price input allowing at most 6 decimal places and no negatives. */
export function parseMoneyInput(raw: string): number | null {
  const trimmed = raw.trim();
  if (!/^\d+(?:\.\d{1,6})?$/.test(trimmed)) return null;
  const value = Number(trimmed);
  if (!Number.isFinite(value) || value < 0) return null;
  return roundMoneyAmount(value);
}

export function buildBaseModelPriceSavePayload(
  base: BaseModelEntry,
  prices: {
    inputPerMillion: number;
    outputPerMillion: number;
    cacheReadPerMillion: number;
  },
): ModelPriceEntry {
  return {
    provider: base.provider,
    modelPatterns: [base.baseModelId],
    currency: "CNY",
    inputPerMillion: roundMoneyAmount(prices.inputPerMillion),
    cacheReadPerMillion: roundMoneyAmount(prices.cacheReadPerMillion),
    cacheWritePerMillion: roundMoneyAmount(base.cacheWritePerMillion),
    outputPerMillion: roundMoneyAmount(prices.outputPerMillion),
    reasoningPerMillion: roundMoneyAmount(base.reasoningPerMillion),
    rawCurrency: base.rawCurrency ?? null,
    rawInputPerMillion: base.rawInputPerMillion ?? null,
    rawOutputPerMillion: base.rawOutputPerMillion ?? null,
    rawModel: "",
    matchedModelId: base.baseModelId,
    matchSource: "user_override",
    priceLocked: true,
    isIgnored: false,
    isManualRebind: false,
    tagIds: [...base.tagIds],
  };
}
