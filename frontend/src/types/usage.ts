export interface CurrencyCost {
  currency: string;
  amount: number;
}

export interface UsageHeroOverview {
  totalTokens: number;
  totalInputTokens: number;
  totalOutputTokens: number;
  cacheReadTokens: number;
  cacheWriteTokens: number;
  reasoningTokens: number;
  requestsCount: number;
  costsByCurrency: CurrencyCost[];
  apiCostsByCurrency?: CurrencyCost[];
  costCoveredTokens: number;
  costCoverageRatio: number;
  costCoveredRequests: number;
}

export interface UsageDailyTrendBucket {
  date: string;
  totalTokens: number;
  requestsCount: number;
  inputTokens: number;
  outputTokens: number;
  cacheTokens: number;
  costsByCurrency: CurrencyCost[];
  apiCostsByCurrency?: CurrencyCost[];
}

export interface UsageModelBreakdown {
  model: string;
  provider: string;
  requestsCount: number;
  totalTokens: number;
  inputTokens: number;
  outputTokens: number;
  reasoningTokens: number;
  cacheTokens: number;
  cost: number | null;
  apiCost?: number | null;
  currency: string;
  costBasis: string;
  apiCostBasis?: string;
  unitPricePerMillion?: number | null;
  apiUnitPricePerMillion?: number | null;
  rawModels?: string[];
  matchedModelId?: string | null;
}

export interface UsageSourceBreakdown {
  adapterId: string;
  appKind?: string;
  sourceId: string;
  sourceName: string;
  appName: string;
  requestsCount: number;
  totalTokens: number;
  inputTokens: number;
  outputTokens: number;
  cacheTokens: number;
  costsByCurrency: CurrencyCost[];
  apiCostsByCurrency?: CurrencyCost[];
  status: string;
}

export interface UsageDateBreakdown {
  date: string;
  requestsCount: number;
  totalTokens: number;
  inputTokens: number;
  outputTokens: number;
  cacheTokens: number;
  costsByCurrency: CurrencyCost[];
  apiCostsByCurrency?: CurrencyCost[];
}

export interface ModelPricingSyncResult {
  channelUsed: string;
  modelsCount: number;
  exchangeRate: number;
  catalogVersion: string;
  updatedAt: string;
  /** 所有远端价格渠道均不可达、回落到本地缓存或内置目录时为 true。 */
  downgraded?: boolean;
  /** 降级原因说明（仅在 downgraded 为 true 时存在）。 */
  warning?: string | null;
}

export type ModelMatchSource =
  | "ignored"
  | "manual_rebind"
  | "user_override"
  | "auto_matched"
  | "reference"
  | "unmatched";

export type ModelTagTone =
  "primary" | "update" | "create" | "remove" | "conflict" | "neutral";

export interface ModelTagDefinition {
  id: string;
  name: string;
  colorTone: ModelTagTone;
}

export interface ModelTagUpsertInput {
  id?: string | null;
  name: string;
  colorTone: ModelTagTone;
}

export interface ModelPriceEntry {
  provider: string;
  modelPatterns: string[];
  currency: string;
  inputPerMillion: number;
  cacheReadPerMillion: number;
  cacheWritePerMillion: number;
  outputPerMillion: number;
  reasoningPerMillion: number;
  rawCurrency?: string | null;
  rawInputPerMillion?: number | null;
  rawOutputPerMillion?: number | null;
  rawModel?: string;
  matchedModelId?: string | null;
  matchSource?: ModelMatchSource | string;
  hasCustomPrice?: boolean;
  isIgnored?: boolean;
  isManualRebind?: boolean;
  tagIds?: string[];
}

export type RawModelMatchSource =
  "ignored" | "manual_rebind" | "auto_matched" | "unmatched";

export interface RawModelBindingEntry {
  provider: string;
  rawModel: string;
  matchedModelId?: string | null;
  matchSource: RawModelMatchSource | string;
  isIgnored: boolean;
  isManualRebind: boolean;
}

export interface BaseModelEntry {
  baseModelId: string;
  provider: string;
  rawModels: string[];
  currency: string;
  inputPerMillion: number;
  cacheReadPerMillion: number;
  cacheWritePerMillion: number;
  outputPerMillion: number;
  reasoningPerMillion: number;
  rawCurrency?: string | null;
  rawInputPerMillion?: number | null;
  rawOutputPerMillion?: number | null;
  hasCustomPrice: boolean;
  hasApiPrice: boolean;
  customCurrency?: string | null;
  customInputPerMillion?: number | null;
  customCacheReadPerMillion?: number | null;
  customCacheWritePerMillion?: number | null;
  customReasoningPerMillion?: number | null;
  customOutputPerMillion?: number | null;
  apiRawCurrency?: string | null;
  apiRawInputPerMillion?: number | null;
  apiRawCacheReadPerMillion?: number | null;
  apiRawCacheWritePerMillion?: number | null;
  apiRawReasoningPerMillion?: number | null;
  apiRawOutputPerMillion?: number | null;
  tagIds: string[];
}

