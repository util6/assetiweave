#!/usr/bin/env node

import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";

/**
 * 同源变更影响图引擎（#440 / #443）。
 *
 * 作为本地验证执行器与主 CI 流水线的单一事实源，零外部依赖。
 * 遵循 fail-open 原则：未识别路径或基线探测失败一律升级为全量检查。
 */

export function parseWorkspaceMembers(rootDir) {
  const cargoPath = path.join(rootDir, "Cargo.toml");
  if (!fs.existsSync(cargoPath)) return [];
  const source = fs.readFileSync(cargoPath, "utf8");
  const membersMatch = source.match(/\[workspace\][\s\S]*?members\s*=\s*\[([\s\S]*?)\]/m);
  if (!membersMatch) return [];
  const members = [];
  const stringPattern = /"([^"]+)"/g;
  let match;
  while ((match = stringPattern.exec(membersMatch[1])) !== null) {
    members.push(match[1]);
  }
  return members;
}

const DEFAULT_CRATE_ROOTS = [
  { prefix: "backend/agent_contracts/", crate: "agent_contracts" },
  { prefix: "backend/plugin_manager/", crate: "plugin_manager" },
  { prefix: "backend/agent_engine/", crate: "agent_engine" },
  { prefix: "backend/agent_providers/", crate: "agent_providers" },
  { prefix: "backend/asset_core/", crate: "asset_core" },
  { prefix: "backend/brand_icons/", crate: "brand_icons" },
  { prefix: "backend/skills/", crate: "skills" },
  { prefix: "backend/accounts/", crate: "accounts" },
  { prefix: "backend/conversations/", crate: "conversations" },
  { prefix: "backend/web_bridge/", crate: "web_bridge" },
  { prefix: "backend/asset_service/", crate: "asset_service" },
  { prefix: "backend/cli/", crate: "cli" },
  { prefix: "desktop/", crate: "assetiweave" },
];

// Stable ordering keeps affected_crates output deterministic while still allowing
// newly discovered workspace crates to flow through dynamically.
const PREFERRED_WORKSPACE_CRATE_ORDER = [
  "agent_contracts",
  "plugin_manager",
  "agent_engine",
  "agent_providers",
  "asset_core",
  "brand_icons",
  "skills",
  "accounts",
  "conversations",
  "web_bridge",
  "asset_service",
  "cli",
  "assetiweave",
];

function orderWorkspaceCrates(names) {
  const unique = new Set(names);
  return [
    ...PREFERRED_WORKSPACE_CRATE_ORDER.filter((name) => unique.has(name)),
    ...[...unique].filter((name) => !PREFERRED_WORKSPACE_CRATE_ORDER.includes(name)).sort(),
  ];
}

const WORKSPACE_GRAPH_CACHE = new Map();

function normalizeCratePrefix(rootDir, absoluteDir) {
  const relative = path
    .relative(rootDir, absoluteDir)
    .split(path.sep)
    .join("/")
    .replace(/^\.\//, "");
  if (!relative || relative === ".") return "";
  return `${relative.replace(/\/+$/, "")}/`;
}

function buildGraphFromPackages(rootDir, packages) {
  const dirToName = new Map(packages.map((pkg) => [pkg.dir, pkg.name]));
  const nameSet = new Set(packages.map((pkg) => pkg.name));
  const crateRoots = [];
  const directDeps = {};

  for (const pkg of packages) {
    crateRoots.push({
      prefix: normalizeCratePrefix(rootDir, pkg.dir),
      crate: pkg.name,
    });
    const deps = new Set();
    for (const depNameRaw of pkg.depNames ?? []) {
      if (depNameRaw === "workspace-hack") continue;
      const depName = depNameRaw;
      const pathResolved =
        pkg.depPaths?.get(depNameRaw) &&
        path.resolve(pkg.dir, pkg.depPaths.get(depNameRaw));
      const depCrate =
        (pathResolved && dirToName.get(pathResolved)) ??
        (nameSet.has(depName) ? depName : null);
      if (depCrate && depCrate !== pkg.name && depCrate !== "workspace-hack") {
        deps.add(depCrate);
      }
    }
    directDeps[pkg.name] = [...deps];
  }

  crateRoots.sort((left, right) => left.prefix.localeCompare(right.prefix));
  return {
    crateRoots,
    directDeps,
    allWorkspaceCrates: orderWorkspaceCrates(packages.map((pkg) => pkg.name)),
  };
}

function deriveGraphFromCargoMetadata(rootDir) {
  if (!fs.existsSync(path.join(rootDir, "Cargo.toml"))) return null;

  let metadata;
  try {
    const stdout = execFileSync("cargo", ["metadata", "--no-deps", "--format-version", "1"], {
      cwd: rootDir,
      encoding: "utf8",
      stdio: ["ignore", "pipe", "pipe"],
      timeout: 60_000,
      maxBuffer: 64 * 1024 * 1024,
      env: { ...process.env, CARGO_TERM_COLOR: "never" },
    });
    metadata = JSON.parse(stdout);
  } catch {
    return null;
  }

  if (
    !metadata ||
    !Array.isArray(metadata.packages) ||
    !Array.isArray(metadata.workspace_members) ||
    metadata.workspace_members.length === 0
  ) {
    return null;
  }

  const memberIds = new Set(metadata.workspace_members);
  const packages = [];
  for (const pkg of metadata.packages) {
    if (!memberIds.has(pkg.id)) continue;
    if (!pkg.name || pkg.name === "workspace-hack") continue;
    if (!pkg.manifest_path) continue;
    const dir = path.resolve(path.dirname(pkg.manifest_path));
    const depNames = [];
    const depPaths = new Map();
    for (const dep of pkg.dependencies ?? []) {
      if (!dep?.name) continue;
      depNames.push(dep.name);
      if (dep.path) depPaths.set(dep.name, dep.path);
    }
    packages.push({ name: pkg.name, dir, depNames, depPaths });
  }
  if (packages.length === 0) return null;

  // cargo metadata canonicalizes manifest paths (e.g. /private/var on macOS);
  // relativize against the canonical root so prefixes match repository paths.
  let canonicalRoot = rootDir;
  try {
    canonicalRoot = fs.realpathSync(rootDir);
  } catch {
    canonicalRoot = rootDir;
  }
  return { source: "metadata", ...buildGraphFromPackages(canonicalRoot, packages) };
}

function parseManifestDependencyDeclarations(source) {
  const depNames = [];
  const depPaths = new Map();
  let section = "";
  const dependencySectionPattern =
    /^(?:target\.[^.]+\.)?(?:dependencies|dev-dependencies|build-dependencies)$/;

  for (const rawLine of source.split(/\r?\n/)) {
    const header = rawLine.match(/^\s*\[([^\]]+)\]\s*$/);
    if (header) {
      section = header[1].trim();
      continue;
    }
    if (!dependencySectionPattern.test(section)) continue;
    const declaration = rawLine.match(/^\s*([A-Za-z0-9_-]+)\s*=\s*(.+?)\s*$/);
    if (!declaration) continue;
    const depKey = declaration[1];
    const value = declaration[2];
    const packageMatch = value.match(/\bpackage\s*=\s*"([^"]+)"/);
    const depName = packageMatch ? packageMatch[1] : depKey;
    depNames.push(depName);
    const pathMatch = value.match(/\bpath\s*=\s*"([^"]+)"/);
    if (pathMatch) {
      depPaths.set(depName, pathMatch[1]);
    }
  }
  return { depNames, depPaths };
}

