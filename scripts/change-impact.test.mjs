#!/usr/bin/env node

import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import {
  ALL_WORKSPACE_CRATES,
  GITHUB_OUTPUT_KEYS,
  RUST_DOMAINS,
  analyzeImpact,
  buildRustNextestFilter,
  classifyRustDomain,
  classifyWindowsSensitivity,
  clearWorkspaceGraphCache,
  collectGitChangedFiles,
  expandCoupledRustDomains,
  formatGithubOutputs,
  loadWorkspaceGraph,
  resolveImpactFromGit,
} from "./change-impact.mjs";

function withTempGitRepo(fn) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "aiw-change-impact-"));
  const runGit = (...args) =>
    execFileSync("git", args, { cwd: dir, encoding: "utf8", stdio: ["ignore", "pipe", "pipe"] });

  try {
    runGit("init", "-b", "main");
    runGit("config", "user.name", "Test");
    runGit("config", "user.email", "test@example.com");
    fs.writeFileSync(path.join(dir, "README.md"), "# Init\n", "utf8");
    runGit("add", "README.md");
    runGit("commit", "-m", "init");
    fn(dir, runGit);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
}

test("pure docs changes route to docs-only with lightweight guards and zero compile/test", () => {
  const impact = analyzeImpact([
    "README.md",
    "docs/user-guides/getting-started.md",
    "agent-docs/adr/0027-single-machine-cockpit-de-tenantization.md",
    "agent-docs/audits/2026-12-29-rust-logic-defect-audit.md",
    "prototypes/task-center-rewrite/01-task-center-lanes.html",
    "AGENTS.md",
  ]);

  assert.equal(impact.mode, "docs-only");
  assert.equal(impact.docs_only, true);
  assert.equal(impact.is_full, false);
  assert.equal(impact.run_guards, true);
  assert.equal(impact.run_frontend, false);
  assert.equal(impact.run_rust, false);
  assert.equal(impact.run_windows, false);
  assert.equal(impact.run_cli_e2e, false);
  assert.equal(impact.run_conversation_adapters, false);
  assert.equal(impact.run_web_companion, false);
  assert.deepEqual(impact.affected_crates, []);
});

test("pure frontend changes run frontend + guards and skip Rust and Windows", () => {
  const impact = analyzeImpact([
    "frontend/src/components/common/PillTabs.tsx",
    "frontend/src/index.css",
  ]);

  assert.equal(impact.mode, "scoped");
  assert.equal(impact.docs_only, false);
  assert.equal(impact.is_full, false);
  assert.equal(impact.run_frontend, true);
  assert.equal(impact.run_guards, true);
  assert.equal(impact.run_rust, false);
  assert.equal(impact.run_windows, false);
  assert.equal(impact.run_cli_e2e, false);
  assert.equal(impact.run_conversation_adapters, false);
  assert.deepEqual(impact.affected_crates, []);
});

test("bottom-layer contract crate changes propagate transitively to all upstream crates", () => {
  const impact = analyzeImpact(["backend/agent_contracts/src/adapter.rs"]);

  assert.equal(impact.mode, "scoped");
  assert.equal(impact.is_full, false);
  assert.equal(impact.run_rust, true);
  assert.equal(impact.run_windows, true);
  assert.equal(impact.run_cli_e2e, true);
  assert.equal(impact.run_frontend, false);
  assert.equal(impact.rust_has_desktop, true);
  assert.equal(impact.rust_has_cli, true);
  assert.deepEqual(impact.affected_crates, [
    "agent_contracts",
    "agent_engine",
    "agent_providers",
    "asset_core",
    "brand_icons",
    "skills",
    "accounts",
    "conversations",
    "conversation_search",
    "memory",
    "web_bridge",
    "ai_orchestration",
    "asset_service",
    "cli",
    "assetiweave",
  ]);
});

test("ALL_WORKSPACE_CRATES excludes workspace-hack so full-workspace Rust scope triggers accurately", () => {
  assert.ok(!ALL_WORKSPACE_CRATES.includes("workspace-hack"));
  assert.ok(!ALL_WORKSPACE_CRATES.includes("arch_guard"));
  const impact = analyzeImpact([
    "backend/agent_contracts/src/lib.rs",
    "backend/plugin_manager/src/lib.rs",
  ]);
  assert.equal(impact.run_rust, true);
  assert.equal(impact.run_rust_full_workspace, true);
  assert.deepEqual(impact.affected_crates, ALL_WORKSPACE_CRATES);
});