export interface FillCustomPricesResult {
  filledCount: number;
  status: ModelPricingStatus;
}

export interface ModelPricingCatalog {
  catalogVersion: string;
  updatedAt: string;
  usdToCnyRate: number;
  activeChannel: string;
  /** 仅本地已用/已配置过的底座模型，不再携带全网参考库列表。 */
  localModels: ModelPriceEntry[];
  rawModels?: RawModelBindingEntry[];
  baseModels?: BaseModelEntry[];
  modelTags?: ModelTagDefinition[];
}

export interface ModelPricingStatus {
  localModelsCount: number;
  rawModelsCount?: number;
  baseModelsCount?: number;
  exchangeRate: number;
  activeChannel: string;
  catalogVersion: string;
  lastUpdatedAt: string;
}

export type ModelPricingSourceOrigin =
  "explicit" | "env" | "database" | "default";

export interface ModelPricingSource {
  source: string;
  origin: ModelPricingSourceOrigin;
  defaultSource: string;
}

export interface UsageProjectBreakdown {
  projectPath: string;
  displayName: string;
  isUnassigned: boolean;
  requestsCount: number;
  totalTokens: number;
  inputTokens: number;
  outputTokens: number;
  cacheTokens: number;
  costsByCurrency: CurrencyCost[];
  apiCostsByCurrency?: CurrencyCost[];
}

export interface UsageDashboardDto {
  hero: UsageHeroOverview;
  dailyTrend: UsageDailyTrendBucket[];
  models: UsageModelBreakdown[];
  sources: UsageSourceBreakdown[];
  projects: UsageProjectBreakdown[];
  dates: UsageDateBreakdown[];
}

export interface UsageDashboardFilter {
  timeRange?: string | null;
  startDate?: string | null;
  endDate?: string | null;
  adapterId?: string | null;
  sourceId?: string | null;
  model?: string | null;
  projectPath?: string | null;
  timezoneOffsetMinutes?: number | null;
}

export function formatChineseTokens(tokens: number, precision = 2): string {
  if (!tokens || isNaN(tokens) || tokens === 0) {
    return "0";
  }
  const abs = Math.abs(tokens);
  const sign = tokens < 0 ? "-" : "";
  if (abs >= 100_000_000) {
    const val = (abs / 100_000_000).toFixed(precision);
    return `${sign}${val} 亿`;
  }
  if (abs >= 10_000) {
    const val = (abs / 10_000).toFixed(precision > 1 ? 1 : precision);
    return `${sign}${val} 万`;
  }
  return `${sign}${abs.toLocaleString()}`;
}

/** Maximum decimal places for monetary values (matches backend round_money). */
export const MONEY_MAX_DECIMALS = 6;

/** Rounds a monetary value to at most 6 decimal places (half-away-from-zero). */
export function roundMoneyAmount(amount: number): number {
  if (!Number.isFinite(amount)) return amount;
  return Math.round(amount * 1_000_000) / 1_000_000;
}

/**
 * Formats a monetary amount with at least 2 and at most 6 decimal places,
 * trimming trailing zeros so regular prices stay at 2 decimals while sub-cent
 * cache prices (e.g. 0.005, 0.000725) remain visible.
 */
export function formatMoneyAmount(amount: number): string {
  if (!Number.isFinite(amount) || amount === 0) return "0.00";
  const rounded = roundMoneyAmount(amount);
  const fixed = Math.abs(rounded).toFixed(MONEY_MAX_DECIMALS);
  const [intPart, rawFrac = ""] = fixed.split(".");
  const trimmed = rawFrac.replace(/0+$/, "");
  const frac = trimmed.length < 2 ? trimmed.padEnd(2, "0") : trimmed;
  const sign = rounded < 0 ? "-" : "";
  return `${sign}${intPart}.${frac}`;
}

/**
 * Formats a monetary amount for read-only display pages (usage dashboard):
 * always two decimal places. Settings/editing surfaces use formatMoneyAmount
 * (up to 6 decimals) instead.
 */
export function formatDisplayMoney(amount: number): string {
  if (!Number.isFinite(amount) || amount === 0) return "0.00";
  return amount.toFixed(2);
}

export function formatUsageCosts(costs: CurrencyCost[]): string {
  if (!costs || costs.length === 0) return "-";
  const cnyItem =
    costs.find((c) => c.currency.toUpperCase() === "CNY") || costs[0];
  return `¥${formatDisplayMoney(cnyItem.amount)}`;
}

// Backward-compatibility aliases
export type ConversationUsageDashboard = UsageDashboardDto;
export type ConversationUsageQuery = UsageDashboardFilter;
export type UsageTotals = UsageHeroOverview;
export type ModelUsageSummary = UsageModelBreakdown;
export type SourceUsageSummary = UsageSourceBreakdown;
export type DailyUsageTrendPoint = UsageDailyTrendBucket;
