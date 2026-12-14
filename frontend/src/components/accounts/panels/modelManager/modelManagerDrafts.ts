/**
 * 「模型管理与验证」的纯草稿整形（工单 431 从 727 行面板里抽出）。
 *
 * 零 I/O、零 React：草稿顺序、批量保存载荷与验证下拉选项都在这里收敛，
 * 面板与弹窗只负责渲染。
 */
import type {
  ProviderCustomModelInput,
  ProviderOptionDescriptor,
  ProviderRuntimeRow,
} from "../../../../types/agentProviders";
import { groupModelsByPreference } from "../../../runtime/runtimeModel";

export interface PreferenceDraft {
  slug: string;
  favorite: boolean;
  hidden: boolean;
}

export interface CustomDraft {
  key: string;
  slug: string;
  displayName: string;
}

/** 草稿顺序 = 收藏置顶 → 偏好顺序 → 其余发现顺序（含隐藏项，便于撤销）。 */
export function preferenceDraftFromRow(
  row: ProviderRuntimeRow,
): PreferenceDraft[] {
  const ordered = groupModelsByPreference(
    row.models,
    row.modelPreferences,
    true,
  );
  const index = new Map(
    row.modelPreferences.map((entry) => [entry.slug, entry]),
  );
  return ordered.map((model) => {
    const pref = index.get(model.slug);
    return {
      slug: model.slug,
      favorite: pref?.favorite ?? false,
      hidden: pref?.hidden ?? false,
    };
  });
}

export function customDraftFromRow(
  row: ProviderRuntimeRow,
  nextKey: () => string,
): CustomDraft[] {
  return row.models
    .filter((model) => model.is_custom)
    .map((model) => ({
      key: nextKey(),
      slug: model.slug,
      displayName: model.name === model.slug ? "" : model.name,
    }));
}

export function buildCustomModels(
  rows: CustomDraft[],
): ProviderCustomModelInput[] {
  return rows
    .map((row) => ({
      slug: row.slug.trim(),
      displayName: row.displayName.trim() || null,
    }))
    .filter((row) => row.slug.length > 0);
}

export function optionBadgeTone(
  option: ProviderOptionDescriptor,
): "primary" | "update" | "neutral" {
  const hint = `${option.id} ${option.label}`.toLowerCase();
  if (
    (option.type === "select" && option.role === "reasoning") ||
    /reason|think|effort/.test(hint)
  ) {
    return "primary";
  }
  if (/fast|speed|turbo/.test(hint)) {
    return "update";
  }
  return "neutral";
}

export function customModelPlaceholders(
  driver: string,
  runtimeDriver: string,
): { slug: string; displayName: string } {
  const target = (driver === "generic_acp" ? runtimeDriver : driver).toLowerCase();
  switch (target) {
    case "codex":
      return {
        slug: "gpt-5.4-custom",
        displayName: "Codex 私有模型（可留空）",
      };
    case "claude":
      return {
        slug: "claude-sonnet-4-6",
        displayName: "Claude 私有模型（可留空）",
      };
    case "antigravity":
      return {
        slug: "gemini-2.5-pro",
        displayName: "Antigravity 私有模型（可留空）",
      };
    default:
      return {
        slug: "provider/model-id",
        displayName: "ACP 私有模型（可留空）",
      };
  }
}

/** 验证下拉选项：当前默认模型置顶，其余按发现顺序去重。 */
export function modelVerifyOptions(
  row: ProviderRuntimeRow,
): { value: string; label: string }[] {
  const seen = new Set<string>();
  const options: { value: string; label: string }[] = [];
  if (row.defaultModel?.trim()) {
    const slug = row.defaultModel.trim();
    seen.add(slug);
    options.push({ value: slug, label: `${slug}（当前默认）` });
  }
  for (const model of row.models) {
    if (seen.has(model.slug)) continue;
    seen.add(model.slug);
    options.push({
      value: model.slug,
      label:
        model.name && model.name !== model.slug
          ? `${model.name} (${model.slug})`
          : model.slug,
    });
  }
  return options;
}

/**
 * 在「过滤后」的可见顺序里上移 / 下移。
 *
 * 搜索时可见列表是 `preferences` 的子集，用可见下标直接去重排全量列表会搬错行，
 * 所以先按 slug 找到被让位的相邻可见项，再交换两者在全量列表里的真实位置。
 */
export function movePreference(
  preferences: PreferenceDraft[],
  visible: PreferenceDraft[],
  slug: string,
  delta: number,
): PreferenceDraft[] {
  const visibleIndex = visible.findIndex((entry) => entry.slug === slug);
  if (visibleIndex < 0) return preferences;
  const neighbour = visible[visibleIndex + delta];
  if (!neighbour) return preferences;
  const from = preferences.findIndex((entry) => entry.slug === slug);
  const to = preferences.findIndex((entry) => entry.slug === neighbour.slug);
  if (from < 0 || to < 0 || from === to) return preferences;
  const next = preferences.slice();
  [next[from], next[to]] = [next[to], next[from]];
  return next;
}