test("tools/arch_guard changes scope to arch_guard without polluting product crate list", () => {
  const impact = analyzeImpact(["tools/arch_guard/src/rules/pure_mod_rs.rs"]);
  assert.equal(impact.run_rust, true);
  assert.equal(impact.run_rust_guards, true);
  assert.equal(impact.run_rust_full_workspace, false);
  assert.deepEqual(impact.affected_crates, ["arch_guard"]);
});

test("single business crate change scopes to its crate and direct/transitive dependents", () => {
  const cliOnly = analyzeImpact(["backend/cli/src/commands/system.rs"]);
  assert.equal(cliOnly.run_rust, true);
  assert.equal(cliOnly.run_cli_e2e, true);
  assert.equal(cliOnly.run_windows, true);
  assert.equal(cliOnly.rust_has_cli, true);
  assert.equal(cliOnly.rust_has_desktop, false);
  assert.deepEqual(cliOnly.affected_crates, ["cli"]);

  const assetCoreOnly = analyzeImpact(["backend/asset_core/src/runtime/app_registry.rs"]);
  assert.equal(assetCoreOnly.run_rust, true);
  assert.equal(assetCoreOnly.run_frontend, false);
  assert.deepEqual(assetCoreOnly.affected_crates, ["asset_core", "brand_icons", "skills", "accounts", "conversations", "conversation_search", "memory", "web_bridge", "ai_orchestration", "asset_service", "cli", "assetiweave"]);
});

test("conversation adapter script changes trigger adapter suite, guards, and Windows without full Rust", () => {
  const adapterScript = analyzeImpact(["builtin-assets/adapters/codex/src/adapter.mjs"]);
  assert.equal(adapterScript.mode, "scoped");
  assert.equal(adapterScript.run_conversation_adapters, true);
  assert.equal(adapterScript.run_guards, true);
  assert.equal(adapterScript.run_rust, false);
  assert.equal(adapterScript.run_windows, true);
  assert.equal(adapterScript.run_frontend, false);

  // cleaning/ is compile-time bundled in conversations via build.rs, so conversations chain is affected
  const cleaningScript = analyzeImpact(["builtin-assets/adapters/cleaning/pipeline.mjs"]);
  assert.equal(cleaningScript.run_conversation_adapters, true);
  assert.equal(cleaningScript.run_rust, true);
  assert.deepEqual(cleaningScript.affected_crates, ["conversations", "conversation_search", "memory", "web_bridge", "ai_orchestration", "asset_service", "cli", "assetiweave"]);
});

test("pure frontend and docs changes on pull_request skip the Windows fast track", () => {
  const frontend = analyzeImpact(["frontend/src/components/common/PillTabs.tsx"], {
    event: "pull_request",
  });
  assert.equal(frontend.mode, "scoped");
  assert.equal(frontend.run_frontend, true);
  assert.equal(frontend.run_rust, false);
  assert.equal(frontend.run_windows, false);

  const docs = analyzeImpact(
    ["README.md", "docs/user-guides/getting-started.md", "agent-docs/adr/0027-single-machine-cockpit-de-tenantization.md"],
    { event: "pull_request" },
  );
  assert.equal(docs.mode, "docs-only");
  assert.equal(docs.docs_only, true);
  assert.equal(docs.run_guards, true);
  assert.equal(docs.run_windows, false);
});

test("ordinary backend changes defer Windows verification from pull_request to push", () => {
  const files = ["backend/agent_providers/src/service.rs"];
  const pr = analyzeImpact(files, { event: "pull_request" });
  assert.equal(pr.mode, "scoped");
  assert.equal(pr.run_rust, true);
  assert.equal(pr.run_cli_e2e, true);
  assert.equal(pr.run_windows, false);
  assert.ok(pr.affected_crates.includes("agent_providers"));

  const push = analyzeImpact(files, { event: "push" });
  assert.equal(push.run_rust, true);
  assert.equal(push.run_windows, true);
  assert.deepEqual(push.affected_crates, pr.affected_crates);
});

