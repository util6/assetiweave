import { roundMoneyAmount } from "../types/usage";
import type {
  ModelPriceEntry,
  ModelPricingCatalog,
  ModelPricingStatus,
  ModelTagDefinition,
  ModelTagUpsertInput,
} from "../types/usage";
import {
  autoMatchMockReference,
  buildMockPricingCatalog,
  buildMockPricingStatus,
  findMockReferenceById,
  mockPricingState,
} from "./usagePricingMockState";

export function mockSetModelPricingExchangeRate(
  rate: number,
): ModelPricingStatus {
  mockPricingState.exchangeRate = rate;
  mockPricingState.activeChannel = "custom";
  mockPricingState.catalogVersion = "custom";
  mockPricingState.lastUpdatedAt = new Date().toISOString();
  return buildMockPricingStatus();
}

export function mockSaveModelPriceEntry(
  entry: ModelPriceEntry,
): ModelPricingStatus {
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

export function mockRebindModelPricingAlias(
  rawModel: string,
  targetModelId: string | null,
): ModelPricingStatus {
  if (targetModelId === null) {
    delete mockPricingState.manualAliases[rawModel];
  } else {
    delete mockPricingState.ignoredRawModels[rawModel];
    mockPricingState.manualAliases[rawModel] = targetModelId;
  }
  mockPricingState.lastUpdatedAt = new Date().toISOString();
  return buildMockPricingStatus();
}

export function mockSetModelPricingLock(
  modelId: string,
  locked: boolean,
): ModelPricingStatus {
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

export function mockSetModelPricingIgnored(
  rawModel: string,
  ignored: boolean,
): ModelPricingStatus {
  if (ignored) {
    delete mockPricingState.manualAliases[rawModel];
    mockPricingState.ignoredRawModels[rawModel] = true;
  } else {
    delete mockPricingState.ignoredRawModels[rawModel];
  }
  mockPricingState.lastUpdatedAt = new Date().toISOString();
  return buildMockPricingStatus();
}

export function mockListModelTags(): ModelTagDefinition[] {
  return [...mockPricingState.modelTags];
}

export function mockUpsertModelTag(
  input: ModelTagUpsertInput,
): ModelTagDefinition[] {
  const name = input.name.trim();
  if (!name) {
    throw new Error("标签名称不能为空");
  }
  if (Array.from(name).length > 32) {
    throw new Error("标签名称不能超过 32 个字符");
  }
  const editId = input.id?.trim() || null;
  const duplicate = mockPricingState.modelTags.some(
    (tag) => tag.id !== editId && tag.name.toLowerCase() === name.toLowerCase(),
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

export function mockDeleteModelTag(tagId: string): ModelTagDefinition[] {
  const cleanId = tagId.trim();
  const idx = mockPricingState.modelTags.findIndex((tag) => tag.id === cleanId);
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

export function mockReorderModelTags(tagIds: string[]): ModelTagDefinition[] {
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

export function mockSetModelTags(
  modelId: string,
  tagIds: string[],
): ModelPricingStatus {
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

export function mockGetModelPricingCatalog(): ModelPricingCatalog {
  return buildMockPricingCatalog();
}