function deriveGraphFromManifest(rootDir) {
  const members = parseWorkspaceMembers(rootDir);
  if (members.length === 0) return null;
  const packages = [];
  for (const member of members) {
    const memberDir = path.resolve(rootDir, member);
    const manifestPath = path.join(memberDir, "Cargo.toml");
    if (!fs.existsSync(manifestPath)) continue;
    const source = fs.readFileSync(manifestPath, "utf8");
    const nameMatch = source.match(/\[package\][\s\S]*?^\s*name\s*=\s*"([^"]+)"/m);
    if (!nameMatch) continue;
    if (nameMatch[1] === "workspace-hack") continue;
    const { depNames, depPaths } = parseManifestDependencyDeclarations(source);
    packages.push({ name: nameMatch[1], dir: memberDir, depNames, depPaths });
  }
  if (packages.length === 0) return null;
  return { source: "manifest", ...buildGraphFromPackages(rootDir, packages) };
}

function defaultWorkspaceGraph() {
  const directDeps = {};
  for (const entry of DEFAULT_CRATE_ROOTS) directDeps[entry.crate] = [];
  return {
    source: "default",
    crateRoots: DEFAULT_CRATE_ROOTS,
    directDeps,
    allWorkspaceCrates: orderWorkspaceCrates(DEFAULT_CRATE_ROOTS.map((entry) => entry.crate)),
  };
}

export function loadWorkspaceGraph(rootDir, { refresh = false } = {}) {
  const resolvedRoot = path.resolve(rootDir);
  if (!refresh && WORKSPACE_GRAPH_CACHE.has(resolvedRoot)) {
    return WORKSPACE_GRAPH_CACHE.get(resolvedRoot);
  }
  const graph =
    deriveGraphFromCargoMetadata(resolvedRoot) ??
    deriveGraphFromManifest(resolvedRoot) ??
    defaultWorkspaceGraph();
  WORKSPACE_GRAPH_CACHE.set(resolvedRoot, graph);
  return graph;
}

export function clearWorkspaceGraphCache() {
  WORKSPACE_GRAPH_CACHE.clear();
}

const REPO_ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const WORKSPACE_GRAPH = loadWorkspaceGraph(REPO_ROOT);
const CRATE_ROOTS = WORKSPACE_GRAPH.crateRoots;

/**
 * 工作区 crate 的直接依赖（含普通与 dev-dependencies 中指向工作区成员的边），
 * 由 `cargo metadata --no-deps` 动态推导（缓存于 loadWorkspaceGraph），
 * 底层 crate 变更时所有直接及传递上游均纳入检查集合。
 */
const CRATE_DIRECT_DEPS = WORKSPACE_GRAPH.directDeps;

export const ALL_WORKSPACE_CRATES = WORKSPACE_GRAPH.allWorkspaceCrates;


const FULL_TRIGGER_FILES = new Set([
  "package.json",
  "pnpm-lock.yaml",
  "pnpm-workspace.yaml",
  "Cargo.toml",
  "Cargo.lock",
  "clippy.toml",
  "rust-toolchain.toml",
  ".config/nextest.toml",
  "deny.toml",
  ".github/workflows/ci.yml",
  "scripts/change-impact.mjs",
  "scripts/change-impact.test.mjs",
  "scripts/verify-changed.mjs",
  "scripts/verify-changed.test.mjs",
  "scripts/check-module-boundaries.sh",
  "scripts/check-module-boundaries.test.sh",
  "scripts/check-rust-production-pattern.mjs",
  "scripts/rust-test-files.mjs",
]);

// 工作区构建与工具链配置目录（hakari/nextest 等）一律 fail-open 全量检查。
const FULL_TRIGGER_PREFIXES = [".config/", "workspace-hack/"];

function isFullTriggerPath(filePath) {
  return (
    FULL_TRIGGER_FILES.has(filePath) ||
    FULL_TRIGGER_PREFIXES.some((prefix) => filePath.startsWith(prefix))
  );
}

const DOCS_ONLY_FILES = new Set([
  "README.md",
  "CHANGELOG.md",
  "CONTEXT.md",
  "AGENTS.md",
  "CLAUDE.md",
  ".gitignore",
  ".gitattributes",
  ".editorconfig",
]);

const DOCS_ONLY_PREFIXES = [
  "docs/",
  "agent-docs/adr/",
  "agent-docs/governance/",
  "agent-docs/feature-plans/",
  ".vscode/",
  ".idea/",
];

const FRONTEND_CONFIG_FILES = new Set([
  "eslint.config.mjs",
  "knip.json",
  ".prettierrc.json",
  ".prettierignore",
  "scripts/lint-architecture.mjs",
  "scripts/check-frontend-line-limits.mjs",
  "scripts/check-frontend-line-limits.test.mjs",
  "scripts/frontend-line-limits.baseline.json",
  "scripts/native-title-baseline.json",
  "scripts/check-entry-chunk-budget.mjs",
  "scripts/check-entry-chunk-budget.test.mjs",
  "scripts/build-artifacts.mjs",
  "scripts/build-artifacts.test.mjs",
  "scripts/line-limits.mjs",
  "scripts/line-limits.test.mjs",
]);

