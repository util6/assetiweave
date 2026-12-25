import { invoke } from "@tauri-apps/api/core";
import { isTauriRuntime } from "./runtime";
import type { TaskView } from "../types/taskCenter";
import type {
  FillCustomPricesResult,
  ModelPriceEntry,
  ModelPricingCatalog,
  ModelPricingStatus,
  ModelTagDefinition,
  ModelTagUpsertInput,
  UsageDashboardDto,
  UsageDashboardFilter,
} from "../types/usage";
import { getMockConversationUsageDashboard } from "../mock/usageDashboardMock";
import {
  mockClearModelCustomPrice,
  mockDeleteModelTag,
  mockFillMissingCustomPricesFromApi,
  mockGetModelPricingCatalog,
  mockListModelTags,
  mockRebindModelPricingAlias,
  mockReorderModelTags,
  mockSaveModelPriceEntry,
  mockSetModelPricingExchangeRate,
  mockSetModelPricingIgnored,
  mockSetModelTags,
  mockUpsertModelTag,
} from "../mock/usagePricingMock";
import { buildMockPricingStatus } from "../mock/usagePricingMockState";

export { isTauriRuntime };

export async function getConversationUsageDashboard(
  filter: UsageDashboardFilter = {},
): Promise<UsageDashboardDto> {
  if (!isTauriRuntime()) {
    return getMockConversationUsageDashboard(filter);
  }
  return invoke<UsageDashboardDto>("get_conversation_usage_dashboard", {
    filter: filter ?? {},
  });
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
    return mockGetModelPricingCatalog();
  }
  return invoke<ModelPricingCatalog>("get_model_pricing_catalog");
}

export async function setModelPricingExchangeRate(
  rate: number,
): Promise<ModelPricingStatus> {
  if (!isTauriRuntime()) {
    return mockSetModelPricingExchangeRate(rate);
  }
  return invoke<ModelPricingStatus>("set_model_pricing_exchange_rate", {
    rate,
  });
}

export async function saveModelPriceEntry(
  entry: ModelPriceEntry,
): Promise<ModelPricingStatus> {
  if (!isTauriRuntime()) {
    return mockSaveModelPriceEntry(entry);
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
    return mockRebindModelPricingAlias(rawModel, targetModelId);
  }
  return invoke<ModelPricingStatus>("rebind_model_pricing_alias", {
    rawModel,
    targetModelId,
  });
}

export async function clearModelCustomPrice(
  modelId: string,
): Promise<ModelPricingStatus> {
  if (!isTauriRuntime()) {
    return mockClearModelCustomPrice(modelId);
  }
  return invoke<ModelPricingStatus>("clear_model_custom_price", {
    modelId,
  });
}

export async function fillMissingCustomPricesFromApi(): Promise<FillCustomPricesResult> {
  if (!isTauriRuntime()) {
    return mockFillMissingCustomPricesFromApi();
  }
  return invoke<FillCustomPricesResult>("fill_missing_custom_prices_from_api");
}

export async function setModelPricingIgnored(
  rawModel: string,
  provider: string | null,
  ignored: boolean,
): Promise<ModelPricingStatus> {
  if (!isTauriRuntime()) {
    return mockSetModelPricingIgnored(rawModel, ignored);
  }
  return invoke<ModelPricingStatus>("set_model_pricing_ignored", {
    rawModel,
    provider,
    ignored,
  });
}

export async function listModelTags(): Promise<ModelTagDefinition[]> {
  if (!isTauriRuntime()) {
    return mockListModelTags();
  }
  return invoke<ModelTagDefinition[]>("list_model_tags");
}

export async function upsertModelTag(
  input: ModelTagUpsertInput,
): Promise<ModelTagDefinition[]> {
  if (!isTauriRuntime()) {
    return mockUpsertModelTag(input);
  }
  return invoke<ModelTagDefinition[]>("upsert_model_tag", { input });
}

export async function deleteModelTag(
  tagId: string,
): Promise<ModelTagDefinition[]> {
  if (!isTauriRuntime()) {
    return mockDeleteModelTag(tagId);
  }
  return invoke<ModelTagDefinition[]>("delete_model_tag", { tagId });
}

export async function reorderModelTags(
  tagIds: string[],
): Promise<ModelTagDefinition[]> {
  if (!isTauriRuntime()) {
    return mockReorderModelTags(tagIds);
  }
  return invoke<ModelTagDefinition[]>("reorder_model_tags", { tagIds });
}

export async function setModelTags(
  modelId: string,
  tagIds: string[],
): Promise<ModelPricingStatus> {
  if (!isTauriRuntime()) {
    return mockSetModelTags(modelId, tagIds);
  }
  return invoke<ModelPricingStatus>("set_model_tags", {
    modelId,
    tagIds,
  });
}