test("classifyWindowsSensitivity resolves rule names from the shared rule table", () => {
  const cases = [
    ["frontend/src/services/windowChrome.ts", "frontend-native-window-chrome"],
    ["desktop/src/adapters/platform.rs", "desktop-platform-glue"],
    ["backend/asset_core/src/db/path_codec.rs", "mount-deployment-implementation"],
    ["desktop/tauri.windows.conf.json", "desktop-native-window-config"],
    ["desktop/src/main.rs", "desktop-main-entry"],
    [".config/nextest.toml", "workspace-build-toolchain-config"],
    ["workspace-hack/Cargo.toml", "workspace-build-toolchain-config"],
    ["builtin-assets/adapters/codex/src/adapter.mjs", "conversation-adapter-or-helper-script"],
    ["scripts/codex-t3code-host.test.mjs", "conversation-adapter-or-helper-script"],
    ["README.md", null],
  ];
  for (const [file, rule] of cases) {
    assert.equal(classifyWindowsSensitivity(file), rule, `${file} must classify as ${rule}`);
  }
});

test("cross-platform sensitive paths trigger the Windows fast track on pull_request", () => {
  const sensitiveFiles = [
    ["desktop/src/adapters/platform.rs", "desktop platform glue"],
    ["desktop/src/adapters/cli_tools.rs", "desktop CLI tool glue"],
    ["desktop/src/adapters/mod.rs", "desktop adapter module glue"],
    ["desktop/src/adapters/prompt_clipboard.rs", "desktop clipboard glue"],
    ["desktop/src/state_invalidation/host.rs", "desktop host glue"],
    ["backend/skills/src/mounting/mount_symlinks.rs", "mount implementation"],
    ["backend/skills/src/mounting/read_models.rs", "mount domain"],
    ["backend/skills/src/mounting/mount_repo.rs", "mount repository"],
    ["backend/asset_core/src/host/host_filesystem.rs", "host filesystem"],
    ["backend/asset_core/src/host/host_paths.rs", "host paths"],
    ["backend/asset_core/src/host/path_utils.rs", "path utils"],
    ["backend/asset_core/src/host/filesystem.rs", "filesystem infrastructure"],
    ["backend/asset_core/src/db/path_codec.rs", "stored path codec"],
    ["backend/asset_core/src/db/path_convergence.rs", "stored path convergence"],
    ["desktop/src/main.rs", "desktop main entry"],
    ["desktop/src/bin/assetiweave-engine.rs", "desktop binary entry"],
    ["desktop/tauri.conf.json", "desktop native window config"],
    ["desktop/tauri.windows.conf.json", "Windows window config"],
    ["desktop/capabilities/default.json", "desktop capability config"],
    ["desktop/windows/nsis/installer-hooks.nsh", "Windows NSIS installer hooks"],
    ["scripts/install-aiwc.ps1", "Windows standalone CLI installer"],
    ["scripts/install-aiwc.sh", "Unix standalone CLI installer"],
    ["scripts/cli-manifest.mjs", "standalone CLI manifest generator"],
    ["backend/cli/src/service/self_update.rs", "CLI self-update cross-platform replace"],
    ["frontend/src/layouts/app/WindowTitleBar.tsx", "frontend window titlebar"],
    ["frontend/src/components/ui/NativeTitleBridge.tsx", "frontend native title bridge"],
    ["frontend/src/services/windowChrome.ts", "frontend window chrome"],
    ["builtin-assets/adapters/codex/src/adapter.mjs", "adapter package script"],
    ["builtin-assets/adapters/common/payload-policy.mjs", "adapter common script"],
    ["scripts/conversation-adapter-packages.mjs", "adapter package tool"],
    ["scripts/codex-conversation-adapter.test.mjs", "adapter test script"],
    ["scripts/codex-t3code-host.test.mjs", "t3code host test script"],
  ];

  for (const [file, label] of sensitiveFiles) {
    const impact = analyzeImpact([file], { event: "pull_request" });
    assert.equal(impact.run_windows, true, `${label} (${file}) must trigger Windows on pull_request`);
  }

  for (const file of [
    "Cargo.toml",
    "Cargo.lock",
    "rust-toolchain.toml",
    ".config/hakari.toml",
    "workspace-hack/Cargo.toml",
  ]) {
    const impact = analyzeImpact([file], { event: "pull_request" });
    assert.equal(impact.mode, "full", `${file} must fail-open to full impact`);
    assert.equal(impact.is_full, true);
    assert.equal(impact.run_windows, true, `${file} must trigger Windows on pull_request`);
  }
});

