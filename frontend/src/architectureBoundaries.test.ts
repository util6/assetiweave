import { existsSync, readdirSync, readFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { ESLint } from "eslint";
import { describe, expect, it } from "vitest";

const sourceRoot = fileURLToPath(new URL(".", import.meta.url));
const repoRoot = path.resolve(sourceRoot, "../..");

function collectCssFiles(dir: string): string[] {
  const results: string[] = [];
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const fullPath = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      results.push(...collectCssFiles(fullPath));
    } else if (entry.isFile() && entry.name.endsWith(".css")) {
      results.push(fullPath);
    }
  }
  return results;
}

describe("frontend architecture boundaries", () => {
  it("keeps settings on the Radix-backed fullscreen dialog path", () => {
    const source = readFileSync(
      new URL(
        "components/settings/GlobalSettingsDialog.tsx",
        `file://${sourceRoot}`,
      ),
      "utf8",
    );

    expect(source).toContain("FullscreenDialogFrame");
    expect(source).not.toContain("document.body.style.overflow");
    expect(source).not.toContain("document.documentElement.style.overflow");
  });

  it("keeps modal scrolling on Radix instead of feature-level style mutations", () => {
    const source = readFileSync(
      new URL("components/foundation/DialogFrame.tsx", `file://${sourceRoot}`),
      "utf8",
    );
    expect(source).not.toContain("style.overflow");
    expect(source).not.toContain("previousDocumentOverflow");
    expect(source).not.toContain("zIndexClasses");
    expect(source).not.toContain("paddingClasses");
    expect(source).toContain("layerClassName");
  });

  it("keeps the conversation controller independent from presentation components", () => {
    const source = readFileSync(
      new URL(
        "hooks/conversations/useConversationsController.ts",
        `file://${sourceRoot}`,
      ),
      "utf8",
    );
    expect(source).not.toContain("../components/");
    expect(source).not.toContain("../../components/");
    expect(source).toContain("../../types");
  });

  it("keeps conversation selection transitions in the controller", () => {
    const source = readFileSync(
      new URL(
        "pages/conversations/ConversationsPage.tsx",
        `file://${sourceRoot}`,
      ),
      "utf8",
    );
    expect(source).not.toMatch(
      /setSelected(?:App|Project|Session|Turn|Question)/,
    );
    expect(source).not.toContain("setSessionView(");
    expect(source).not.toContain("setActiveSearchTarget(");
  });

  it("keeps turn jump decoupled from pages, components, and legacy routing state", () => {
    const turnJumpDir = path.join(sourceRoot, "app/turnJump");
    const turnJumpFiles = readdirSync(turnJumpDir).filter(
      (name) => /\.(ts|tsx)$/.test(name) && !name.includes(".test."),
    );
    expect(turnJumpFiles.length).toBeGreaterThan(0);
    for (const fileName of turnJumpFiles) {
      const content = readFileSync(path.join(turnJumpDir, fileName), "utf8");
      expect(content, fileName).not.toMatch(/from\s+["'][^"']*\/pages\//);
      expect(content, fileName).not.toMatch(/from\s+["'][^"']*\/components\//);
    }

    const appRouter = readFileSync(
      path.join(sourceRoot, "router/AppRouter.tsx"),
      "utf8",
    );
    const routeTree = readFileSync(
      path.join(sourceRoot, "router/routeTree.tsx"),
      "utf8",
    );
    expect(appRouter).not.toContain("setConversationNavigationTarget");
    expect(routeTree).not.toContain("setConversationNavigationTarget");

    const conversationsPage = readFileSync(
      path.join(sourceRoot, "pages/conversations/ConversationsPage.tsx"),
      "utf8",
    );
    expect(conversationsPage).not.toContain("pendingParentFocus");
    expect(conversationsPage).not.toContain("startedNavigationNonceRef");
    expect(conversationsPage).not.toContain("consumedNavigationNonceRef");
    expect(conversationsPage).not.toMatch(/\bfocusTurn\b/);

    const allowedSelectedQuestionWriters = new Set([
      "frontend/src/store/ui/conversationUiStore.ts",
      "frontend/src/hooks/conversations/useConversationsController.ts",
    ]);
    const walk = (dir: string): string[] => {
      const out: string[] = [];
      for (const entry of readdirSync(dir, { withFileTypes: true })) {
        const full = path.join(dir, entry.name);
        if (entry.isDirectory()) out.push(...walk(full));
        else if (
          /\.(ts|tsx)$/.test(entry.name) &&
          !entry.name.includes(".test.")
        )
          out.push(full);
      }
      return out;
    };
    for (const file of walk(sourceRoot)) {
      const rel = path.relative(repoRoot, file).replace(/\\/g, "/");
      if (
        allowedSelectedQuestionWriters.has(rel) ||
        rel.startsWith("frontend/src/app/turnJump/")
      ) {
        continue;
      }
      const content = readFileSync(file, "utf8");
      expect(content, rel).not.toMatch(/selectedQuestionId\s*:/);
    }
  });

  it(
    "blocks raw truncation classes in business code via ESLint while preserving whitelists and Tauri import guard",
    { timeout: 30_000 },
    async () => {
      const eslint = new ESLint({
        cwd: repoRoot,
        overrideConfigFile: path.join(repoRoot, "eslint.config.mjs"),
      });

      const lintSnippet = async (code: string, relativePath: string) => {
        const [result] = await eslint.lintText(code, {
          filePath: path.join(repoRoot, relativePath),
        });
        return result.messages;
      };

      const blockedSamples = [
        `export const A = () => <span className="truncate">hi</span>;`,
        `export const B = () => <span titleClassName="line-clamp-2">hi</span>;`,
        "export const C = ({ extra }: { extra: string }) => <span className={`block text-ellipsis ${extra}`}>hi</span>;",
        `import { cn } from "@/lib/utils"; export const D = () => cn("line-clamp-1");`,
        "import { clsx } from 'clsx'; export const E = () => clsx(`line-clamp-3`);",
        `import { cva } from "class-variance-authority"; export const F = cva("truncate");`,
      ];

      for (const sample of blockedSamples) {
        const messages = await lintSnippet(
          sample,
          "frontend/src/components/example/SampleCard.tsx",
        );
        const truncationErrors = messages.filter(
          (m) =>
            m.ruleId === "no-restricted-syntax" &&
            m.message.includes("TruncatedText"),
        );
        expect(truncationErrors.length, sample).toBeGreaterThan(0);
      }

      // Long body previews (line-clamp-6 / line-clamp-8) remain allowed
      const allowedLongPreview = await lintSnippet(
        `export const Long = () => <p className="line-clamp-6">body</p>;`,
        "frontend/src/components/prompts/PromptPreview.tsx",
      );
      expect(
        allowedLongPreview.filter((m) => m.ruleId === "no-restricted-syntax"),
      ).toEqual([]);

      // Whitelisted paths remain allowed to use raw truncation classes
      for (const whitelistedPath of [
        "frontend/src/components/foundation/TruncatedText.tsx",
        "frontend/src/components/ui/select.tsx",
        "frontend/src/components/example/SampleCard.test.tsx",
      ]) {
        const messages = await lintSnippet(
          `export const Allowed = () => <span className="truncate line-clamp-2">ok</span>;`,
          whitelistedPath,
        );
        expect(
          messages.filter((m) => m.ruleId === "no-restricted-syntax"),
          whitelistedPath,
        ).toEqual([]);
      }

      // Existing Tauri dynamic import guard must not be overwritten in business files,
      // while services/** remains allowed to dynamically import Tauri and still checked for truncation.
      const tauriViolation = await lintSnippet(
        `export const load = () => import("@tauri-apps/api/core");`,
        "frontend/src/components/example/SampleCard.tsx",
      );
      expect(
        tauriViolation.some(
          (m) =>
            m.ruleId === "no-restricted-syntax" &&
            m.message.includes("frontend/src/services/**"),
        ),
      ).toBe(true);

      const serviceTauriAllowed = await lintSnippet(
        `export const load = () => import("@tauri-apps/api/core");`,
        "frontend/src/services/exampleService.ts",
      );
      expect(
        serviceTauriAllowed.filter((m) => m.ruleId === "no-restricted-syntax"),
      ).toEqual([]);

      const serviceTruncationBlocked = await lintSnippet(
        `import { cn } from "@/lib/utils"; export const x = () => cn("truncate");`,
        "frontend/src/services/exampleService.ts",
      );
      expect(
        serviceTruncationBlocked.some(
          (m) =>
            m.ruleId === "no-restricted-syntax" &&
            m.message.includes("TruncatedText"),
        ),
      ).toBe(true);
    },
  );

  it("forbids CSS stylesheet truncation bypasses under frontend/src", () => {
    const cssFiles = collectCssFiles(sourceRoot);
    expect(cssFiles.length).toBeGreaterThan(0);

    for (const cssFile of cssFiles) {
      const content = readFileSync(cssFile, "utf8");
      const relativePath = path.relative(repoRoot, cssFile);
      expect(content, relativePath).not.toMatch(/text-overflow:\s*ellipsis/i);
      expect(content, relativePath).not.toMatch(/-webkit-line-clamp\s*:/i);
    }
  });

  it(
    "blocks new raw native/control title= attributes via ESLint and ratchets legacy occurrences",
    { timeout: 30_000 },
    async () => {
      const eslint = new ESLint({
        cwd: repoRoot,
        overrideConfigFile: path.join(repoRoot, "eslint.config.mjs"),
      });

      const lintSnippet = async (code: string, relativePath: string) => {
        const [result] = await eslint.lintText(code, {
          filePath: path.join(repoRoot, relativePath),
        });
        return result.messages;
      };

      for (const blocked of [
        `export const A = () => <span title="原生提示">text</span>;`,
        `export const B = () => <button type="button" title="关闭">x</button>;`,
        `export const C = ({ Button }: any) => <Button title="按钮">ok</Button>;`,
        `export const D = ({ Badge }: any) => <Badge title="徽标">tag</Badge>;`,
        `export const E = ({ TruncatedText }: any) => <TruncatedText title="文本">hi</TruncatedText>;`,
      ]) {
        const messages = await lintSnippet(
          blocked,
          "frontend/src/components/example/SampleCard.tsx",
        );
        expect(
          messages.some(
            (m) =>
              m.ruleId === "no-restricted-syntax" &&
              m.message.includes("GlobalNativeTitleBridge"),
          ),
          blocked,
        ).toBe(true);
      }

      // Custom component heading props and SVG <title> elements remain allowed
      for (const allowed of [
        `export const F = ({ DialogFrame }: any) => <DialogFrame title="标题" />;`,
        `export const G = ({ PageHeader }: any) => <PageHeader title="页面标题" />;`,
        `export const H = () => <svg><title>图标语义</title></svg>;`,
      ]) {
        const messages = await lintSnippet(
          allowed,
          "frontend/src/components/example/SampleCard.tsx",
        );
        expect(
          messages.filter((m) => m.ruleId === "no-restricted-syntax"),
          allowed,
        ).toEqual([]);
      }

      // Legacy files cannot grow above their documented native title= ratchet baseline
      const baseline = JSON.parse(
        readFileSync(
          path.join(repoRoot, "scripts/native-title-baseline.json"),
          "utf8",
        ),
      ) as { selector: string; counts: Record<string, number> };

      const tseslint = await import("typescript-eslint");
      const ratchetEslint = new ESLint({
        cwd: repoRoot,
        overrideConfigFile: true,
        overrideConfig: [
          tseslint.default.configs.base,
          {
            files: ["frontend/src/**/*.{ts,tsx}"],
            ignores: [
              "frontend/src/**/*.test.{ts,tsx}",
              "frontend/src/**/__fixtures__/**",
            ],
            rules: {
              "no-restricted-syntax": [
                "warn",
                { selector: baseline.selector, message: "NATIVE_TITLE_HIT" },
              ],
            },
          },
        ],
      });

      const results = await ratchetEslint.lintFiles(
        Object.keys(baseline.counts),
      );
      for (const result of results) {
        const rel = path
          .relative(repoRoot, result.filePath)
          .split(path.sep)
          .join("/");
        const actual = result.messages.filter(
          (m) => m.message === "NATIVE_TITLE_HIT",
        ).length;
        const limit = baseline.counts[rel] ?? 0;
        expect(
          actual,
          `${rel} exceeded native title= baseline`,
        ).toBeLessThanOrEqual(limit);
      }
    },
  );

  it(
    "blocks new rounded-sm/rounded-md hard corners via ESLint and ratchets legacy baseline",
    { timeout: 30_000 },
    async () => {
      const eslint = new ESLint({
        cwd: repoRoot,
        overrideConfigFile: path.join(repoRoot, "eslint.config.mjs"),
      });

      const lintSnippet = async (code: string, relativePath: string) => {
        const [result] = await eslint.lintText(code, {
          filePath: path.join(repoRoot, relativePath),
        });
        return result.messages.filter(
          (m) => m.ruleId === "assetiweave/no-hard-corners",
        );
      };

      for (const blocked of [
        `export const A = () => <button type="button" className="rounded-md px-2">ok</button>;`,
        `export const B = () => <div className="rounded-sm border">card</div>;`,
        `import { cn } from "@/lib/utils"; export const C = () => cn("rounded-md");`,
        `import { clsx } from "clsx"; export const D = () => clsx(\`rounded-sm px-1\`);`,
      ]) {
        const hits = await lintSnippet(
          blocked,
          "frontend/src/components/example/HardCorner.tsx",
        );
        expect(hits.length, blocked).toBeGreaterThan(0);
        expect(hits[0].message).toMatch(
          /rounded-xl.*rounded-2xl.*rounded-full/,
        );
      }

      // Allowed design-system radii and plain non-class strings pass cleanly.
      for (const allowed of [
        `export const OK1 = () => <button type="button" className="rounded-xl">ok</button>;`,
        `export const OK2 = () => <div className="rounded-2xl">card</div>;`,
        `export const OK3 = () => <span className="rounded-full">pill</span>;`,
        `export const OK4 = () => "documentation mentions rounded-md";`,
      ]) {
        const hits = await lintSnippet(
          allowed,
          "frontend/src/components/example/SoftCorner.tsx",
        );
        expect(hits, allowed).toEqual([]);
      }

      // Baseline file exceeding its cap is rejected.
      const baselinePath = path.join(
        repoRoot,
        "scripts/rounded-corner-baseline.json",
      );
      const baseline = JSON.parse(readFileSync(baselinePath, "utf8")) as {
        counts: Record<string, number>;
      };
      const cappedFile = "frontend/src/components/assets/MountStatePill.tsx";
      expect(baseline.counts[cappedFile]).toBe(1);
      const grownHits = await lintSnippet(
        `import clsx from "clsx"; export const f = () => clsx("rounded-md", "rounded-sm");`,
        cappedFile,
      );
      expect(grownHits.length).toBe(1);

      // Every baseline file must exist and remain within its cap.
      const missingFiles = Object.keys(baseline.counts).filter(
        (rel) => !existsSync(path.join(repoRoot, rel)),
      );
      expect(missingFiles).toEqual([]);
      const results = await eslint.lintFiles(Object.keys(baseline.counts));
      for (const result of results) {
        const rel = path
          .relative(repoRoot, result.filePath)
          .split(path.sep)
          .join("/");
        const hardCornerErrors = result.messages.filter(
          (m) => m.ruleId === "assetiweave/no-hard-corners",
        );
        expect(hardCornerErrors, rel).toEqual([]);
      }
    },
  );
});

describe("WorkspacePageShell 与主副滚动面静态边界", () => {
  const collectProductionFiles = (dir: string): string[] => {
    const results: string[] = [];
    for (const entry of readdirSync(dir, { withFileTypes: true })) {
      const full = path.resolve(dir, entry.name);
      if (entry.isDirectory()) {
        results.push(...collectProductionFiles(full));
        continue;
      }
      if (
        !/\.(ts|tsx)$/.test(entry.name) ||
        /\.(test|spec)\.(ts|tsx)$/.test(entry.name)
      ) {
        continue;
      }
      results.push(full);
    }
    return results;
  };

  it("forbids pages from importing CollapsibleHeader directly and enforces WorkspacePageShell on Prototype A workspaces", () => {
    const pagesDir = path.resolve(sourceRoot, "pages");
    const pageFiles = collectProductionFiles(pagesDir);

    const violations: string[] = [];
    for (const filePath of pageFiles) {
      const content = readFileSync(filePath, "utf8");
      if (
        /\b(CollapsibleHeader|CollapsibleHeaderProvider|useCollapsibleHeaderState)\b/.test(
          content,
        )
      ) {
        violations.push(filePath);
      }
    }
    expect(violations).toEqual([]);

    const prototypeAPages = [
      path.resolve(pagesDir, "catalog/CatalogPage.tsx"),
      path.resolve(pagesDir, "sources/SourcesPage.tsx"),
      path.resolve(pagesDir, "groups/SkillGroupsPage.tsx"),
      path.resolve(pagesDir, "mounts/SkillMountsPage.tsx"),
      path.resolve(pagesDir, "conversations/ConversationsPage.tsx"),
      path.resolve(pagesDir, "memory/MemoryPage.tsx"),
    ];
    for (const pagePath of prototypeAPages) {
      const content = readFileSync(pagePath, "utf8");
      expect(content).toContain("WorkspacePageShell");
    }
  });

  it("forbids legacy onScrollCapture, data-collapsible-scroll, and leaked data-workspace-toolbar across pages and components", () => {
    const pagesDir = path.resolve(sourceRoot, "pages");
    const componentsDir = path.resolve(sourceRoot, "components");
    const shellFile = path.resolve(
      componentsDir,
      "common/WorkspacePageShell.tsx",
    );
    const targetFiles = [
      ...collectProductionFiles(pagesDir),
      ...collectProductionFiles(componentsDir),
    ];

    const violations: string[] = [];
    const forbiddenPattern =
      /\b(onScrollCapture|PRIMARY_SCROLL_TARGET_ATTRIBUTE|isPrimaryScrollTarget|scrollTargets)\b|data-collapsible-scroll/;

    for (const filePath of targetFiles) {
      const content = readFileSync(filePath, "utf8");
      if (forbiddenPattern.test(content)) {
        violations.push(filePath);
      }
      if (
        filePath !== shellFile &&
        content.includes("data-workspace-toolbar")
      ) {
        violations.push(filePath);
      }
    }
    expect(violations).toEqual([]);
  });
});

function collectProductionSourceFiles(dir: string): string[] {
  const results: string[] = [];
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const full = path.resolve(dir, entry.name);
    if (entry.isDirectory()) {
      results.push(...collectProductionSourceFiles(full));
      continue;
    }
    if (
      !/\.(ts|tsx|css)$/.test(entry.name) ||
      /\.(test|spec)\.(ts|tsx)$/.test(entry.name)
    ) {
      continue;
    }
    results.push(full);
  }
  return results;
}

describe("统一通知体系、合法状态色 Token 与退役横幅静态门禁", () => {
  it("blocks undefined Tailwind state color classes across production frontend source", () => {
    const prodFiles = collectProductionSourceFiles(sourceRoot);
    const forbiddenColorTokenPattern =
      /(?:\b(?:text|bg|border|ring|outline|from|to|via|fill|stroke|divide|shadow|accent|caret|decoration|placeholder)-destructive\b|\bstatus-(?:danger|add|warning|success)\b)/;

    const violations: string[] = [];
    for (const filePath of prodFiles) {
      const relativePath = path
        .relative(repoRoot, filePath)
        .split(path.sep)
        .join("/");
      const lines = readFileSync(filePath, "utf8").split(/\r?\n/);
      lines.forEach((line, index) => {
        if (forbiddenColorTokenPattern.test(line)) {
          violations.push(`${relativePath}:${index + 1}: ${line.trim()}`);
        }
      });
    }

    expect(violations).toEqual([]);
  });

  it("blocks retired local notice/banner components and legacy error styles from returning", () => {
    const prodFiles = collectProductionSourceFiles(sourceRoot);
    const retiredPattern =
      /\b(PricingPanelNotice|UnmatchedBindingsBanner|MemoryRecentBanners|MemoryLastSyncBar|WebAccountReauthBanner|WebAccountSwitcherBar|MemoryTimeRangeBar|TaskSummaryBanner)\b|(?:^|[^\w-])log-viewer-error\b/;

    const violations: string[] = [];
    for (const filePath of prodFiles) {
      const relativePath = path
        .relative(repoRoot, filePath)
        .split(path.sep)
        .join("/");
      const lines = readFileSync(filePath, "utf8").split(/\r?\n/);
      lines.forEach((line, index) => {
        if (retiredPattern.test(line)) {
          violations.push(`${relativePath}:${index + 1}: ${line.trim()}`);
        }
      });
    }

    expect(violations).toEqual([]);

    for (const retiredRelativePath of [
      "components/memory/recent/MemoryRecentBanners.tsx",
      "components/memory/recent/MemoryLastSyncBar.tsx",
      "components/memory/recent/MemoryTimeRangeBar.tsx",
      "components/conversations/webAccounts/WebAccountReauthBanner.tsx",
      "components/conversations/WebAccountSwitcherBar.tsx",
    ]) {
      expect(existsSync(path.resolve(sourceRoot, retiredRelativePath))).toBe(
        false,
      );
    }
  });

  it("forbids legacy notification prop drilling and controlled NotificationBanner props", () => {
    const bannerSource = readFileSync(
      path.resolve(
        sourceRoot,
        "components/notifications/NotificationBanner.tsx",
      ),
      "utf8",
    );
    for (const deadSymbol of [
      "NotificationBannerProps",
      "toControlledRecord",
      "isControlled",
      "export type {",
    ]) {
      expect(bannerSource).not.toContain(deadSymbol);
    }

    const legacyBridgePattern =
      /\b(showNotification|dismissNotification|onDismissNotification|onNotify|onNotifyError|onNotifySuccess)\b/;
    for (const contractFile of [
      "hooks/catalog/useCatalogController.ts",
      "layouts/app/AppLayout.tsx",
      "router/AppRouter.tsx",
      "router/routeTree.tsx",
    ]) {
      const content = readFileSync(
        path.resolve(sourceRoot, contractFile),
        "utf8",
      );
      expect(content, contractFile).not.toMatch(legacyBridgePattern);
    }

    const prodFiles = collectProductionSourceFiles(sourceRoot).filter((file) =>
      /\.(ts|tsx)$/.test(file),
    );
    const propDrillingPattern =
      /\b(onNotify|onNotifyError|onNotifySuccess|onDismissNotification)\b/;
    const violations: string[] = [];
    for (const filePath of prodFiles) {
      const relativePath = path
        .relative(repoRoot, filePath)
        .split(path.sep)
        .join("/");
      const lines = readFileSync(filePath, "utf8").split(/\r?\n/);
      lines.forEach((line, index) => {
        if (propDrillingPattern.test(line)) {
          violations.push(`${relativePath}:${index + 1}: ${line.trim()}`);
        }
      });
    }

    expect(violations).toEqual([]);
  });
});

function checkAppBrandBadgeSnippet(
  code: string,
  relativePath: string,
): string[] {
  if (
    relativePath.endsWith("components/apps/AppBrandBadge.tsx") ||
    relativePath.endsWith("components/settings/IconCenterSettingsPanel.tsx")
  ) {
    return [];
  }
  const hits: string[] = [];
  if (
    /<Badge\b[^>]*>[\s\S]*?(?:identity\??\.displayName|resolveAppIdentity\([^)]*\)\??\.displayName)[\s\S]*?<\/Badge>/.test(
      code,
    )
  ) {
    hits.push(
      `${relativePath}: render app icons with <AppBrandBadge> from Icon Center instead of resolveAppIdentity + <Badge>`,
    );
  }
  return hits;
}

function checkPageReuseSnippet(code: string, relativePath: string): string[] {
  const hits: string[] = [];
  const usesShell = /\bWorkspacePageShell\b/.test(code);
  if (!usesShell) return hits;

  const hasToolbarSearch = /<(?:DebouncedToolbarSearch|ToolbarSearch)\b/.test(
    code,
  );
  const hasToolbarContainer =
    /<(?:DataToolbar|AssetToolbar|[A-Z][A-Za-z0-9]*Toolbar)\b/.test(code);
  if (hasToolbarSearch && !hasToolbarContainer) {
    hits.push(
      `${relativePath}: WorkspacePageShell pages using search inputs must use DataToolbar / *Toolbar instead of embedding search inside columns`,
    );
  }
  if (/\bResizableColumns\b/.test(code)) {
    const columnPattern = /<(ColumnPanel|section)\b/g;
    let match: RegExpExecArray | null;
    while ((match = columnPattern.exec(code)) !== null) {
      const closeTag = `</${match[1]}>`;
      const endIdx = code.indexOf(closeTag, match.index);
      const block =
        endIdx >= 0 ? code.slice(match.index, endIdx) : code.slice(match.index);
      if (/<(?:DebouncedToolbarSearch|ToolbarSearch)\b/.test(block)) {
        hits.push(
          `${relativePath}: place search inputs in the top DataToolbar instead of embedding them inside ColumnPanel/section`,
        );
        break;
      }
    }
  }
  if (/grid-cols-\[minmax\(\d+px,/.test(code)) {
    hits.push(
      `${relativePath}: use <ResizableColumns> instead of ad-hoc pixel grid-cols-[minmax(...px,...)] split layouts`,
    );
  }
  return hits;
}

const QUERY_SKELETON_ALLOWLIST = new Set<string>();

function checkQuerySkeletonSnippet(
  code: string,
  relativePath: string,
): string[] {
  if (QUERY_SKELETON_ALLOWLIST.has(relativePath)) return [];
  const usesQuery =
    /\b(?:use(?:Infinite)?Query|useAiBusinessBindings)\s*\(/.test(code);
  if (!usesQuery) return [];
  const hasSkeleton =
    /<(?:[A-Za-z0-9]*Skeleton|ConversationLoadingState)\b/.test(code);
  if (!hasSkeleton) {
    return [
      `${relativePath}: query-backed page/view must render a *Skeleton / ConversationLoadingState placeholder while pending (ADR-0010)`,
    ];
  }
  return [];
}

function checkWorkspaceToolbarSlotSnippet(
  code: string,
  relativePath: string,
): string[] {
  const hits: string[] = [];
  let cursor = 0;
  while (cursor < code.length) {
    const start = code.indexOf("<WorkspaceToolbarSlot", cursor);
    if (start < 0) break;
    const end = code.indexOf("</WorkspaceToolbarSlot>", start);
    if (end < 0) break;
    const block = code.slice(start, end);
    if (/<PageMetrics\b/.test(block)) {
      hits.push(
        `${relativePath}: do not place <PageMetrics> inside <WorkspaceToolbarSlot>; lift it into <PageHeader actions={<PageMetrics />} /> so it collapses with the header`,
      );
    }
    cursor = end + "</WorkspaceToolbarSlot>".length;
  }
  return hits;
}

function extractValidTailwindThemeColors(
  tailwindConfigSource: string,
): Set<string> {
  const colors = new Set<string>();
  const pattern = /"(theme-[a-z-]+)"\s*:/g;
  let match: RegExpExecArray | null;
  while ((match = pattern.exec(tailwindConfigSource)) !== null) {
    colors.add(match[1]);
  }
  return colors;
}

const OUT_OF_SCOPE_MOCK_THEME_ALLOWLIST = [
  "frontend/src/components/agent-workspace/",
  "frontend/src/components/agent-session/",
  "frontend/src/components/common/AccountPill.tsx",
  "frontend/src/components/common/AccountManagerModal.tsx",
  // Out-of-scope chat/team branches inside AiCapabilitiesPage.tsx still use bg-theme-background.
  "frontend/src/pages/ai-capabilities/AiCapabilitiesPage.tsx",
];

function checkUndefinedThemeTokensSnippet(
  code: string,
  relativePath: string,
  validThemeColors: ReadonlySet<string>,
): string[] {
  if (
    OUT_OF_SCOPE_MOCK_THEME_ALLOWLIST.some(
      (prefix) => relativePath === prefix || relativePath.startsWith(prefix),
    )
  ) {
    return [];
  }
  const hits: string[] = [];
  const pattern =
    /\b(?:bg|text|border|divide|ring|from|to|via)-(theme-[a-z-]+)\b/g;
  let match: RegExpExecArray | null;
  while ((match = pattern.exec(code)) !== null) {
    const token = match[1];
    if (!validThemeColors.has(token)) {
      hits.push(
        `${relativePath}: undefined Tailwind theme color token "${token}" (not declared in frontend/tailwind.config.ts)`,
      );
    }
  }
  return hits;
}

function findMatchingBrace(code: string, openBraceIndex: number): number {
  let depth = 0;
  let i = openBraceIndex;
  while (i < code.length) {
    const ch = code[i];
    const next = code[i + 1];
    if (ch === "/" && next === "/") {
      i += 2;
      while (i < code.length && code[i] !== "\n") i += 1;
      continue;
    }
    if (ch === "/" && next === "*") {
      i += 2;
      while (i < code.length && !(code[i] === "*" && code[i + 1] === "/"))
        i += 1;
      i += 2;
      continue;
    }
    if (ch === '"' || ch === "'" || ch === "`") {
      const quote = ch;
      i += 1;
      while (i < code.length) {
        if (code[i] === "\\") {
          i += 2;
          continue;
        }
        if (code[i] === quote) {
          i += 1;
          break;
        }
        i += 1;
      }
      continue;
    }
    if (ch === "{") depth += 1;
    else if (ch === "}") {
      depth -= 1;
      if (depth === 0) return i;
    }
    i += 1;
  }
  return code.length - 1;
}

const SILENT_SUBMIT_ALLOWLIST = new Set<string>();

function checkSilentBackgroundSubmitSnippet(
  code: string,
  relativePath: string,
): string[] {
  if (SILENT_SUBMIT_ALLOWLIST.has(relativePath)) return [];
  const hits: string[] = [];
  if (/\b[A-Za-z0-9_]*(?:StartedToast|startedToast)\b/.test(code)) {
    hits.push(
      `${relativePath}: remove *StartedToast success notice; background tasks submit silently and report via Task Center`,
    );
  }
  const asyncFnPattern =
    /\basync\s+function\s+\w*\s*\([^)]*\)\s*(?::[^{=]+)?\{|(?:=|:|\(|,|\{)\s*async\s*\([^)]*\)\s*(?::[^{=]+)?=>\s*\{|\basync\s+[A-Za-z_$]\w*\s*\([^)]*\)\s*(?::[^{]+)?\{/g;
  let match: RegExpExecArray | null;
  while ((match = asyncFnPattern.exec(code)) !== null) {
    const braceIdx = code.indexOf(
      "{",
      match.index + (match[0].startsWith("{") ? 1 : 0),
    );
    if (braceIdx < 0) continue;
    const endIdx = findMatchingBrace(code, braceIdx);
    const body = code.slice(braceIdx, endIdx + 1);
    if (
      /\bawait\s+start[A-Z]\w*\s*\(/.test(body) &&
      /\bnotify\.success\s*\(/.test(body)
    ) {
      hits.push(
        `${relativePath}: async handler awaiting start* background task must not call notify.success()`,
      );
    } else if (
      /\bawait\s+[A-Za-z0-9_.]*(?:Sync|sync|refresh|install|upgrade|uninstall|checkUpdates|mutateAsync)[A-Za-z0-9_]*\s*\(/.test(
        body,
      ) &&
      /\bnotify\.success\s*\([^)]*(?:已提交|已开始|已在后台|后台启动)/.test(
        body,
      )
    ) {
      hits.push(
        `${relativePath}: async handler submitting background work must not show a "submitted/started in background" notify.success()`,
      );
    }
  }
  return hits;
}

const REQUIRED_ROUTE_LOADER_PATTERN =
  /^\/(?:conversations|memory|ai-providers|skills)\/|^\/ai-capabilities\/bindings$/;

function checkConversationRouteLoaders(routeTreeSource: string): string[] {
  const hits: string[] = [];
  const routePattern = /createRoute\s*\(\s*\{/g;
  let match: RegExpExecArray | null;
  while ((match = routePattern.exec(routeTreeSource)) !== null) {
    const openBrace = routeTreeSource.indexOf("{", match.index);
    const closeBrace = findMatchingBrace(routeTreeSource, openBrace);
    const body = routeTreeSource.slice(openBrace, closeBrace + 1);
    const pathMatch = body.match(/path:\s*["']([^"']+)["']/);
    if (!pathMatch) continue;
    const routePath = pathMatch[1];
    if (REQUIRED_ROUTE_LOADER_PATTERN.test(routePath)) {
      if (!/\bloader\s*:/.test(body)) {
        hits.push(
          `routeTree.tsx: route "${routePath}" must define a loader: prefetch function`,
        );
      }
    }
    if (
      routePath !== "/" &&
      routePath !== "*" &&
      routePath !== "/under-construction" &&
      !/<Navigate\b/.test(body) &&
      /\bcomponent\s*:\s*\(\s*\)\s*=>/.test(body)
    ) {
      hits.push(
        `routeTree.tsx: route "${routePath}" must use a named stable component instead of an inline arrow function`,
      );
    }
  }
  return hits;
}

describe("#534 retro/correct 自动化门禁与真实错例反证", () => {
  const collectProdTsFiles = (dir: string): string[] =>
    collectProductionSourceFiles(dir).filter((file) =>
      /\.(ts|tsx)$/.test(file),
    );

  it("enforces Icon Center AppBrandBadge instead of resolveAppIdentity + <Badge>", () => {
    const badSnippet = `
      const identity = resolveAppIdentity(session.adapter_id);
      return <Badge tone="neutral">{identity?.displayName ?? session.adapter_id}</Badge>;
    `;
    const badNoOptionalChain = `
      const identity = resolveAppIdentity(session.adapter_id);
      return <Badge tone="neutral">{identity.displayName}</Badge>;
    `;
    expect(
      checkAppBrandBadgeSnippet(
        badSnippet,
        "frontend/src/pages/conversations/SkillInvocationsPage.tsx",
      ).length,
    ).toBeGreaterThan(0);
    expect(
      checkAppBrandBadgeSnippet(
        badNoOptionalChain,
        "frontend/src/pages/conversations/SkillInvocationsPage.tsx",
      ).length,
    ).toBeGreaterThan(0);

    const files = [
      ...collectProdTsFiles(path.resolve(sourceRoot, "pages")),
      ...collectProdTsFiles(path.resolve(sourceRoot, "components")),
    ].filter((file) => file.endsWith(".tsx"));
    const violations = files.flatMap((file) =>
      checkAppBrandBadgeSnippet(
        readFileSync(file, "utf8"),
        path.relative(repoRoot, file).split(path.sep).join("/"),
      ),
    );
    expect(violations).toEqual([]);
  });

  it("enforces DataToolbar, no embedded column search, and ResizableColumns on WorkspacePageShell pages", () => {
    const badEmbeddedSearch = `
      export function BadPage() {
        return (
          <WorkspacePageShell toolbar={<div>metrics</div>}>
            <div className="grid grid-cols-[minmax(280px,360px)_minmax(0,1fr)]">
              <section><DebouncedToolbarSearch value="" onChange={() => {}} commitDelayMs={200} placeholder="x" /></section>
            </div>
          </WorkspacePageShell>
        );
      }
    `;
    const proofHits = checkPageReuseSnippet(
      badEmbeddedSearch,
      "frontend/src/pages/conversations/BadPage.tsx",
    );
    expect(proofHits.length).toBeGreaterThanOrEqual(2);

    const badColumnSearchLong = `
      export function BadPage2() {
        return (
          <WorkspacePageShell toolbar={<DataToolbar ariaLabel="x" leading={null} actions={null} />}>
            <ResizableColumns columns={[]}>
              <ColumnPanel title="x" icon={null}>
                ${"/* filler */\n".repeat(60)}
                <DebouncedToolbarSearch value="" onChange={() => {}} commitDelayMs={200} placeholder="x" />
              </ColumnPanel>
            </ResizableColumns>
          </WorkspacePageShell>
        );
      }
    `;
    expect(
      checkPageReuseSnippet(
        badColumnSearchLong,
        "frontend/src/pages/conversations/BadPage2.tsx",
      ).length,
    ).toBe(1);

    const pageFiles = collectProdTsFiles(
      path.resolve(sourceRoot, "pages"),
    ).filter((file) => file.endsWith(".tsx"));
    const violations = pageFiles.flatMap((file) =>
      checkPageReuseSnippet(
        readFileSync(file, "utf8"),
        path.relative(repoRoot, file).split(path.sep).join("/"),
      ),
    );
    expect(violations).toEqual([]);
  });

  it("keeps AppShortcutIcon wired to Icon Center useBrandIconRegistry", () => {
    const source = readFileSync(
      path.resolve(sourceRoot, "components/apps/AppShortcutIcon.tsx"),
      "utf8",
    );
    expect(source).toContain("useBrandIconRegistry");
    expect(source).toMatch(/useBrandIconRegistry\s*\(\s*\)/);
  });

  it("forbids PageMetrics inside WorkspaceToolbarSlot so header capsules collapse together", () => {
    const badSlot = `
      <WorkspaceToolbarSlot>
        <div><PageMetrics metrics={[]} /></div>
        <DataToolbar ariaLabel="x" leading={null} actions={null} />
      </WorkspaceToolbarSlot>
    `;
    expect(
      checkWorkspaceToolbarSlotSnippet(
        badSlot,
        "frontend/src/components/ai-providers/acp/BadView.tsx",
      ).length,
    ).toBe(1);

    const files = [
      ...collectProdTsFiles(path.resolve(sourceRoot, "pages")),
      ...collectProdTsFiles(path.resolve(sourceRoot, "components")),
    ].filter((file) => file.endsWith(".tsx"));
    const violations = files.flatMap((file) =>
      checkWorkspaceToolbarSlotSnippet(
        readFileSync(file, "utf8"),
        path.relative(repoRoot, file).split(path.sep).join("/"),
      ),
    );
    expect(violations).toEqual([]);
  });

  it("requires skeleton loading states on query-backed pages and workspace views (ADR-0010)", () => {
    const badNoSkeleton = `
      // mentions SomeSkeleton in a comment only
      export function BadQueryPage() {
        const q = useQuery({ queryKey: ["x"], queryFn: async () => [] });
        return <div>{q.data?.length}</div>;
      }
    `;
    expect(
      checkQuerySkeletonSnippet(
        badNoSkeleton,
        "frontend/src/pages/conversations/BadQueryPage.tsx",
      ).length,
    ).toBeGreaterThan(0);

    const badView = `
      export function BadView() {
        const q = useAiBusinessBindings();
        return <div>{q.data?.slots.length}</div>;
      }
    `;
    expect(
      checkQuerySkeletonSnippet(
        badView,
        "frontend/src/components/runtime/bindings/BadView.tsx",
      ).length,
    ).toBe(1);

    const targetFiles = [
      ...collectProdTsFiles(path.resolve(sourceRoot, "pages")),
      ...collectProdTsFiles(path.resolve(sourceRoot, "components")).filter(
        (file) => /(?:View|Workspace)\.tsx$/.test(file),
      ),
    ].filter((file) => file.endsWith(".tsx"));
    const violations = targetFiles.flatMap((file) =>
      checkQuerySkeletonSnippet(
        readFileSync(file, "utf8"),
        path.relative(repoRoot, file).split(path.sep).join("/"),
      ),
    );
    expect(violations).toEqual([]);
  });

  it("forbids undefined Tailwind theme-* color classes outside out-of-scope chat/team mock shell", () => {
    const tailwindConfig = readFileSync(
      path.resolve(repoRoot, "frontend/tailwind.config.ts"),
      "utf8",
    );
    const validThemeColors = extractValidTailwindThemeColors(tailwindConfig);
    expect(validThemeColors.has("theme-card-border")).toBe(true);
    expect(validThemeColors.has("theme-border")).toBe(false);

    expect(
      checkUndefinedThemeTokensSnippet(
        `<div className="border-theme-border divide-theme-border" />`,
        "frontend/src/components/conversations/usage/Bad.tsx",
        validThemeColors,
      ).length,
    ).toBe(2);

    const files = [
      ...collectProdTsFiles(path.resolve(sourceRoot, "pages")),
      ...collectProdTsFiles(path.resolve(sourceRoot, "components")),
      ...collectProdTsFiles(path.resolve(sourceRoot, "layouts")),
    ];
    const violations = files.flatMap((file) =>
      checkUndefinedThemeTokensSnippet(
        readFileSync(file, "utf8"),
        path.relative(repoRoot, file).split(path.sep).join("/"),
        validThemeColors,
      ),
    );
    expect(violations).toEqual([]);
  });

  it("enforces silent background task submission without *StartedToast or notify.success after await start*/sync*", () => {
    const badSubmit = `
      async function handleStartBackfill() {
        try {
          await startConversationSkillBackfill();
          notify.success(t("conversation.skillInvocations.backfillStartedToast"));
        } catch (err) {
          notify.error(String(err));
        }
      }
    `;
    expect(
      checkSilentBackgroundSubmitSnippet(
        badSubmit,
        "frontend/src/pages/conversations/SkillInvocationsPage.tsx",
      ).length,
    ).toBe(2);

    const badCallbackSubmit = `
      const run = useCallback(async () => {
        const label = "}";
        await startSync(label);
        notify.success("done");
      }, []);
    `;
    expect(
      checkSilentBackgroundSubmitSnippet(
        badCallbackSubmit,
        "frontend/src/pages/conversations/Bad.tsx",
      ).length,
    ).toBe(1);

    const badMutateSubmit = `
      const handleSyncNow = async () => {
        await syncMutation.mutateAsync();
        notify.success("已提交远程图标同步任务");
      };
    `;
    expect(
      checkSilentBackgroundSubmitSnippet(
        badMutateSubmit,
        "frontend/src/components/settings/IconCenterSettingsPanel.tsx",
      ).length,
    ).toBe(1);

    const prodFiles = collectProdTsFiles(sourceRoot);
    const violations = prodFiles.flatMap((file) =>
      checkSilentBackgroundSubmitSnippet(
        readFileSync(file, "utf8"),
        path.relative(repoRoot, file).split(path.sep).join("/"),
      ),
    );
    expect(violations).toEqual([]);
  });

  it("requires loader prefetches and named components across all in-scope data routes in routeTree.tsx", () => {
    const badRouteTree = `
      export const conversationsSkillInvocationsRoute = createRoute({
        getParentRoute: () => rootRoute,
        path: "/conversations/skill-invocations",
        component: ConversationsSkillInvocationsView,
        pendingComponent: ColumnsPending,
      });
      export const aiProvidersAcpRoute = createRoute({
        getParentRoute: () => rootRoute,
        path: "/ai-providers/acp",
        component: () => <AiProvidersView subNavId="acp" />,
        pendingComponent: ColumnsPending,
      });
    `;
    expect(checkConversationRouteLoaders(badRouteTree).length).toBe(3);

    const routeTree = readFileSync(
      path.resolve(sourceRoot, "router/routeTree.tsx"),
      "utf8",
    );
    expect(checkConversationRouteLoaders(routeTree)).toEqual([]);
  });
});