const GUARD_ONLY_FILES = new Set([
  "scripts/check-no-tenants.mjs",
  "scripts/check-no-tenants.test.mjs",
  "scripts/check-sql-table-ownership.mjs",
  "scripts/check-sql-table-ownership.test.mjs",
  "scripts/table-ownership.json",
  "scripts/check-workspace-dep-policy.mjs",
  "scripts/check-workspace-dep-policy.test.mjs",
  "scripts/workspace-dep-policy.json",
  "scripts/check-no-conversation-sources.mjs",
  "scripts/check-no-conversation-sources.test.mjs",
  "scripts/check-plugin-architecture-guards.mjs",
  "scripts/check-plugin-architecture-guards.test.mjs",
  "scripts/check-rust-integration-entries.mjs",
  "scripts/check-rust-integration-entries.test.mjs",
  "scripts/check-cross-platform-guards.mjs",
  "scripts/check-cross-platform-guards.test.mjs",
  "scripts/pe-subsystem.mjs",
  "scripts/pe-subsystem.test.mjs",
  "scripts/check-workspace-hack.mjs",
  "scripts/check-workspace-hack.test.mjs",
  "scripts/release-tag.mjs",
  "scripts/verify-providers-live.mjs",
  "scripts/verify-providers-live.test.mjs",
  "scripts/worktree-runner.mjs",
  "scripts/worktree-runner.test.mjs",
  "scripts/verify-hook.mjs",
  "scripts/verify-hook.test.mjs",
  "scripts/rust-test-entry.mjs",
  "scripts/rust-test-entry.test.mjs",
  "scripts/ci-workflow-consistency.test.mjs",
  ".worktree-copy.json",
  ".claude/settings.json",
]);

const RUST_GUARD_FILES = new Set([
  "scripts/check-backend-layer-dependencies.mjs",
  "scripts/backend-layer-dependencies.baseline.json",
  "scripts/check-backend-line-limits.mjs",
  "scripts/check-backend-line-limits.test.mjs",
  "scripts/check-backend-root-layout.mjs",
  "scripts/check-private-task-events.mjs",
  "scripts/check-private-task-events.test.mjs",
  "scripts/private-task-events-baseline.json",
  "scripts/report-backend-legacy-modules.mjs",
  "scripts/backend-legacy-modules.baseline.json",
]);

const CLI_SCRIPT_FILES = new Set([
  "scripts/build-cli.js",
  "scripts/bundle-cli.js",
  "scripts/install.js",
  "scripts/install.test.mjs",
  "scripts/release-audit.js",
  "scripts/release-audit.test.mjs",
  "scripts/run.js",
  "scripts/ensure-tauri-resources.mjs",
]);

const SURFACE_CONTRACT_FILES = new Set([
  "backend/cli/schema/contract.json",
  "agent-docs/generated/surface-matrix.md",
  "scripts/surface-matrix-exemptions.txt",
  "scripts/gen-surface-matrix.py",
  "scripts/gen-surface-matrix.sh",
  "scripts/generate-cli-contract.js",
]);

const ADAPTER_TEST_SCRIPTS = new Set([
  "scripts/conversation-adapter-packages.mjs",
  "scripts/conversation-adapter-packages.test.mjs",
  "scripts/conversation-adapter-isolation.test.mjs",
  "scripts/conversation-adapter-t3code-consistency.test.mjs",
  "scripts/conversation-payload-policy.test.mjs",
  "scripts/internal-execution-path-ignore.test.mjs",
  "scripts/antigravity-aionui-overlay.test.mjs",
  "scripts/antigravity-conversation-adapter.test.mjs",
  "scripts/antigravity-t3code-host.test.mjs",
  "scripts/claude-code-conversation-adapter.test.mjs",
  "scripts/claude-code-t3code-host.test.mjs",
  "scripts/codebuddy-conversation-adapter.test.mjs",
  "scripts/codebuddy-t3code-host.test.mjs",
  "scripts/codex-conversation-adapter.test.mjs",
  "scripts/codex-t3code-host.test.mjs",
  "scripts/opencode-conversation-adapter.test.mjs",
  "scripts/opencode-t3code-host.test.mjs",
  "scripts/web-conversation-adapter.test.mjs",
  "scripts/zcode-conversation-adapter.test.mjs",
  "scripts/verify-adapter-live.mjs",
  "scripts/verify-adapter-live.test.mjs",
  "scripts/export-plugins-repo.mjs",
  "scripts/export-plugins-repo.test.mjs",
]);

// 跨平台敏感路径（#441 / #461）：命中即在 PR 阶段拉起 Windows 快轨。
const FRONTEND_WINDOW_CHROME_PREFIXES = [
  "frontend/src/layouts/app/WindowTitleBar",
  "frontend/src/components/ui/NativeTitleBridge",
  "frontend/src/services/windowChrome",
  "frontend/src/services/appWindowIcon",
];

const DESKTOP_PLATFORM_GLUE_PREFIXES = [
  "desktop/src/adapters/platform",
  "desktop/src/adapters/cli_tools",
  "desktop/src/adapters/prompt_clipboard",
  "desktop/src/state_invalidation/host",
];
const DESKTOP_PLATFORM_GLUE_FILES = new Set(["desktop/src/adapters/mod.rs"]);

const MOUNT_DEPLOYMENT_PREFIXES = [
  "backend/skills/",
  "backend/asset_core/src/application/mounting/",
  "backend/asset_core/src/domain/mounting/",
  "backend/asset_core/src/store/mounting/",
  "backend/asset_core/src/infrastructure/host_filesystem",
  "backend/asset_core/src/infrastructure/host_paths",
  "backend/asset_core/src/infrastructure/host_process",
  "backend/asset_core/src/infrastructure/path_utils",
  "backend/asset_core/src/infrastructure/project_path",
  "backend/asset_core/src/store/path_codec",
  "backend/asset_core/src/store/path_convergence",
];
const MOUNT_DEPLOYMENT_FILES = new Set([
  "backend/asset_core/src/infrastructure/filesystem.rs",
  "desktop/src/adapters/tauri/background_tasks/mounting.rs",
  "desktop/src/adapters/engine/registry/mounting.rs",
]);

