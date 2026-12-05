/// <reference types="vite/client" />
import { describe, expect, it } from "vitest";
import rootPackageJson from "../../package.json";

const production = import.meta.glob("./**/*.{ts,tsx}", {
  query: "?raw",
  import: "default",
  eager: true,
}) as Record<string, string>;

const TEST_FILE = /\.test\.[tj]sx?$/;
const RUNTIME_MODULE = "./services/runtime.ts";

// 守卫#1：生产代码只在 services/runtime.ts 内定义 isTauriRuntime 或探测 Tauri 全局标记。
// 覆盖 `function isTauriRuntime` 与 `const|let|var isTauriRuntime` 两种声明形态，
// 防止箭头函数/函数表达式形式的私有重定义回流。
const RUNTIME_REDEFINITION =
  /(?:\bfunction\s+isTauriRuntime\s*\(|\b(?:const|let|var)\s+isTauriRuntime\b)/;
const TAURI_INTERNALS_PROBE = /__TAURI_INTERNALS__/;
// 裸标记按词边界匹配：后接字符不能是 `_` 或标识符字符，
// 既排除 `__TAURI_INTERNALS__` 被误当成裸标记，也避免命中 `__TAURI__PLUGIN__` 这类前缀。
const TAURI_BARE_GLOBAL_PROBE = /__TAURI__(?![A-Za-z0-9_$])/;

// 守卫#2：生产代码不得重新引用已删除的历史模块或已剥离的 Zod 校验依赖。
// 统一先按引用形态抽出模块说明符（module specifier），再判断是否为历史模块：
// 静态/再导出 `from "…"`、副作用 `import "…"`、动态 `import("…")`、CommonJS `require("…")`、以及 `vi.mock("…")`。
// `ui/card` 用 `$` 锚定结尾，避免前缀误配到 `ui/cardXxx`、`ui/card-v2`。
// `schemas/` 精确匹配路径段，避免误判 `settingsSchema` / `groupFormSchema` / `sourceFormSchema`。
const MODULE_REFERENCE =
  /(?:from\s*|import\s+(?=["'])|import\s*\(\s*|require\s*\(\s*|(?:vi|jest)\.mock\s*\(\s*)["']([^"']+)["']/g;
const RETIRED_MODULE_SPECIFIER =
  /(?:^|\/)(?:AppSettingsProvider|RouteTransition|SurfaceButton)(?:\.tsx?)?$|(?:^|\/)ui\/card(?:\.tsx?)?$|^zod(?:\/.*)?$|^@hookform\/resolvers(?:\/.*)?$|(?:^|\/)schemas\/[^"']+/;

function isProductionSource(path: string): boolean {
  return !TEST_FILE.test(path);
}

function collectRuntimeProbeOffenders(
  sources: Record<string, string>,
): string[] {
  return Object.entries(sources)
    .filter(([path]) => isProductionSource(path))
    .filter(([path]) => path !== RUNTIME_MODULE)
    .filter(
      ([, source]) =>
        RUNTIME_REDEFINITION.test(source) ||
        TAURI_INTERNALS_PROBE.test(source) ||
        TAURI_BARE_GLOBAL_PROBE.test(source),
    )
    .map(([path]) => path);
}

function collectRetiredModuleImportOffenders(
  sources: Record<string, string>,
): string[] {
  return Object.entries(sources)
    .filter(([path]) => isProductionSource(path))
    .filter(([, source]) => {
      for (const match of source.matchAll(MODULE_REFERENCE)) {
        if (RETIRED_MODULE_SPECIFIER.test(match[1])) {
          return true;
        }
      }
      return false;
    })
    .map(([path]) => path);
}

describe("ecosystem adoption boundaries", () => {
  it("生产代码没有重新导入已删除共享缓存 asyncCache", () => {
    const offenders = Object.entries(production)
      .filter(([path]) => !/\.test\.[tj]sx?$/.test(path))
      .filter(([, source]) => /from\s+["'][^"']*\/asyncCache["']/.test(source))
      .map(([path]) => path);
    expect(offenders).toEqual([]);
  });

  it("生产代码没有重新导入旧 i18n context 或手动 interpolate 机制", () => {
    const offenders = Object.entries(production)
      .filter(([path]) => !/\.test\.[tj]sx?$/.test(path))
      .filter(([, source]) => /from\s+["'][^"']*\/legacyI18n["']/.test(source))
      .map(([path]) => path);
    expect(offenders).toEqual([]);
  });

  it("生产代码只在 services/runtime.ts 内定义 isTauriRuntime 或直接探测 Tauri 全局标记", () => {
    expect(collectRuntimeProbeOffenders(production)).toEqual([]);
  });

  it("生产代码没有重新导入已删除的历史模块", () => {
    expect(collectRetiredModuleImportOffenders(production)).toEqual([]);
  });

  it("package.json 不再包含 zod 与 @hookform/resolvers 依赖", () => {
    const deps = rootPackageJson.dependencies ?? {};
    const devDeps = rootPackageJson.devDependencies ?? {};
    expect(deps).not.toHaveProperty("zod");
    expect(deps).not.toHaveProperty("@hookform/resolvers");
    expect(devDeps).not.toHaveProperty("zod");
    expect(devDeps).not.toHaveProperty("@hookform/resolvers");
  });
});

describe("生态守卫合成样本自检", () => {
  it("能抓出非 runtime 模块里各种形态的 isTauriRuntime 重定义", () => {
    const sources = {
      "./synthetic/functionDecl.ts":
        "export function isTauriRuntime() {\n  return true;\n}\n",
      "./synthetic/constArrow.ts": "const isTauriRuntime = () => true;\n",
      "./synthetic/letFunction.ts":
        "let isTauriRuntime = function () {\n  return false;\n};\n",
      "./synthetic/varArrow.ts":
        "var isTauriRuntime = () => Boolean(window);\n",
    };

    expect(collectRuntimeProbeOffenders(sources).sort()).toEqual([
      "./synthetic/constArrow.ts",
      "./synthetic/functionDecl.ts",
      "./synthetic/letFunction.ts",
      "./synthetic/varArrow.ts",
    ]);
  });

  it("能抓出非 runtime 模块直接探测 Tauri 全局标记", () => {
    const sources = {
      "./synthetic/bareGlobal.ts":
        'export const inTauri = "__TAURI__" in window;\n',
      "./synthetic/internalsGlobal.ts":
        'export const inTauri = "__TAURI_INTERNALS__" in window;\n',
    };

    expect(collectRuntimeProbeOffenders(sources).sort()).toEqual([
      "./synthetic/bareGlobal.ts",
      "./synthetic/internalsGlobal.ts",
    ]);
  });

  it("__TAURI_INTERNALS__ 不会被裸 __TAURI__ 的词边界规则误判", () => {
    expect(TAURI_INTERNALS_PROBE.test("__TAURI_INTERNALS__")).toBe(true);
    expect(TAURI_BARE_GLOBAL_PROBE.test("__TAURI_INTERNALS__")).toBe(false);
    expect(TAURI_BARE_GLOBAL_PROBE.test('"__TAURI__" in window')).toBe(true);
    expect(TAURI_BARE_GLOBAL_PROBE.test("__TAURI__PLUGIN_INTERNAL__")).toBe(
      false,
    );
  });

  it("合规的 runtime 引用样本不会被误报", () => {
    const sources = {
      "./synthetic/imported.ts":
        'import { isTauriRuntime } from "../services/runtime";\nexport const ok = isTauriRuntime();\n',
      "./synthetic/reExport.ts":
        'export { isTauriRuntime } from "../services/runtime";\n',
      "./synthetic/prefixedMarker.ts":
        'export const tag = "__TAURI__PLUGIN_INTERNAL__";\n',
      // runtime.ts 自身是唯一允许探测 Tauri 全局标记的位置。
      "./services/runtime.ts":
        'export function isTauriRuntime(): boolean {\n  return "__TAURI_INTERNALS__" in window;\n}\n',
    };

    expect(collectRuntimeProbeOffenders(sources)).toEqual([]);
  });

  it("能抓出各种引用形态下重新导入历史模块", () => {
    const sources = {
      "./synthetic/staticFrom.ts":
        'import { AppSettingsProvider } from "../store/settings/AppSettingsProvider";\n',
      "./synthetic/exportFrom.ts":
        'export { RouteTransition } from "../ui/RouteTransition";\n',
      "./synthetic/awaitImport.ts":
        'async function load() {\n  return await import("../store/settings/AppSettingsProvider");\n}\n',
      "./synthetic/requireCall.ts":
        'const { SurfaceButton } = require("../ui/SurfaceButton");\n',
      "./synthetic/viMock.ts": 'vi.mock("../ui/RouteTransition");\n',
      "./synthetic/card.ts": 'import { Card } from "../ui/card";\n',
      "./synthetic/zodRoot.ts": 'import { z } from "zod";\n',
      "./synthetic/zodSubpath.ts": 'import { z } from "zod/v4";\n',
      "./synthetic/hookformResolvers.ts":
        'import { zodResolver } from "@hookform/resolvers/zod";\n',
      "./synthetic/schemasDir.ts": 'import { x } from "../schemas/group";\n',
    };

    expect(collectRetiredModuleImportOffenders(sources).sort()).toEqual([
      "./synthetic/awaitImport.ts",
      "./synthetic/card.ts",
      "./synthetic/exportFrom.ts",
      "./synthetic/hookformResolvers.ts",
      "./synthetic/requireCall.ts",
      "./synthetic/schemasDir.ts",
      "./synthetic/staticFrom.ts",
      "./synthetic/viMock.ts",
      "./synthetic/zodRoot.ts",
      "./synthetic/zodSubpath.ts",
    ]);
  });

  it("合规的历史模块相邻样本不会被误报", () => {
    const sources = {
      "./synthetic/cardPrefix.ts": 'import { Card } from "../ui/cardXxx";\n',
      "./synthetic/cardHyphen.ts": 'import { Card } from "../ui/card-v2";\n',
      "./synthetic/historyNote.ts":
        "// 历史模块 AppSettingsProvider 已随 #290 删除\nexport const ok = true;\n",
      "./synthetic/otherModule.ts":
        'import { settings } from "../store/currentSettings";\n',
      "./synthetic/reactHookForm.ts":
        'import { useForm } from "react-hook-form";\n',
      "./synthetic/settingsSchema.ts":
        'import { settingsSchema } from "../store/settings/settingsSchema";\n',
      "./synthetic/groupFormSchema.ts":
        'import { groupFormResolver } from "./groupFormSchema";\n',
    };

    expect(collectRetiredModuleImportOffenders(sources)).toEqual([]);
  });
});
