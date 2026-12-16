import { invoke } from "@tauri-apps/api/core";
import { isTauriRuntime } from "./runtime";
import type { ModelPricingSource } from "../types/usage";

export const DEFAULT_MODEL_PRICING_SOURCE =
  "https://raw.githubusercontent.com/BerriAI/litellm/main/model_prices_and_context_window.json";

let mockCatalogSource: string | null = null;

function buildMockPricingSource(): ModelPricingSource {
  const custom = mockCatalogSource?.trim();
  if (custom) {
    return {
      source: custom,
      origin: "database",
      defaultSource: DEFAULT_MODEL_PRICING_SOURCE,
    };
  }
  return {
    source: DEFAULT_MODEL_PRICING_SOURCE,
    origin: "default",
    defaultSource: DEFAULT_MODEL_PRICING_SOURCE,
  };
}

export async function getModelPricingCatalogSource(): Promise<ModelPricingSource> {
  if (!isTauriRuntime()) {
    return buildMockPricingSource();
  }
  return invoke<ModelPricingSource>("get_model_pricing_catalog_source");
}

export async function setModelPricingCatalogSource(
  source: string,
): Promise<ModelPricingSource> {
  const trimmed = source.trim();
  if (!trimmed) {
    throw new Error("价格源地址不能为空");
  }
  if (!isTauriRuntime()) {
    mockCatalogSource = trimmed;
    return buildMockPricingSource();
  }
  return invoke<ModelPricingSource>("set_model_pricing_catalog_source", {
    source: trimmed,
  });
}

export async function resetModelPricingCatalogSource(): Promise<ModelPricingSource> {
  if (!isTauriRuntime()) {
    mockCatalogSource = null;
    return buildMockPricingSource();
  }
  return invoke<ModelPricingSource>("reset_model_pricing_catalog_source");
}