const DESKTOP_NATIVE_WINDOW_CONFIG_FILES = new Set([
  "desktop/tauri.conf.json",
  "desktop/tauri.windows.conf.json",
]);
const DESKTOP_NATIVE_WINDOW_CONFIG_PREFIXES = ["desktop/capabilities/"];

const DESKTOP_ENTRY_FILES = new Set([
  "desktop/src/main.rs",
  "desktop/src/bin/assetiweave-engine.rs",
]);
const DESKTOP_ENTRY_PREFIXES = ["desktop/src/bin/"];

const ADAPTER_WINDOWS_SENSITIVE_SCRIPT_PATTERNS = [
  /^scripts\/conversation-adapter-/,
  /^scripts\/.*-conversation-adapter/,
  /^scripts\/.*-t3code-host/,
  /^scripts\/conversation-payload-policy/,
  /^scripts\/antigravity-aionui-overlay/,
  /^scripts\/internal-execution-path-ignore/,
  /^scripts\/verify-adapter-live/,
  /^scripts\/export-plugins-repo/,
];

function isAdapterPackagePath(filePath) {
  return filePath.startsWith("builtin-assets/adapters/");
}

function isConversationAdapterOrHelperPath(filePath) {
  return (
    isAdapterPackagePath(filePath) ||
    ADAPTER_TEST_SCRIPTS.has(filePath) ||
    ADAPTER_WINDOWS_SENSITIVE_SCRIPT_PATTERNS.some((pattern) => pattern.test(filePath))
  );
}

// 跨平台敏感路径的唯一规则表：按声明顺序匹配，首个命中即决定 windowsRule。
// 工作区全量触发与适配器判定复用与 classifySinglePath 相同的事实源，避免两处前缀级联漂移。
const WINDOWS_SENSITIVITY_RULES = [
  {
    rule: "frontend-native-window-chrome",
    matches: (filePath) =>
      filePath.startsWith("frontend/") &&
      FRONTEND_WINDOW_CHROME_PREFIXES.some((prefix) => filePath.startsWith(prefix)),
  },
  {
    rule: "desktop-platform-glue",
    matches: (filePath) =>
      DESKTOP_PLATFORM_GLUE_FILES.has(filePath) ||
      DESKTOP_PLATFORM_GLUE_PREFIXES.some((prefix) => filePath.startsWith(prefix)),
  },
  {
    rule: "mount-deployment-implementation",
    matches: (filePath) =>
      MOUNT_DEPLOYMENT_FILES.has(filePath) ||
      MOUNT_DEPLOYMENT_PREFIXES.some((prefix) => filePath.startsWith(prefix)),
  },
  {
    rule: "desktop-native-window-config",
    matches: (filePath) =>
      DESKTOP_NATIVE_WINDOW_CONFIG_FILES.has(filePath) ||
      DESKTOP_NATIVE_WINDOW_CONFIG_PREFIXES.some((prefix) => filePath.startsWith(prefix)),
  },
  {
    rule: "desktop-main-entry",
    matches: (filePath) =>
      DESKTOP_ENTRY_FILES.has(filePath) ||
      DESKTOP_ENTRY_PREFIXES.some((prefix) => filePath.startsWith(prefix)),
  },
  {
    rule: "workspace-build-toolchain-config",
    matches: isFullTriggerPath,
  },
  {
    rule: "conversation-adapter-or-helper-script",
    matches: isConversationAdapterOrHelperPath,
  },
];

export function classifyWindowsSensitivity(rawPath) {
  const filePath = normalizeRepoPath(rawPath);
  if (!filePath) return null;
  return WINDOWS_SENSITIVITY_RULES.find(({ matches }) => matches(filePath))?.rule ?? null;
}

export function normalizeEventName(event) {
  const normalized = String(event ?? "").trim().toLowerCase();
  return normalized.startsWith("pull_request") ? "pull_request" : "push";
}

export const GITHUB_OUTPUT_KEYS = [
  "mode",
  "docs_only",
  "is_full",
  "run_guards",
  "run_rust_guards",
  "run_frontend",
  "run_rust",
  "run_rust_full_workspace",
  "run_windows",
  "run_cli_e2e",
  "run_conversation_adapters",
  "run_web_companion",
  "rust_has_desktop",
  "rust_has_cli",
  "affected_crates",
  "changed_files",
];

export function normalizeRepoPath(filePath) {
  let normalized = String(filePath ?? "").trim().replace(/\\/g, "/");
  if (normalized.startsWith('"') && normalized.endsWith('"') && normalized.length >= 2) {
    normalized = normalized.slice(1, -1);
  }
  while (normalized.startsWith("./")) {
    normalized = normalized.slice(2);
  }
  return normalized;
}

export const RUST_DOMAINS = ["skills", "conversations", "memory", "accounts", "agents"];

export const RUST_DOMAIN_COUPLING = {
  skills: ["skills"],
  conversations: ["conversations", "memory"],
  memory: ["memory"],
  accounts: ["accounts", "agents"],
  agents: ["agents"],
};