test("sensitive path fast track preserves existing Rust and adapter flags on pull_request", () => {
  const desktopGlue = analyzeImpact(["desktop/src/adapters/platform.rs"], {
    event: "pull_request",
  });
  assert.equal(desktopGlue.run_rust, true);
  assert.equal(desktopGlue.rust_has_desktop, true);
  assert.deepEqual(desktopGlue.affected_crates, ["assetiweave"]);

  const mount = analyzeImpact(["backend/skills/src/mounting/mount_symlinks.rs"], {
    event: "pull_request",
  });
  assert.equal(mount.run_rust, true);
  assert.deepEqual(mount.affected_crates, ["skills", "ai_orchestration", "asset_service", "cli", "assetiweave"]);

  const adapter = analyzeImpact(["builtin-assets/adapters/codex/src/adapter.mjs"], {
    event: "pull_request",
  });
  assert.equal(adapter.run_conversation_adapters, true);
  assert.equal(adapter.run_guards, true);
  assert.equal(adapter.run_rust, false);

  const adapterScript = analyzeImpact(["scripts/conversation-adapter-packages.test.mjs"], {
    event: "pull_request",
  });
  assert.equal(adapterScript.run_conversation_adapters, true);
  assert.equal(adapterScript.run_windows, true);
  assert.equal(adapterScript.run_rust, false);

  const titlebar = analyzeImpact(["frontend/src/layouts/app/WindowTitleBar.tsx"], {
    event: "pull_request",
  });
  assert.equal(titlebar.run_frontend, true);
  assert.equal(titlebar.run_rust, false);
  assert.equal(titlebar.run_windows, true);
});

test("change-impact CLI honors --event pull_request and push for text/json outputs", () => {
  const script = path.resolve(import.meta.dirname, "change-impact.mjs");
  const runCli = (args) =>
    JSON.parse(
      execFileSync(process.execPath, [script, ...args], {
        encoding: "utf8",
      }),
    );

  const backendPr = runCli([
    "--files",
    "backend/agent_providers/src/service.rs",
    "--event",
    "pull_request",
  ]);
  assert.equal(backendPr.run_rust, true);
  assert.equal(backendPr.run_windows, false);

  const backendPush = runCli([
    "--files",
    "backend/agent_providers/src/service.rs",
    "--event",
    "push",
  ]);
  assert.equal(backendPush.run_windows, true);

  const frontendPush = runCli(["--files", "frontend/src/App.tsx", "--event", "push"]);
  assert.equal(frontendPush.run_frontend, true);
  assert.equal(frontendPush.run_windows, false);

  const sensitivePr = runCli([
    "--files",
    "desktop/src/main.rs",
    "--event",
    "pull_request",
  ]);
  assert.equal(sensitivePr.run_windows, true);

  const adapterPr = runCli([
    "--files",
    "builtin-assets/adapters/codex/src/adapter.mjs",
    "--event",
    "pull_request",
  ]);
  assert.equal(adapterPr.run_conversation_adapters, true);
  assert.equal(adapterPr.run_windows, true);

  const tmpOut = path.join(os.tmpdir(), `aiw-gh-event-out-${process.pid}-${Date.now()}.txt`);
  try {
    execFileSync(
      process.execPath,
      [
        script,
        "--files",
        "backend/agent_providers/src/service.rs",
        "--event",
        "pull_request",
        "--github-output",
        tmpOut,
        "--format",
        "text",
      ],
      { encoding: "utf8" },
    );
    const written = fs.readFileSync(tmpOut, "utf8");
    assert.match(written, /^run_rust=true$/m);
    assert.match(written, /^run_windows=false$/m);

    const pushOut = `${tmpOut}.push`;
    execFileSync(
      process.execPath,
      [
        script,
        "--files",
        "backend/agent_providers/src/service.rs",
        "--event",
        "push",
        "--github-output",
        pushOut,
        "--format",
        "text",
      ],
      { encoding: "utf8" },
    );
    assert.match(fs.readFileSync(pushOut, "utf8"), /^run_windows=true$/m);
    fs.rmSync(pushOut, { force: true });
  } finally {
    fs.rmSync(tmpOut, { force: true });
  }
});

