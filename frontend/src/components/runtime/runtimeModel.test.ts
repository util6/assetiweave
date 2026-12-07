import { describe, expect, it } from "vitest";

import type {
  ProviderModelDescriptor,
  ProviderModelPreference,
} from "../../types/agentProviders";
import { groupModelsByPreference } from "./runtimeModel";

/**
 * 一致性夹具：逐条对应 `backend/agent_providers/src/model_preferences_tests.rs`。
 *
 * 服务端 `apply_model_preferences` 是应用侧（选择器 / 执行桥）的唯一排序源；前端这份
 * 投影只服务「模型管理」草稿（必须包含隐藏项且跟随未保存的草稿），因此需要一份
 * 与 Rust 完全相同的语义证据。改夹具必须两边一起改。
 */
function models(...slugs: string[]): ProviderModelDescriptor[] {
  return slugs.map((slug) => ({ slug, name: slug }));
}

function prefs(
  entries: [string, boolean, boolean][],
): ProviderModelPreference[] {
  return entries.map(([slug, favorite, hidden]) => ({
    slug,
    favorite,
    hidden,
  }));
}

function slugs(list: ProviderModelDescriptor[]): string[] {
  return list.map((model) => model.slug);
}

describe("groupModelsByPreference", () => {
  it("keeps discovered order without preferences", () => {
    expect(slugs(groupModelsByPreference(models("a", "b", "c"), []))).toEqual([
      "a",
      "b",
      "c",
    ]);
  });

  it("removes hidden models from the selector projection", () => {
    expect(
      slugs(groupModelsByPreference(models("a", "b", "c"), prefs([["b", false, true]]))),
    ).toEqual(["a", "c"]);
  });

  it("pins favorites ahead of discovered order", () => {
    expect(
      slugs(groupModelsByPreference(models("a", "b", "c"), prefs([["c", true, false]]))),
    ).toEqual(["c", "a", "b"]);
  });

  it("honours explicit order inside a bucket", () => {
    const ordered = groupModelsByPreference(
      models("a", "b", "c", "d"),
      prefs([
        ["d", true, false],
        ["b", true, false],
        ["a", false, false],
        ["c", false, false],
      ]),
    );
    expect(slugs(ordered)).toEqual(["d", "b", "a", "c"]);
  });

  it("ignores preference slugs the catalog does not contain", () => {
    expect(
      slugs(groupModelsByPreference(models("a"), prefs([["ghost", true, false]]))),
    ).toEqual(["a"]);
  });

  it("keeps hidden rows for the manager, still ordered by preference", () => {
    const managed = groupModelsByPreference(
      models("a", "b", "c"),
      prefs([
        ["c", true, false],
        ["b", false, true],
      ]),
      true,
    );
    expect(slugs(managed)).toEqual(["c", "a", "b"]);
  });
});