const RUST_DOMAIN_RULES = [
  {
    domain: "skills",
    patterns: [
      /^backend\/skills\//,
      /^backend\/asset_core\/src\/(?:application|domain|store)\/(?:catalog|mounting)\//,
      /^backend\/asset_core\/src\/infrastructure\/(?:scanner\/|target_catalog)/,
      /^backend\/cli\/src\/(?:args|commands|service|view_models|affordance)\/(?:skill|source|profile|mount_state)/,
      /^backend\/cli\/tests\/cli_tests\/(?:skill_cli_tests|group_cli_tests|switch_mounts_cli_tests)\.rs$/,
      /^desktop\/src\/adapters\/tauri\/commands\/(?:catalog|mounting)\//,
      /^desktop\/src\/adapters\/engine\/registry\/(?:catalog|mounting)\.rs$/,
      /^desktop\/src\/adapters\/tauri\/background_tasks\/mounting\.rs$/,
      /^desktop\/src\/adapters\/tauri\/background_tasks\/git_source_pull/,
      /^builtin-assets\/(?:skills|targets)\//,
    ],
  },
  {
    domain: "conversations",
    patterns: [
      /^backend\/conversations\//,
      /^backend\/asset_core\/src\/(?:application|domain|store|infrastructure)\/conversations\//,
      /^backend\/asset_core\/src\/store\/conversation_/,
      /^backend\/asset_core\/src\/infrastructure\/search\//,
      /^backend\/asset_core\/tests\/integration_tests\/conversation_/,
      /^backend\/cli\/src\/(?:args|commands|service|view_models|affordance)\/(?:conversation|adapter_)/,
      /^backend\/cli\/tests\/cli_tests\/(?:conversation_|adapter_upgrade_cli_tests)/,
      /^desktop\/src\/adapters\/tauri\/commands\/conversations\//,
      /^desktop\/src\/adapters\/engine\/registry\/conversations\//,
      /^builtin-assets\/adapters\//,
    ],
  },
  {
    domain: "memory",
    patterns: [
      /^backend\/asset_service\/src\/memory\//,
      /^backend\/asset_core\/src\/(?:application|domain|store|infrastructure)\/memory\//,
      /^backend\/asset_core\/tests\/integration_tests\/adversarial_memory_/,
      /^backend\/cli\/src\/(?:args|commands|service|view_models|affordance)\/memory/,
      /^backend\/cli\/tests\/cli_tests\/adversarial_cli_m2\.rs$/,
      /^desktop\/src\/adapters\/tauri\/commands\/memory\//,
      /^desktop\/src\/adapters\/engine\/registry\/memory\.rs$/,
      /^desktop\/src\/memory_recall_mcp/,
    ],
  },
  {
    domain: "accounts",
    patterns: [
      /^backend\/asset_core\/src\/(?:application|domain|store)\/accounts\//,
      /^backend\/asset_core\/src\/infrastructure\/account_credentials/,
      /^backend\/cli\/src\/(?:args|commands|service|view_models|affordance)\/(?:account|provider)/,
      /^backend\/cli\/tests\/cli_tests\/(?:account_|provider_cli_tests)/,
      /^desktop\/src\/adapters\/tauri\/commands\/(?:accounts|providers)/,
      /^desktop\/src\/adapters\/engine\/registry\/accounts\.rs$/,
    ],
  },
  {
    domain: "agents",
    patterns: [
      /^backend\/asset_core\/src\/(?:application|domain)\/agents\//,
      /^backend\/asset_core\/src\/infrastructure\/agent_execution\//,
      /^backend\/agent_engine\//,
      /^backend\/agent_providers\//,
      /^desktop\/src\/adapters\/tauri\/commands\/agents\//,
      /^desktop\/src\/adapters\/engine\/registry\/agents\.rs$/,
    ],
  },
];

const RUST_SHARED_FALLBACK_PATTERNS = [
  /^backend\//,
  /^desktop\//,
  /^builtin-assets\/app-registry\.json$/,
  /^builtin-assets\/pricing\//,
  /^builtin-assets\/affordance\//,
  /^cli\/internal\/schema\/contract\.json$/,
];

const CRATE_DOMAIN_TEST_CLAUSES = {
  asset_core: {
    skills:
      "test(/(::|^)(catalog::|mounting|skill_|rehydrate|reconcile|doctor|mount_|target_catalog|scanner|builtin_skills)/)",
    conversations:
      "test(/(::|^)(conversations|conversation_|search|web_record|adapter)/)",
    memory: "test(/(::|^)(memory|adversarial_memory)/)",
    accounts: "test(/(::|^)(accounts|account_credentials)/)",
    agents: "test(/(::|^)(agents|agent_execution)/)",
  },
  cli: {
    skills:
      "test(/(::|^)(skill|source|profile|group_cli_tests|switch_mounts_cli_tests|mount_state|resolve)/)",
    conversations: "test(/(::|^)(conversation|adapter_)/)",
    memory: "test(/(::|^)(memory|adversarial_cli_m2|readonly_startup_cli_tests)/)",
    accounts: "test(/(::|^)(account|provider)/)",
    agents: "test(/(::|^)(agent)/)",
  },
  assetiweave: {
    skills: "test(/(::|^)(catalog|mounting|skill|git_source_pull)/)",
    conversations: "test(/(::|^)(conversation)/)",
    memory: "test(/(::|^)(memory)/)",
    accounts: "test(/(::|^)(account|provider)/)",
    agents: "test(/(::|^)(agent)/)",
  },
};

export function classifyRustDomain(rawPath) {
  const filePath = normalizeRepoPath(rawPath);
  if (!filePath) return null;

  for (const { domain, patterns } of RUST_DOMAIN_RULES) {
    if (patterns.some((pattern) => pattern.test(filePath))) {
      return domain;
    }
  }

  if (RUST_SHARED_FALLBACK_PATTERNS.some((pattern) => pattern.test(filePath))) {
    return "shared";
  }

  return null;
}

export function expandCoupledRustDomains(seedDomains) {
  const expanded = new Set();
  const queue = [...(seedDomains ?? [])];

  while (queue.length > 0) {
    const current = queue.shift();
    if (!current || expanded.has(current)) continue;
    expanded.add(current);
    for (const coupled of RUST_DOMAIN_COUPLING[current] ?? []) {
      if (!expanded.has(coupled)) {
        queue.push(coupled);
      }
    }
  }

  return RUST_DOMAINS.filter((domain) => expanded.has(domain));
}

export function buildRustNextestFilter(
  affectedCrates = [],
  coupledDomains = [],
  { domainFull = false } = {},
) {
  const baseFilter = "not binary(providers_live_verify)";
  if (
    domainFull ||
    !Array.isArray(coupledDomains) ||
    coupledDomains.length === 0 ||
    !Array.isArray(affectedCrates) ||
    affectedCrates.length === 0
  ) {
    return baseFilter;
  }

  const crateClauses = [];
  for (const crate of affectedCrates) {
    const domainMap = CRATE_DOMAIN_TEST_CLAUSES[crate];
    if (!domainMap) {
      crateClauses.push(`package(${crate})`);
      continue;
    }
    const domainClauses = coupledDomains
      .map((domain) => domainMap[domain])
      .filter(Boolean);
    if (domainClauses.length === 0) {
      crateClauses.push(`package(${crate})`);
    } else {
      crateClauses.push(`(package(${crate}) & (${domainClauses.join(" | ")}))`);
    }
  }

  return `${baseFilter} and (${crateClauses.join(" | ")})`;
}