test("rust guard script changes trigger rust guards without full workspace cargo compilation", () => {
  const impact = analyzeImpact(["scripts/check-backend-line-limits.mjs"]);
  assert.equal(impact.mode, "scoped");
  assert.equal(impact.is_full, false);
  assert.equal(impact.run_rust_guards, true);
  assert.equal(impact.run_rust, false);
  assert.equal(impact.run_windows, false);
  assert.deepEqual(impact.affected_crates, []);
});

test("unknown or shared root paths strictly fail-open to full verification", () => {
  const unknown = analyzeImpact(["some-new-top-level-dir/file.txt"]);
  assert.equal(unknown.mode, "full");
  assert.equal(unknown.is_full, true);
  assert.equal(unknown.run_frontend, true);
  assert.equal(unknown.run_rust, true);
  assert.equal(unknown.run_rust_full_workspace, true);
  assert.equal(unknown.run_windows, true);
  assert.equal(unknown.run_cli_e2e, true);
  assert.equal(unknown.run_conversation_adapters, true);
  assert.equal(unknown.run_web_companion, true);
  assert.equal(unknown.run_guards, true);
  assert.deepEqual(unknown.affected_crates, ALL_WORKSPACE_CRATES);

  const lockfile = analyzeImpact(["Cargo.lock"]);
  assert.equal(lockfile.mode, "full");
  assert.equal(lockfile.is_full, true);
});

test("local git diff collects committed, staged, unstaged, and untracked files relative to base", () => {
  withTempGitRepo((dir, runGit) => {
    runGit("checkout", "-b", "feat/test");
    fs.mkdirSync(path.join(dir, "frontend/src"), { recursive: true });
    fs.writeFileSync(path.join(dir, "frontend/src/a.ts"), "export const a = 1;\n");
    runGit("add", "frontend/src/a.ts");
    runGit("commit", "-m", "committed change");

    // staged change
    fs.writeFileSync(path.join(dir, "frontend/src/b.ts"), "export const b = 2;\n");
    runGit("add", "frontend/src/b.ts");

    // unstaged change to committed file
    fs.writeFileSync(path.join(dir, "frontend/src/a.ts"), "export const a = 2;\n");

    // untracked file
    fs.mkdirSync(path.join(dir, "docs"), { recursive: true });
    fs.writeFileSync(path.join(dir, "docs/note.md"), "# Note\n");

    const files = collectGitChangedFiles({ cwd: dir, base: "main" });
    assert.deepEqual(files.sort(), [
      "docs/note.md",
      "frontend/src/a.ts",
      "frontend/src/b.ts",
    ]);

    const impact = resolveImpactFromGit({ cwd: dir, base: "main" });
    assert.equal(impact.mode, "scoped");
    assert.equal(impact.run_frontend, true);
    assert.equal(impact.run_rust, false);
  });
});

test("formatGithubOutputs and CLI --github-output emit complete key=value pairs and JSON lists", () => {
  const impact = analyzeImpact(["backend/agent_providers/src/service.rs"]);
  const text = formatGithubOutputs(impact);
  const lines = Object.fromEntries(
    text
      .trim()
      .split("\n")
      .map((line) => {
        const idx = line.indexOf("=");
        return [line.slice(0, idx), line.slice(idx + 1)];
      }),
  );

  for (const key of GITHUB_OUTPUT_KEYS) {
    assert.ok(Object.hasOwn(lines, key), `missing GitHub output key: ${key}`);
  }
  assert.equal(lines.mode, "scoped");
  assert.equal(lines.run_rust, "true");
  assert.equal(lines.run_frontend, "false");
  assert.deepEqual(JSON.parse(lines.affected_crates), [
    "agent_providers",
    "asset_service",
    "cli",
    "assetiweave",
  ]);

  const tmpOut = path.join(os.tmpdir(), `aiw-gh-out-${process.pid}-${Date.now()}.txt`);
  try {
    execFileSync(
      process.execPath,
      [
        path.resolve(import.meta.dirname, "change-impact.mjs"),
        "--files",
        "frontend/src/App.tsx",
        "--github-output",
        tmpOut,
      ],
      { encoding: "utf8" },
    );
    const written = fs.readFileSync(tmpOut, "utf8");
    assert.match(written, /^run_frontend=true$/m);
    assert.match(written, /^run_rust=false$/m);
    assert.match(written, /^run_windows=false$/m);
  } finally {
    fs.rmSync(tmpOut, { force: true });
  }
});