export function expandReverseDependents(seedCrates) {
  const affected = new Set();
  const queue = [...seedCrates];

  while (queue.length > 0) {
    const current = queue.shift();
    if (!current || affected.has(current)) continue;
    affected.add(current);

    for (const [candidate, deps] of Object.entries(CRATE_DIRECT_DEPS)) {
      if (deps.includes(current) && !affected.has(candidate)) {
        queue.push(candidate);
      }
    }
  }

  return ALL_WORKSPACE_CRATES.filter((crate) => affected.has(crate));
}

function classifySinglePath(rawPath) {
  const filePath = normalizeRepoPath(rawPath);
  if (!filePath) return null;

  if (isFullTriggerPath(filePath)) {
    return { path: filePath, category: "full", rule: "shared-root-or-ci-config" };
  }

  if (DOCS_ONLY_FILES.has(filePath) || DOCS_ONLY_PREFIXES.some((p) => filePath.startsWith(p))) {
    return { path: filePath, category: "docs", rule: "docs-or-editor-config" };
  }

  if (filePath.startsWith("cli/") && !SURFACE_CONTRACT_FILES.has(filePath)) {
    return { path: filePath, category: "docs", rule: "archived-go-cli" };
  }

  if (filePath.startsWith("frontend/") || FRONTEND_CONFIG_FILES.has(filePath)) {
    return { path: filePath, category: "frontend", rule: "frontend-surface" };
  }

  if (filePath.startsWith("extensions/web-companion/")) {
    return { path: filePath, category: "web-companion", rule: "web-companion-extension" };
  }

  if (filePath === "assets/assetiweave/app-icon-display.png") {
    return {
      path: filePath,
      category: "crate",
      crates: ["assetiweave"],
      extraDomains: ["frontend"],
      rule: "embedded-app-icon-display",
    };
  }

  if (filePath.startsWith("assets/assetiweave/") || filePath === "scripts/app-icons.mjs" || filePath === "scripts/app-icons.test.mjs") {
    return { path: filePath, category: "frontend", rule: "app-icons-and-frontend" };
  }

  if (GUARD_ONLY_FILES.has(filePath) || filePath.startsWith(".github/workflows/")) {
    // ci.yml already caught by FULL_TRIGGER_FILES; other workflows only need static guards.
    return { path: filePath, category: "guards", rule: "guard-or-auxiliary-workflow" };
  }

  if (RUST_GUARD_FILES.has(filePath)) {
    return { path: filePath, category: "rust-guards", rule: "backend-boundary-guards" };
  }

  if (CLI_SCRIPT_FILES.has(filePath)) {
    return { path: filePath, category: "cli-packaging", rule: "cli-build-and-packaging" };
  }

  if (SURFACE_CONTRACT_FILES.has(filePath)) {
    return { path: filePath, category: "surface-contract", rule: "engine-cli-surface-contract" };
  }

  if (ADAPTER_TEST_SCRIPTS.has(filePath) || filePath.startsWith("scripts/fixtures/")) {
    return { path: filePath, category: "adapters", rule: "conversation-adapter-scripts" };
  }

  if (filePath === "builtin-assets/app-registry.json") {
    return {
      path: filePath,
      category: "crate",
      crates: ["asset_core"],
      extraDomains: ["frontend"],
      rule: "embedded-app-registry",
    };
  }

  if (filePath.startsWith("builtin-assets/targets/")) {
    return {
      path: filePath,
      category: "crate",
      crates: ["skills", "assetiweave"],
      rule: "embedded-target-catalog",
    };
  }

  if (filePath.startsWith("builtin-assets/skills/")) {
    return {
      path: filePath,
      category: "adapters",
      crates: ["asset_core", "skills"],
      rule: "embedded-asset-core-builtins",
    };
  }

  if (filePath === "builtin-assets/pricing/model_prices.json") {
    return {
      path: filePath,
      category: "adapters",
      crates: ["asset_core"],
      rule: "embedded-asset-core-builtins",
    };
  }

  if (filePath.startsWith("builtin-assets/affordance/")) {
    return {
      path: filePath,
      category: "crate",
      crates: ["cli"],
      rule: "embedded-cli-affordance",
    };
  }

  if (filePath.startsWith("builtin-assets/adapters/common/")) {
    const fileName = path.posix.basename(filePath);
    const embeddedByAssetCore = [
      "payload-policy.mjs",
      "reproject-runner.mjs",
      "shell-projector.cjs",
      "projector-adapter.cjs",
      "projector-manifest.json",
    ].includes(fileName);
    return {
      path: filePath,
      category: "adapters",
      crates: embeddedByAssetCore ? ["asset_core"] : [],
      rule: embeddedByAssetCore ? "embedded-adapter-common-runtime" : "adapter-common-script",
    };
  }

  if (isAdapterPackagePath(filePath)) {
    const fileName = path.posix.basename(filePath);
    const touchesCoreManifest =
      fileName === "conversation-adapter.json" || fileName === "conversation-adapter-package.json";
    return {
      path: filePath,
      category: "adapters",
      crates: touchesCoreManifest ? ["asset_core"] : [],
      rule: touchesCoreManifest ? "adapter-manifest-json" : "adapter-package-script",
    };
  }

  if (filePath.startsWith("builtin-assets/")) {
    return { path: filePath, category: "adapters", rule: "builtin-assets-catalog" };
  }

  for (const entry of CRATE_ROOTS) {
    if (filePath.startsWith(entry.prefix)) {
      return {
        path: filePath,
        category: "crate",
        crates: [entry.crate],
        rule: `crate:${entry.crate}`,
      };
    }
  }

  return { path: filePath, category: "unknown", rule: "fail-open-unknown-path" };
}

export function analyzeImpact(changedFiles = [], options = {}) {
  const { forceFull = false, event = "push" } = options;
  const normalizedEvent = normalizeEventName(event);
  const normalizedFiles = [...new Set(changedFiles.map(normalizeRepoPath).filter(Boolean))].sort();

  const state = {
    mode: "none",
    event: normalizedEvent,
    windows_sensitive: false,
    docs_only: false,
    is_full: false,
    run_guards: false,
    run_rust_guards: false,
    run_frontend: false,
    run_rust: false,
    run_rust_full_workspace: false,
    run_windows: false,
    run_cli_e2e: false,
    run_conversation_adapters: false,
    run_web_companion: false,
    rust_has_desktop: false,
    rust_has_cli: false,
    affected_crates: [],
    rust_domains: [],
    rust_coupled_domains: [],
    rust_domain_full: false,
    rust_nextest_filter: null,
    changed_files: normalizedFiles,
    reasons: [],
  };

  if (forceFull) {
    return applyFullImpact(state, [{ path: "<forced>", category: "full", rule: "forced-full" }]);
  }

  if (normalizedFiles.length === 0) {
    return state;
  }

  const seedCrates = new Set();
  const reasons = [];
  let hasNonDocs = false;

  for (const filePath of normalizedFiles) {
    const baseItem = classifySinglePath(filePath);
    if (!baseItem) continue;
    const windowsSensitivity = classifyWindowsSensitivity(filePath);
    const item = windowsSensitivity
      ? {
          ...baseItem,
          windowsSensitive: true,
          windowsRule: windowsSensitivity,
        }
      : baseItem;
    if (windowsSensitivity) {
      state.windows_sensitive = true;
    }
    reasons.push(item);

    if (item.category === "full" || item.category === "unknown") {
      return applyFullImpact(state, reasons);
    }

    if (item.category === "docs") {
      state.run_guards = true;
      continue;
    }

    hasNonDocs = true;
    state.run_guards = true;

    if (item.category === "frontend") {
      state.run_frontend = true;
    } else if (item.category === "web-companion") {
      state.run_web_companion = true;
      state.run_conversation_adapters = true;
    } else if (item.category === "rust-guards") {
      state.run_rust_guards = true;
    } else if (item.category === "cli-packaging") {
      state.run_cli_e2e = true;
      state.run_windows = true;
      seedCrates.add("cli");
    } else if (item.category === "surface-contract") {
      state.run_rust = true;
      state.run_cli_e2e = true;
      state.run_windows = true;
      seedCrates.add("cli");
      seedCrates.add("assetiweave");
    } else if (item.category === "adapters") {
      state.run_conversation_adapters = true;
      if (item.crates) {
        for (const crate of item.crates) seedCrates.add(crate);
      }
    } else if (item.category === "crate") {
      for (const crate of item.crates ?? []) seedCrates.add(crate);
      for (const extra of item.extraDomains ?? []) {
        if (extra === "frontend") state.run_frontend = true;
      }
    }
  }

  const affectedCrates = expandReverseDependents(seedCrates);
  state.affected_crates = affectedCrates;
  state.reasons = reasons;

  if (affectedCrates.length > 0) {
    state.run_rust = true;
    state.run_rust_guards = true;
    state.run_windows = true;
    state.rust_has_desktop = affectedCrates.includes("assetiweave");
    state.rust_has_cli = affectedCrates.includes("cli");
    if (state.rust_has_cli || state.rust_has_desktop) {
      state.run_cli_e2e = true;
    }
    if (affectedCrates.length === ALL_WORKSPACE_CRATES.length) {
      state.run_rust_full_workspace = true;
    }

    const seedDomains = new Set();
    let hasSharedOrUnmappedRustFile = false;
    for (const item of reasons) {
      const contributesRust =
        (Array.isArray(item.crates) && item.crates.length > 0) ||
        item.category === "crate" ||
        item.category === "surface-contract" ||
        item.category === "cli-packaging";
      if (!contributesRust) continue;
      const domain = classifyRustDomain(item.path);
      if (!domain || domain === "shared") {
        hasSharedOrUnmappedRustFile = true;
      } else {
        seedDomains.add(domain);
      }
    }

    if (state.is_full || state.run_rust_full_workspace || hasSharedOrUnmappedRustFile) {
      state.rust_domain_full = true;
      state.rust_domains =
        seedDomains.size > 0
          ? [...RUST_DOMAINS.filter((domain) => seedDomains.has(domain)), "shared"]
          : ["shared"];
      state.rust_coupled_domains = [];
      state.rust_nextest_filter = "not binary(providers_live_verify)";
    } else {
      const canonicalDomains = RUST_DOMAINS.filter((domain) => seedDomains.has(domain));
      const coupledDomains = expandCoupledRustDomains(canonicalDomains);
      state.rust_domain_full = false;
      state.rust_domains = canonicalDomains;
      state.rust_coupled_domains = coupledDomains;
      state.rust_nextest_filter = buildRustNextestFilter(affectedCrates, coupledDomains, {
        domainFull: false,
      });
    }
  }

  if (state.windows_sensitive) {
    state.run_windows = true;
  }
  if (normalizedEvent === "pull_request") {
    // PR 阶段仅跨平台敏感路径/适配器脚本触发 Windows 快轨；普通后端改动收敛至主干合入后验证。
    state.run_windows = state.windows_sensitive;
  }

  if (!hasNonDocs) {
    state.mode = "docs-only";
    state.docs_only = true;
  } else {
    state.mode = "scoped";
  }

  return state;
}

function applyFullImpact(state, reasons) {
  return {
    ...state,
    mode: "full",
    docs_only: false,
    is_full: true,
    run_guards: true,
    run_rust_guards: true,
    run_frontend: true,
    run_rust: true,
    run_rust_full_workspace: true,
    run_windows: true,
    run_cli_e2e: true,
    run_conversation_adapters: true,
    run_web_companion: true,
    rust_has_desktop: true,
    rust_has_cli: true,
    affected_crates: [...ALL_WORKSPACE_CRATES],
    rust_domains: ["shared"],
    rust_coupled_domains: [],
    rust_domain_full: true,
    rust_nextest_filter: "not binary(providers_live_verify)",
    reasons,
  };
}

function gitLines(cwd, args) {
  const output = execFileSync("git", ["-c", "core.quotePath=false", ...args], {
    cwd,
    encoding: "utf8",
    stdio: ["ignore", "pipe", "pipe"],
  });
  return output
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter(Boolean);
}