test("cross-domain embedded builtin-assets and app-icon-display propagate to asset_core and desktop", () => {
  const targetCatalog = analyzeImpact(["builtin-assets/targets/codex.json"]);
  assert.equal(targetCatalog.run_rust, true);
  assert.deepEqual(targetCatalog.affected_crates, ["skills", "ai_orchestration", "asset_service", "cli", "assetiweave"]);

  const builtinSkill = analyzeImpact(["builtin-assets/skills/foo/SKILL.md"]);
  assert.equal(builtinSkill.run_conversation_adapters, true);
  assert.equal(builtinSkill.run_rust, true);
  assert.deepEqual(builtinSkill.affected_crates, ["skills", "ai_orchestration", "asset_service", "cli", "assetiweave"]);

  const pricing = analyzeImpact(["builtin-assets/pricing/model_prices.json"]);
  assert.equal(pricing.run_conversation_adapters, true);
  assert.equal(pricing.run_rust, true);
  assert.deepEqual(pricing.affected_crates, ["conversations", "conversation_search", "memory", "web_bridge", "ai_orchestration", "asset_service", "cli", "assetiweave"]);

  const appIconDisplay = analyzeImpact(["assets/assetiweave/app-icon-display.png"]);
  assert.equal(appIconDisplay.run_frontend, true);
  assert.equal(appIconDisplay.run_rust, true);
  assert.deepEqual(appIconDisplay.affected_crates, ["assetiweave"]);

  const ciConsistencyTest = analyzeImpact(["scripts/ci-workflow-consistency.test.mjs"]);
  assert.equal(ciConsistencyTest.mode, "scoped");
  assert.equal(ciConsistencyTest.is_full, false);
  assert.equal(ciConsistencyTest.run_guards, true);
  assert.equal(ciConsistencyTest.run_rust, false);
});