function refExists(cwd, ref) {
  try {
    execFileSync("git", ["rev-parse", "--verify", "--quiet", `${ref}^{commit}`], {
      cwd,
      stdio: ["ignore", "ignore", "ignore"],
    });
    return true;
  } catch {
    return false;
  }
}

export function resolveDefaultBaseRef(cwd) {
  for (const candidate of ["origin/main", "main", "HEAD"]) {
    if (refExists(cwd, candidate)) return candidate;
  }
  return null;
}

export function collectGitChangedFiles({ cwd = process.cwd(), base, head } = {}) {
  const zeroSha = /^0+$/;
  if (head) {
    if (!base || zeroSha.test(base) || !refExists(cwd, base) || !refExists(cwd, head)) {
      return null;
    }
    return [...new Set(gitLines(cwd, ["diff", "--name-only", `${base}...${head}`]))].sort();
  }

  const effectiveBase = base ?? resolveDefaultBaseRef(cwd);
  if (!effectiveBase || !refExists(cwd, effectiveBase)) {
    return null;
  }

  const committed = refExists(cwd, "HEAD")
    ? gitLines(cwd, ["diff", "--name-only", `${effectiveBase}...HEAD`])
    : [];
  const workingTree = refExists(cwd, "HEAD")
    ? gitLines(cwd, ["diff", "--name-only", "HEAD"])
    : gitLines(cwd, ["diff", "--name-only"]);
  const untracked = gitLines(cwd, ["ls-files", "--others", "--exclude-standard"]);

  return [...new Set([...committed, ...workingTree, ...untracked])].sort();
}

export function resolveImpactFromGit({ cwd = process.cwd(), base, head, event = "push" } = {}) {
  try {
    const files = collectGitChangedFiles({ cwd, base, head });
    if (files === null) {
      return analyzeImpact([], { forceFull: true, event });
    }
    return analyzeImpact(files, { event });
  } catch {
    return analyzeImpact([], { forceFull: true, event });
  }
}

export function formatGithubOutputs(impact) {
  const entries = [
    ["mode", impact.mode],
    ["docs_only", String(Boolean(impact.docs_only))],
    ["is_full", String(Boolean(impact.is_full))],
    ["run_guards", String(Boolean(impact.run_guards))],
    ["run_rust_guards", String(Boolean(impact.run_rust_guards))],
    ["run_frontend", String(Boolean(impact.run_frontend))],
    ["run_rust", String(Boolean(impact.run_rust))],
    ["run_rust_full_workspace", String(Boolean(impact.run_rust_full_workspace))],
    ["run_windows", String(Boolean(impact.run_windows))],
    ["run_cli_e2e", String(Boolean(impact.run_cli_e2e))],
    ["run_conversation_adapters", String(Boolean(impact.run_conversation_adapters))],
    ["run_web_companion", String(Boolean(impact.run_web_companion))],
    ["rust_has_desktop", String(Boolean(impact.rust_has_desktop))],
    ["rust_has_cli", String(Boolean(impact.rust_has_cli))],
    ["affected_crates", JSON.stringify(impact.affected_crates ?? [])],
    ["changed_files", JSON.stringify(impact.changed_files ?? [])],
  ];
  return `${entries.map(([k, v]) => `${k}=${v}`).join("\n")}\n`;
}

function parseCliArgs(argv) {
  const parsed = {
    cwd: process.cwd(),
    base: undefined,
    head: undefined,
    event: "push",
    files: undefined,
    format: "json",
    githubOutput: undefined,
  };

  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === "--") continue;
    if (arg === "--cwd" && argv[i + 1]) {
      parsed.cwd = path.resolve(argv[++i]);
    } else if (arg === "--base" && argv[i + 1]) {
      parsed.base = argv[++i];
    } else if (arg === "--head" && argv[i + 1]) {
      parsed.head = argv[++i];
    } else if (arg === "--event" && argv[i + 1]) {
      parsed.event = argv[++i];
    } else if (arg === "--files" && argv[i + 1]) {
      const raw = argv[++i];
      parsed.files = raw ? raw.split(",").map((s) => s.trim()).filter(Boolean) : [];
    } else if (arg === "--format" && argv[i + 1]) {
      parsed.format = argv[++i];
    } else if (arg === "--github-output" && argv[i + 1]) {
      parsed.githubOutput = argv[++i];
    } else if (arg === "-h" || arg === "--help") {
      parsed.help = true;
    } else {
      throw new Error(`Unknown argument: ${arg}`);
    }
  }
  return parsed;
}

function main() {
  const args = parseCliArgs(process.argv.slice(2));
  if (args.help) {
    console.log(
      "Usage: node scripts/change-impact.mjs [--cwd <dir>] [--base <ref>] [--head <ref>] [--event push|pull_request] [--files <a,b>] [--format json|github|text] [--github-output <path>]",
    );
    return;
  }

  const impact =
    args.files !== undefined
      ? analyzeImpact(args.files, { event: args.event })
      : resolveImpactFromGit({
          cwd: args.cwd,
          base: args.base,
          head: args.head,
          event: args.event,
        });

  if (args.githubOutput) {
    fs.mkdirSync(path.dirname(path.resolve(args.githubOutput)), { recursive: true });
    fs.appendFileSync(args.githubOutput, formatGithubOutputs(impact), "utf8");
  }

  if (args.format === "github") {
    process.stdout.write(formatGithubOutputs(impact));
  } else if (args.format === "text") {
    const domainPart = impact.run_rust
      ? ` domains=[${(impact.rust_domain_full ? ["shared"] : impact.rust_coupled_domains).join(",")}]`
      : "";
    console.log(
      `mode=${impact.mode} files=${impact.changed_files.length} crates=[${impact.affected_crates.join(",")}]${domainPart}`,
    );
  } else {
    console.log(JSON.stringify(impact, null, 2));
  }
}

const isDirectExecution =
  process.argv[1] && fileURLToPath(import.meta.url) === path.resolve(process.argv[1]);

if (isDirectExecution) {
  try {
    main();
  } catch (error) {
    console.error(error.message);
    process.exit(1);
  }
}