test("Rust domain classification, coupling expansion, and nextest filter building stay accurate and fail-open", () => {
  assert.deepEqual(RUST_DOMAINS, ["skills", "conversations", "memory", "accounts", "agents"]);

  assert.equal(classifyRustDomain("backend/skills/src/mounting/reconcile.rs"), "skills");
  assert.equal(classifyRustDomain("backend/skills/src/catalog/rehydrate.rs"), "skills");
  assert.equal(classifyRustDomain("backend/skills/src/target_catalog.rs"), "skills");
  assert.equal(classifyRustDomain("builtin-assets/targets/workbuddy.json"), "skills");
  assert.equal(classifyRustDomain("builtin-assets/skills/assetiweave-memory/SKILL.md"), "skills");
  assert.equal(classifyRustDomain("backend/cli/src/commands/skill.rs"), "skills");
  assert.equal(classifyRustDomain("desktop/src/adapters/tauri/commands/mounting/mounts.rs"), "skills");

  assert.equal(
    classifyRustDomain("backend/conversations/src/sync/conversation_storage.rs"),
    "conversations",
  );
  assert.equal(classifyRustDomain("backend/conversation_search/src/engine/engine.rs"), "conversations");
  assert.equal(classifyRustDomain("builtin-assets/adapters/common/payload-policy.mjs"), "conversations");
  assert.equal(classifyRustDomain("backend/memory/src/service.rs"), "memory");
  assert.equal(classifyRustDomain("backend/accounts/src/service.rs"), "accounts");
  assert.equal(classifyRustDomain("backend/agent_engine/src/lib.rs"), "agents");
  assert.equal(classifyRustDomain("backend/ai_orchestration/src/service.rs"), "agents");
  assert.equal(classifyRustDomain("backend/asset_core/src/db/database.rs"), "shared");
  assert.equal(classifyRustDomain("backend/asset_core/src/runtime/kernel_runtime.rs"), "shared");
  assert.equal(classifyRustDomain("builtin-assets/pricing/model_prices.json"), "shared");
  assert.equal(classifyRustDomain("frontend/src/App.tsx"), null);

  assert.deepEqual(expandCoupledRustDomains(["skills"]), ["skills"]);
  assert.deepEqual(expandCoupledRustDomains(["conversations"]), ["conversations", "memory"]);
  assert.deepEqual(expandCoupledRustDomains(["accounts"]), ["memory", "accounts", "agents"]);
  assert.deepEqual(expandCoupledRustDomains(["memory"]), ["memory"]);
  assert.deepEqual(expandCoupledRustDomains(["agents"]), ["memory", "agents"]);

  const convImpact = analyzeImpact([
    "backend/conversations/src/sync/conversation_storage.rs",
  ]);
  assert.equal(convImpact.rust_domain_full, false);
  assert.deepEqual(convImpact.rust_domains, ["conversations"]);
  assert.deepEqual(convImpact.rust_coupled_domains, ["conversations", "memory"]);
  assert.match(convImpact.rust_nextest_filter ?? "", /^not binary\(providers_live_verify\) and \(/);
  assert.match(convImpact.rust_nextest_filter ?? "", /package\(conversations\)/);
  assert.match(convImpact.rust_nextest_filter ?? "", /conversations/);
  assert.match(convImpact.rust_nextest_filter ?? "", /memory/);
  assert.doesNotMatch(convImpact.rust_nextest_filter ?? "", /mounting|rehydrate/);

  const skillsImpact = analyzeImpact(["backend/skills/src/mounting/reconcile.rs"]);
  assert.equal(skillsImpact.rust_domain_full, false);
  assert.deepEqual(skillsImpact.rust_domains, ["skills"]);
  assert.deepEqual(skillsImpact.rust_coupled_domains, ["skills"]);
  assert.match(skillsImpact.rust_nextest_filter ?? "", /rehydrate|mounting/);
  assert.doesNotMatch(skillsImpact.rust_nextest_filter ?? "", /test\([^)]*(conversations|memory)/);

  const accountsImpact = analyzeImpact(["backend/accounts/src/service.rs"]);
  assert.equal(accountsImpact.rust_domain_full, false);
  assert.deepEqual(accountsImpact.rust_domains, ["accounts"]);
  assert.deepEqual(accountsImpact.rust_coupled_domains, ["memory", "accounts", "agents"]);

  const aiOrchImpact = analyzeImpact(["backend/ai_orchestration/src/service.rs"]);
  assert.equal(aiOrchImpact.rust_domain_full, false);
  assert.deepEqual(aiOrchImpact.rust_domains, ["agents"]);
  assert.deepEqual(aiOrchImpact.rust_coupled_domains, ["memory", "agents"]);
  assert.match(aiOrchImpact.rust_nextest_filter ?? "", /ai\|policy_gate\|startup/);

  const existingCheckGuard = analyzeImpact(["scripts/check-no-async-blocking-fs.mjs"]);
  assert.equal(existingCheckGuard.is_full, false);
  assert.equal(existingCheckGuard.run_guards, true);
  assert.equal(existingCheckGuard.run_rust, false);

  const newCheckGuard = analyzeImpact(["scripts/check-new-guard.mjs"]);
  assert.equal(newCheckGuard.is_full, false);
  assert.equal(newCheckGuard.run_guards, true);
  assert.equal(newCheckGuard.run_rust, false);

  const sharedImpact = analyzeImpact([
    "backend/conversations/src/sync/conversation_storage.rs",
    "backend/asset_core/src/db/database.rs",
  ]);
  assert.equal(sharedImpact.rust_domain_full, true);
  assert.deepEqual(sharedImpact.rust_domains, ["conversations", "shared"]);
  assert.deepEqual(sharedImpact.rust_coupled_domains, []);
  assert.equal(sharedImpact.rust_nextest_filter, "not binary(providers_live_verify)");

  assert.equal(
    buildRustNextestFilter(["asset_core"], ["skills"], { domainFull: true }),
    "not binary(providers_live_verify)",
  );
  assert.match(
    buildRustNextestFilter(["agent_engine"], ["agents"], { domainFull: false }),
    /not binary\(providers_live_verify\) and \(package\(agent_engine\)\)/,
  );
});

test("loadWorkspaceGraph discovers workspace members and direct/dev dependency edges dynamically", (t) => {
  const repoRoot = path.resolve(import.meta.dirname, "..");
  const repoGraph = loadWorkspaceGraph(repoRoot);
  assert.ok(["metadata", "manifest"].includes(repoGraph.source));
  assert.deepEqual(
    repoGraph.allWorkspaceCrates,
    ["agent_contracts", "plugin_manager", "agent_engine", "agent_providers", "asset_core", "brand_icons", "skills", "accounts", "conversations", "conversation_search", "memory", "web_bridge", "ai_orchestration", "asset_service", "cli", "assetiweave"],
  );
  assert.ok(!repoGraph.allWorkspaceCrates.includes("workspace-hack"));
  assert.ok(repoGraph.crateRoots.some((entry) => entry.prefix === "backend/asset_core/" && entry.crate === "asset_core"));
  assert.ok(!repoGraph.crateRoots.some((entry) => entry.crate === "workspace-hack"));
  assert.ok(repoGraph.directDeps.asset_core.includes("agent_contracts"));
  assert.ok(!repoGraph.directDeps.agent_engine.includes("asset_core"));
  assert.ok(!repoGraph.directDeps.memory.includes("asset_service"));
  assert.ok(!repoGraph.directDeps.memory.includes("agent_engine"));
  assert.ok(!repoGraph.directDeps.conversations.includes("agent_engine"));
  assert.ok(!repoGraph.directDeps.web_bridge.includes("agent_engine"));
  assert.ok(repoGraph.directDeps.cli.includes("asset_core"));

  const root = fs.mkdtempSync(path.join(os.tmpdir(), "aiw-workspace-graph-"));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  const write = (rel, content) => {
    const file = path.join(root, rel);
    fs.mkdirSync(path.dirname(file), { recursive: true });
    fs.writeFileSync(file, content, "utf8");
  };
  write(
    "Cargo.toml",
    ['[workspace]', 'members = ["backend/alpha", "backend/beta", "backend/gamma", "workspace-hack"]', ""].join("\n"),
  );
  write(
    "backend/alpha/Cargo.toml",
    [
      "[package]",
      'name = "alpha"',
      'version = "0.1.0"',
      'edition = "2021"',
      "",
      "[dependencies]",
      'workspace-hack = { path = "../../workspace-hack" }',
      "",
    ].join("\n"),
  );
  write(
    "backend/beta/Cargo.toml",
    [
      "[package]",
      'name = "beta"',
      'version = "0.1.0"',
      'edition = "2021"',
      "",
      "[dependencies]",
      'alpha = { path = "../alpha" }',
      "",
      "[dev-dependencies]",
      'gamma = { path = "../gamma" }',
      'workspace-hack = { path = "../../workspace-hack" }',
      "",
    ].join("\n"),
  );
  write(
    "backend/gamma/Cargo.toml",
    ['[package]', 'name = "gamma"', 'version = "0.1.0"', 'edition = "2021"', ""].join("\n"),
  );
  write(
    "workspace-hack/Cargo.toml",
    ['[package]', 'name = "workspace-hack"', 'version = "0.1.0"', 'edition = "2021"', ""].join("\n"),
  );

  clearWorkspaceGraphCache();
  const graph = loadWorkspaceGraph(root);
  assert.deepEqual(
    graph.crateRoots.map((entry) => `${entry.prefix}:${entry.crate}`).sort(),
    ["backend/alpha/:alpha", "backend/beta/:beta", "backend/gamma/:gamma"],
  );
  assert.deepEqual(graph.allWorkspaceCrates, ["alpha", "beta", "gamma"]);
  assert.ok(graph.directDeps.beta.includes("alpha"), "normal workspace dependency edge must be tracked");
  assert.ok(graph.directDeps.beta.includes("gamma"), "dev workspace dependency edge must be tracked");
  assert.ok(!graph.directDeps.alpha.includes("workspace-hack"));
});

test("clippy.toml is a full-workspace verification trigger", () => {
  const impact = analyzeImpact(["clippy.toml"]);
  assert.equal(impact.mode, "full");
  assert.equal(impact.is_full, true);
  assert.equal(impact.run_rust_full_workspace, true);
});
