#!/usr/bin/env node

import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { GITHUB_OUTPUT_KEYS } from "./change-impact.mjs";
import { classifyReleaseTag } from "./release-tag.mjs";

const REPO_ROOT = path.resolve(import.meta.dirname, "..");
const CI_WORKFLOW_PATH = path.join(REPO_ROOT, ".github/workflows/ci.yml");
const WINDOWS_ON_DEMAND_WORKFLOW_PATH = path.join(
  REPO_ROOT,
  ".github/workflows/windows-on-demand.yml",
);
const RELEASE_WORKFLOW_PATH = path.join(REPO_ROOT, ".github/workflows/release.yml");

function readCiWorkflow() {
  return fs.readFileSync(CI_WORKFLOW_PATH, "utf8");
}

function readWorkflow(workflowPath) {
  assert.ok(fs.existsSync(workflowPath), `expected workflow file to exist: ${workflowPath}`);
  return fs.readFileSync(workflowPath, "utf8");
}

function extractDispatchInputBlock(yamlText, inputName) {
  const marker = `\n      ${inputName}:\n`;
  const start = yamlText.indexOf(marker);
  assert.ok(start >= 0, `workflow_dispatch must declare input ${inputName}`);
  const bodyStart = start + marker.length;
  const rest = yamlText.slice(bodyStart);
  const nextInput = rest.search(/\n      [a-zA-Z0-9_-]+:\n/);
  const nextSection = rest.search(/\n[a-zA-Z]/);
  const boundaries = [nextInput, nextSection].filter((index) => index >= 0);
  const end = boundaries.length > 0 ? Math.min(...boundaries) : rest.length;
  return rest.slice(0, end);
}

function extractStepBlock(yamlText, stepName, indent = "      ") {
  const marker = `\n${indent}- name: ${stepName}\n`;
  const start = yamlText.indexOf(marker);
  assert.ok(start >= 0, `workflow must define step: ${stepName}`);
  const bodyStart = start + marker.length;
  const rest = yamlText.slice(bodyStart);
  const nextStep = rest.search(new RegExp(`\\n${indent}- (?:name|uses):`));
  return nextStep < 0 ? yamlText.slice(start) : yamlText.slice(start, bodyStart + nextStep);
}

function extractJobBlock(yamlText, jobName) {
  const marker = `\n  ${jobName}:\n`;
  const start = yamlText.indexOf(marker);
  assert.ok(start >= 0, `workflow must define job: ${jobName}`);
  const bodyStart = start + marker.length;
  const rest = yamlText.slice(bodyStart);
  const nextJob = rest.search(/\n  [a-zA-Z0-9_-]+:\n/);
  return nextJob < 0 ? yamlText.slice(start) : yamlText.slice(start, bodyStart + nextJob);
}

function extractRunScript(stepBlock) {
  const match = stepBlock.match(/\n\s+run:\s*(?:\|\n([\s\S]*)|(.+))/);
  return match?.[1] ?? match?.[2] ?? "";
}

function extractChangesOutputs(yamlText) {
  const changesStart = yamlText.indexOf("\n  changes:\n");
  assert.ok(changesStart >= 0, "ci.yml must define a changes job");
  const afterChanges = yamlText.slice(changesStart + 1);
  const nextJobMatch = afterChanges.slice(10).search(/\n  [a-zA-Z0-9_-]+:\n/);
  const changesBlock = nextJobMatch < 0 ? afterChanges : afterChanges.slice(0, nextJobMatch + 10);

  const outputsMatch = changesBlock.match(/\n    outputs:\n([\s\S]*?)\n    steps:\n/);
  assert.ok(outputsMatch, "changes job must declare outputs before steps");
  const declared = [];
  for (const line of outputsMatch[1].split("\n")) {
    const m = line.match(/^\s{6}([a-zA-Z0-9_]+):\s+\$\{\{\s*steps\.impact\.outputs\.([a-zA-Z0-9_]+)\s*\}\}/);
    if (m) {
      assert.equal(m[1], m[2], `changes output key ${m[1]} must mirror steps.impact.outputs.${m[2]}`);
      declared.push(m[1]);
    }
  }
  return declared;
}

test("ci.yml enables PR-scoped concurrency auto-cancellation", () => {
  const yaml = readCiWorkflow();
  assert.match(yaml, /^concurrency:\s*$/m, "ci.yml must configure top-level concurrency");
  assert.match(
    yaml,
    /cancel-in-progress:\s*\$\{\{\s*github\.event_name\s*==\s*'pull_request'\s*\}\}/,
    "ci.yml must auto-cancel stale runs on pull_request",
  );
});

test("ci.yml changes job invokes change-impact.mjs and every referenced output key matches GITHUB_OUTPUT_KEYS", () => {
  const yaml = readCiWorkflow();
  assert.match(yaml, /node scripts\/change-impact\.mjs/);

  const declaredOutputs = extractChangesOutputs(yaml);
  assert.ok(declaredOutputs.length > 0, "changes job must declare at least one output");

  for (const key of declaredOutputs) {
    assert.ok(
      GITHUB_OUTPUT_KEYS.includes(key),
      `changes.outputs.${key} is not in change-impact.mjs GITHUB_OUTPUT_KEYS`,
    );
  }

  const referencedKeys = new Set();
  const refPattern = /needs\.changes\.outputs\.([a-zA-Z0-9_]+)/g;
  let match;
  while ((match = refPattern.exec(yaml)) !== null) {
    referencedKeys.add(match[1]);
  }
  assert.ok(referencedKeys.size > 0, "downstream jobs must reference needs.changes.outputs.*");

  for (const key of referencedKeys) {
    assert.ok(
      GITHUB_OUTPUT_KEYS.includes(key),
      `ci.yml references unknown change-impact output key: ${key}`,
    );
    assert.ok(
      declaredOutputs.includes(key),
      `ci.yml references needs.changes.outputs.${key} which is missing from changes.outputs`,
    );
  }
});

test("ci.yml passes github.event_name to change-impact for PR vs main routing", () => {
  const yaml = readCiWorkflow();
  const matches = yaml.match(/--event "\$\{\{\s*github\.event_name\s*\}\}"/g) ?? [];
  assert.ok(
    matches.length >= 2,
    `both pull_request and push change-impact invocations must pass --event github.event_name (found ${matches.length})`,
  );
});

test("ci.yml windows job runs conversation adapter check and test suites", () => {
  const yaml = readCiWorkflow();
  const windowsBlock = extractJobBlock(yaml, "windows");
  const checkStep = extractStepBlock(windowsBlock, "Check conversation adapter packages");
  assert.match(checkStep, /run:\s*pnpm conversation-adapters:check/);
  const testStep = extractStepBlock(windowsBlock, "Test conversation adapters");
  assert.match(testStep, /run:\s*pnpm conversation-adapters:test/);
  assert.match(windowsBlock, /pnpm rust:test/);
  assert.match(windowsBlock, /pnpm bundle:cli/);

  const nextestConfig = fs.readFileSync(path.join(REPO_ROOT, ".config/nextest.toml"), "utf8");
  assert.match(nextestConfig, /\[test-groups\.windows-process-heavy\]/);
  assert.match(nextestConfig, /test-group\s*=\s*"windows-process-heavy"/);
});

test("ci.yml rust job installs cargo-hakari and runs workspace-hack check", () => {
  const yaml = readCiWorkflow();
  const rustBlock = extractJobBlock(yaml, "rust");
  assert.match(
    rustBlock,
    /uses:\s*taiki-e\/install-action@v2\s*\n\s*with:\s*\n\s*tool:\s*[^\n]*cargo-hakari/,
    "rust job must install prebuilt cargo-hakari via taiki-e/install-action for workspace-hack drift checks",
  );
  assert.doesNotMatch(
    rustBlock,
    /cargo install cargo-hakari/,
    "rust job must not compile cargo-hakari from source on every run",
  );
  assert.match(
    rustBlock,
    /name:\s*Check workspace-hack feature unification\s*\n\s*if:.*\n\s*run:\s*pnpm workspace-hack:check/,
    "rust job must run workspace-hack check when Rust tooling is set up",
  );
});

test("ci.yml avoids duplicate desktop system dependency installs and separate cli-e2e job", () => {
  const yaml = readCiWorkflow();
  const webkitInstallCount = (yaml.match(/libwebkit2gtk-4\.1-dev/g) ?? []).length;
  assert.equal(
    webkitInstallCount,
    1,
    `expected exactly 1 desktop dependency install block in ci.yml, found ${webkitInstallCount}`,
  );
  assert.doesNotMatch(yaml, /^  cli-e2e:\s*$/m, "cli-e2e must be consolidated into the rust job");
  assert.match(yaml, /pnpm cli:install/);
  assert.match(yaml, /pnpm cli:install:test/);
  assert.match(yaml, /pnpm rust:guards:test/);
  assert.match(yaml, /pnpm rust:arch-guard/);

  const guardsBlock = extractJobBlock(yaml, "guards");
  assert.match(
    guardsBlock,
    /name:\s*Setup Rust\s*\n\s*uses:\s*dtolnay\/rust-toolchain@stable/,
    "guards job must install Rust so check-workspace-dep-policy.mjs can run cargo metadata --no-deps",
  );

  const frontendBlock = extractJobBlock(yaml, "frontend");
  assert.match(
    frontendBlock,
    /name:\s*Check frontend line limits\s*\n\s*run:\s*node scripts\/check-frontend-line-limits\.mjs/,
    "frontend job must enforce frontend line limits",
  );
  const packageJson = JSON.parse(
    fs.readFileSync(path.join(REPO_ROOT, "package.json"), "utf8"),
  );
  assert.match(packageJson.scripts["guards:test"], /node scripts\/check-frontend-line-limits\.mjs/);
  assert.match(packageJson.scripts["guards:test"], /pnpm check:boundaries/);

  const rustStart = yaml.indexOf("\n  rust:\n");
  const windowsStart = yaml.indexOf("\n  windows:\n");
  const gateStart = yaml.indexOf("\n  ci-gate:\n");
  assert.ok(rustStart >= 0 && windowsStart > rustStart && gateStart > windowsStart);

  const rustBlock = yaml.slice(rustStart, windowsStart);
  assert.match(
    rustBlock,
    /name:\s*Install Tauri Linux dependencies\s*\n\s*if:.*rust_has_desktop/,
    "Install Tauri Linux dependencies must be gated on desktop/cli-e2e",
  );
  assert.match(
    rustBlock,
    /name:\s*Setup Rust\s*\n\s*if:.*run_rust == 'true' \|\| needs\.changes\.outputs\.run_cli_e2e == 'true'/,
    "Setup Rust must skip pure run_rust_guards runs",
  );

  const windowsBlock = yaml.slice(windowsStart, gateStart);
  assert.doesNotMatch(
    windowsBlock,
    /pnpm cli:test/,
    "windows job must not duplicate cli tests already covered by rust:test --workspace",
  );
});

test("ci.yml defines a summary CI Gate job that treats skipped jobs as satisfied", () => {
  const yaml = readCiWorkflow();
  const gateIdx = yaml.indexOf("\n  ci-gate:\n");
  assert.ok(gateIdx >= 0, "ci.yml must define a ci-gate summary job");
  const gateBlock = yaml.slice(gateIdx);
  assert.match(gateBlock, /name:\s*CI Gate/);
  assert.match(gateBlock, /if:\s*always\(\)/);
  assert.match(gateBlock, /skipped/);
  assert.match(gateBlock, /failure|cancelled/);
});

test("windows-on-demand workflow is manual-only and runs on windows-latest with full toolchain setup", () => {
  const yaml = readWorkflow(WINDOWS_ON_DEMAND_WORKFLOW_PATH);
  assert.match(yaml, /^name:\s*Windows On-Demand$/m);
  assert.match(yaml, /^on:\s*\n  workflow_dispatch:\n    inputs:\n/m);
  assert.doesNotMatch(yaml, /^  (push|pull_request):/m, "workflow must only be dispatched manually");
  assert.match(yaml, /runs-on:\s*windows-latest/);
  assert.match(yaml, /uses:\s*actions\/checkout@v4/);
  assert.match(yaml, /uses:\s*pnpm\/action-setup@v4/);
  assert.match(yaml, /uses:\s*actions\/setup-node@v4/);
  assert.match(yaml, /node-version:\s*22/);
  assert.match(yaml, /uses:\s*dtolnay\/rust-toolchain@stable/);
  assert.match(yaml, /uses:\s*taiki-e\/install-action@v2/);
  assert.match(yaml, /tool:\s*nextest/);
  assert.match(yaml, /uses:\s*swatinem\/rust-cache@v2/);
});

test("windows-on-demand workflow declares the dispatch inputs with safe defaults and types", () => {
  const yaml = readWorkflow(WINDOWS_ON_DEMAND_WORKFLOW_PATH);

  const targetCrate = extractDispatchInputBlock(yaml, "target_crate");
  assert.match(targetCrate, /required:\s*false/);
  assert.match(targetCrate, /default:\s*""/, "target_crate must default to an empty string");
  assert.match(targetCrate, /type:\s*string/);

  const testFilter = extractDispatchInputBlock(yaml, "test_filter");
  assert.match(testFilter, /required:\s*false/);
  assert.match(testFilter, /default:\s*""/, "test_filter must default to an empty string");
  assert.match(testFilter, /type:\s*string/);

  const adapters = extractDispatchInputBlock(yaml, "run_conversation_adapters");
  assert.match(adapters, /required:\s*false/);
  assert.match(adapters, /default:\s*false/);
  assert.match(adapters, /type:\s*boolean/);

  const preview = extractDispatchInputBlock(yaml, "build_preview");
  assert.match(preview, /required:\s*false/);
  assert.match(preview, /default:\s*false/);
  assert.match(preview, /type:\s*boolean/);
});

test("windows-on-demand workflow validates dispatch inputs through env and scopes nextest to crate and filter", () => {
  const yaml = readWorkflow(WINDOWS_ON_DEMAND_WORKFLOW_PATH);

  const validateStep = extractStepBlock(yaml, "Validate dispatch inputs");
  assert.match(validateStep, /shell:\s*bash/);
  assert.match(validateStep, /TARGET_CRATE:\s*\$\{\{\s*inputs\.target_crate\s*\}\}/);
  assert.match(validateStep, /TEST_FILTER:\s*\$\{\{\s*inputs\.test_filter\s*\}\}/);
  assert.ok(
    validateStep.includes("^[a-z][a-z0-9_-]*$"),
    "Validate dispatch inputs must constrain target_crate to a safe package-name pattern",
  );
  assert.doesNotMatch(
    extractRunScript(validateStep),
    /\$\{\{\s*inputs\./,
    "dispatch inputs must be supplied via env rather than interpolated directly into shell code",
  );

  const testStep = extractStepBlock(yaml, "Test Rust scope");
  assert.match(testStep, /TARGET_CRATE:\s*\$\{\{\s*inputs\.target_crate\s*\}\}/);
  assert.match(testStep, /TEST_FILTER:\s*\$\{\{\s*inputs\.test_filter\s*\}\}/);
  assert.match(testStep, /cargo nextest run "\$\{cargo_args\[@\]\}"/);
  assert.match(testStep, /cargo_args\+=\(-p "\$TARGET_CRATE"\)/);
  assert.match(testStep, /cargo_args\+=\(-E "\$TEST_FILTER"\)/);
  assert.match(testStep, /--profile ci/);
  assert.doesNotMatch(
    extractRunScript(testStep),
    /\$\{\{\s*inputs\./,
    "test scope must receive inputs via env rather than shell interpolation",
  );
});

test("windows-on-demand workflow conditionally runs conversation adapter checks and tests", () => {
  const yaml = readWorkflow(WINDOWS_ON_DEMAND_WORKFLOW_PATH);
  const adaptersStep = extractStepBlock(yaml, "Check and test conversation adapters");
  assert.match(adaptersStep, /if:\s*\$\{\{\s*inputs\.run_conversation_adapters\s*\}\}/);
  assert.match(adaptersStep, /pnpm conversation-adapters:check/);
  assert.match(adaptersStep, /pnpm conversation-adapters:test/);
});

test("windows-on-demand workflow builds a portable preview without signing secrets and uploads it", () => {
  const yaml = readWorkflow(WINDOWS_ON_DEMAND_WORKFLOW_PATH);

  for (const stepName of [
    "Build frontend for portable preview",
    "Bundle CLI and engine for portable preview",
    "Build Windows release executable for portable preview",
    "Assemble portable preview directory",
    "Verify preview executable uses Windows GUI subsystem",
    "Cold-start smoke test portable preview",
    "Package portable preview zip",
    "Upload portable preview artifact",
  ]) {
    const step = extractStepBlock(yaml, stepName);
    assert.match(
      step,
      /if:\s*\$\{\{\s*inputs\.build_preview\s*\}\}/,
      `${stepName} must be gated on the build_preview input`,
    );
  }

  assert.match(extractStepBlock(yaml, "Build frontend for portable preview"), /run:\s*pnpm build/);
  assert.match(
    extractStepBlock(yaml, "Bundle CLI and engine for portable preview"),
    /run:\s*pnpm bundle:cli/,
  );
  assert.match(
    extractStepBlock(yaml, "Build Windows release executable for portable preview"),
    /cargo build --release -p assetiweave --bin assetiweave/,
  );
  assert.match(
    extractStepBlock(yaml, "Verify preview executable uses Windows GUI subsystem"),
    /node scripts\/release-audit\.js --static-only --windows-exe .*assetiweave\.exe/,
  );
  const smokeStep = extractStepBlock(yaml, "Cold-start smoke test portable preview");
  assert.match(smokeStep, /--startup-self-check/);
  assert.match(smokeStep, /ASSETIWEAVE_DB_PATH/);
  assert.match(smokeStep, /ASSETIWEAVE_LOG_DIR/);
  assert.match(smokeStep, /ASSETIWEAVE_HOME/);

  const assembleStep = extractStepBlock(yaml, "Assemble portable preview directory");
  assert.match(assembleStep, /bundled-cli/);
  assert.match(assembleStep, /assetiweave\.exe/);
  const packageStep = extractStepBlock(yaml, "Package portable preview zip");
  assert.match(packageStep, /Compress-Archive/);
  assert.match(packageStep, /assetiweave-windows-portable-preview\.zip/);

  const uploadStep = extractStepBlock(yaml, "Upload portable preview artifact");
  assert.match(uploadStep, /uses:\s*actions\/upload-artifact@v4/);
  assert.match(uploadStep, /name:\s*assetiweave-windows-portable-preview/);
  assert.match(uploadStep, /dist\/assetiweave-windows-portable-preview\.zip/);
  assert.match(uploadStep, /if-no-files-found:\s*error/);

  assert.doesNotMatch(yaml, /secrets\./, "on-demand preview workflow must not reference signing secrets");
  assert.doesNotMatch(yaml, /TAURI_SIGNING_PRIVATE_KEY/);
  assert.doesNotMatch(yaml, /assetiweave-releases/, "preview must not publish to the releases repo");
  assert.doesNotMatch(yaml, /\bgh release\b/, "preview must not create or edit GitHub releases");
});

test("release tag classifier accepts stable and valid semver prerelease tags only", () => {
  const appVersion = "0.7.0";
  const stable = classifyReleaseTag("v0.7.0", appVersion);
  assert.equal(stable.isPrerelease, false);

  for (const tag of [
    "v0.7.0-rc.1",
    "v0.7.0-beta.1",
    "v0.7.0-alpha",
    "v0.7.0-rc.1.2",
    "v0.7.0-rc-1",
    "v0.7.0-0",
    "v0.7.0-rc.1a",
  ]) {
    const classified = classifyReleaseTag(tag, appVersion);
    assert.equal(classified.isPrerelease, true, `${tag} must be classified as prerelease`);
  }

  for (const tag of [
    "v0.7.1",
    "v0.7.0-",
    "v0.7.0-rc.01",
    "v0.7.0-01",
    "v0.7.0-rc..1",
    "v0.7.0+build.1",
    "v0.7.0-rc.1+build.1",
    "v0.8.0-rc.1",
    "0.7.0",
    "v0.7.0-rc.1 ",
    "v0.7.0-rc.1\n",
  ]) {
    assert.throws(
      () => classifyReleaseTag(tag, appVersion),
      /Release tag/,
      `${tag} must be rejected for app version ${appVersion}`,
    );
  }

  const prereleaseApp = classifyReleaseTag("v0.8.0-rc.1", "0.8.0-rc.1");
  assert.equal(prereleaseApp.isPrerelease, true);
  assert.equal(prereleaseApp.prerelease, "rc.1");
  assert.equal(prereleaseApp.appVersion, "0.8.0-rc.1");

  for (const tag of ["v0.8.0", "v0.8.0-rc.1-extra", "v0.8.0-rc.2"]) {
    assert.throws(
      () => classifyReleaseTag(tag, "0.8.0-rc.1"),
      /Release tag/,
      `${tag} must be rejected when appVersion is already prerelease 0.8.0-rc.1`,
    );
  }
});

test("release-tag CLI writes is_prerelease to GITHUB_OUTPUT and exits nonzero on mismatch", () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "assetiweave-release-tag-"));
  const script = path.join(REPO_ROOT, "scripts", "release-tag.mjs");
  try {
    for (const [tag, expected] of [
      ["v0.7.0", "false"],
      ["v0.7.0-rc.1", "true"],
    ]) {
      const outputPath = path.join(dir, `output-${expected}.txt`);
      fs.writeFileSync(outputPath, "");
      const result = spawnSync(
        process.execPath,
        [
          script,
          "--tag",
          tag,
          "--app-version",
          "0.7.0",
          "--github-output",
          outputPath,
        ],
        { encoding: "utf8" },
      );
      assert.equal(result.status, 0, result.stderr);
      assert.match(fs.readFileSync(outputPath, "utf8"), new RegExp(`^is_prerelease=${expected}$`, "m"));
      assert.match(fs.readFileSync(outputPath, "utf8"), /^manifest_version=0\.7\.0$/m);
    }

    const rejected = spawnSync(
      process.execPath,
      [script, "--tag", "v0.7.1", "--app-version", "0.7.0"],
      { encoding: "utf8" },
    );
    assert.notEqual(rejected.status, 0, "unrelated release tags must fail");
    assert.match(rejected.stderr, /Release tag/);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test("release workflow preflight classifies prerelease tags and exposes is_prerelease output", () => {
  const yaml = readWorkflow(RELEASE_WORKFLOW_PATH);
  const preflight = extractJobBlock(yaml, "release-preflight");
  assert.match(
    preflight,
    /outputs:\n\s+skip_release:\s*\$\{\{\s*steps\.release_state\.outputs\.skip_release\s*\}\}\n\s+is_prerelease:\s*\$\{\{\s*steps\.version_check\.outputs\.is_prerelease\s*\}\}\n\s+manifest_version:\s*\$\{\{\s*steps\.version_check\.outputs\.manifest_version\s*\}\}/,
    "release-preflight must expose skip_release, is_prerelease, and manifest_version outputs",
  );

  const verifyStep = extractStepBlock(yaml, "Verify release version and signing key");
  assert.match(verifyStep, /id:\s*version_check/);
  assert.match(verifyStep, /node scripts\/release-audit\.js --static-only/);
  assert.match(
    verifyStep,
    /node scripts\/release-tag\.mjs --tag "\$RELEASE_TAG" --app-version "\$app_version" --github-output "\$GITHUB_OUTPUT"/,
    "preflight must validate stable and prerelease tags through release-tag.mjs",
  );
  assert.doesNotMatch(
    verifyStep,
    /expected_tag="v\$\{app_version\}"/,
    "preflight must no longer require an exact stable tag only",
  );

  const draftStep = extractStepBlock(yaml, "Create draft release");
  assert.match(draftStep, /IS_PRERELEASE:\s*\$\{\{\s*steps\.version_check\.outputs\.is_prerelease\s*\}\}/);
  assert.match(draftStep, /prerelease_args\+=\(--prerelease\)/);
  assert.match(draftStep, /"\$\{prerelease_args\[@\]\}"/);
  assert.match(draftStep, /--draft/);
});

test("release workflow marks prerelease releases without moving the latest stable pointer", () => {
  const yaml = readWorkflow(RELEASE_WORKFLOW_PATH);

  const installers = extractJobBlock(yaml, "desktop-installers");
  assert.match(
    installers,
    /prerelease:\s*\$\{\{\s*needs\.release-preflight\.outputs\.is_prerelease\s*==\s*'true'\s*\}\}/,
    "tauri-action prerelease input must follow the preflight prerelease classification",
  );
  assert.doesNotMatch(installers, /prerelease:\s*false/, "installers must not hardcode prerelease: false");

  const publish = extractJobBlock(yaml, "publish-release");
  assert.match(publish, /IS_PRERELEASE:\s*\$\{\{\s*needs\.release-preflight\.outputs\.is_prerelease\s*\}\}/);
  assert.match(publish, /MANIFEST_VERSION:\s*\$\{\{\s*needs\.release-preflight\.outputs\.manifest_version\s*\}\}/);

  const verifyStep = extractStepBlock(yaml, "Verify updater manifest and signatures");
  assert.match(verifyStep, /latest\.json/);
  assert.match(verifyStep, /signature_count < 4/);
  assert.match(verifyStep, /unsupported_assets/);
  assert.match(verifyStep, /manifest_version/);
  assert.match(verifyStep, /IS_PRERELEASE/);

  const stableStep = extractStepBlock(yaml, "Publish stable release");
  assert.match(stableStep, /if:.*is_prerelease\s*!=\s*'true'/);
  assert.match(stableStep, /gh release edit "\$RELEASE_TAG" --repo "\$RELEASES_REPO" --draft=false --prerelease=false --latest/);
  assert.doesNotMatch(stableStep, /--latest=false/);

  const prereleaseStep = extractStepBlock(yaml, "Publish prerelease release");
  assert.match(prereleaseStep, /if:.*is_prerelease\s*==\s*'true'/);
  assert.match(
    prereleaseStep,
    /gh release edit "\$RELEASE_TAG" --repo "\$RELEASES_REPO" --draft=false --prerelease=true --latest=false/,
    "prerelease publish must mark prerelease and never become latest",
  );
  assert.match(yaml, /^on:\s*\n  push:\n    tags:\n      - "v\*"/m);
  assert.doesNotMatch(yaml, /workflow_dispatch:/, "release workflow remains tag-triggered only");
});

test("release workflow runs PE GUI and cold-start smoke checks on real packaged artifacts for all platforms", () => {
  const yaml = readWorkflow(RELEASE_WORKFLOW_PATH);
  const tauriBuildIndex = yaml.indexOf("uses: tauri-apps/tauri-action@action-v0.6.2");
  assert.ok(tauriBuildIndex >= 0, "release workflow must invoke tauri-action");

  const peStep = extractStepBlock(yaml, "Verify Windows release executable PE GUI subsystem");
  assert.match(peStep, /if:.*matrix\.platform\s*==\s*'windows-latest'/);
  assert.match(
    peStep,
    /node scripts\/release-audit\.js --static-only --windows-exe target\/release\/assetiweave\.exe/,
    "Windows release job must assert the real release exe uses the GUI subsystem",
  );

  const windowsSmoke = extractStepBlock(yaml, "Smoke test Windows release executable");
  assert.match(windowsSmoke, /if:.*matrix\.platform\s*==\s*'windows-latest'/);
  assert.match(windowsSmoke, /shell:\s*pwsh/);
  assert.match(windowsSmoke, /target\\release\\assetiweave\.exe/);
  assert.match(windowsSmoke, /--startup-self-check/);
  assert.match(windowsSmoke, /ASSETIWEAVE_DB_PATH/);
  assert.match(windowsSmoke, /ASSETIWEAVE_LOG_DIR/);
  assert.match(windowsSmoke, /ASSETIWEAVE_HOME/);
  assert.match(windowsSmoke, /RUNNER_TEMP/);

  const linuxSmoke = extractStepBlock(yaml, "Smoke test Linux packaged release");
  assert.match(linuxSmoke, /if:.*matrix\.platform\s*==\s*'ubuntu-22\.04'/);
  assert.match(linuxSmoke, /shell:\s*bash/);
  assert.match(linuxSmoke, /--startup-self-check/);
  assert.match(linuxSmoke, /ASSETIWEAVE_DB_PATH/);
  assert.match(linuxSmoke, /ASSETIWEAVE_LOG_DIR/);
  assert.match(linuxSmoke, /ASSETIWEAVE_HOME/);
  assert.match(linuxSmoke, /APPIMAGE_EXTRACT_AND_RUN=1/);
  assert.match(linuxSmoke, /target\/release\/bundle\/appimage/);
  assert.match(
    linuxSmoke,
    /if \[\[ -z "\$appimage" \]\]; then\s*\n\s*echo "::error::Packaged Linux AppImage not found/,
    "Linux smoke must fail when the packaged AppImage is missing",
  );
  assert.match(linuxSmoke, /exit 1/);
  assert.doesNotMatch(
    linuxSmoke,
    /target\/release\/assetiweave(?!-)/,
    "Linux smoke must not silently fall back to the bare release binary",
  );

  const macosSmoke = extractStepBlock(yaml, "Smoke test macOS packaged app bundle");
  assert.match(macosSmoke, /if:.*matrix\.platform\s*==\s*'macos-latest'/);
  assert.match(macosSmoke, /matrix\.platform\s*==\s*'macos-15-intel'/);
  assert.match(macosSmoke, /RUST_TARGET:\s*\$\{\{\s*matrix\.rust_target\s*\}\}/);
  assert.match(macosSmoke, /--startup-self-check/);
  assert.match(macosSmoke, /ASSETIWEAVE_DB_PATH/);
  assert.match(macosSmoke, /ASSETIWEAVE_LOG_DIR/);
  assert.match(macosSmoke, /ASSETIWEAVE_HOME/);
  assert.match(
    macosSmoke,
    /app_bundle="target\/\$\{RUST_TARGET\}\/release\/bundle\/macos\/AssetIWeave\.app"/,
    "macOS smoke must resolve the real packaged app bundle path",
  );
  assert.match(macosSmoke, /bundle_exe="\$app_bundle\/Contents\/MacOS\/assetiweave"/);
  assert.match(macosSmoke, /"\$bundle_exe" --startup-self-check/);
  assert.match(macosSmoke, /if \[\[ ! -d "\$app_bundle" \]\]/);

  for (const stepName of [
    "Verify Windows release executable PE GUI subsystem",
    "Smoke test Windows release executable",
    "Smoke test Linux packaged release",
    "Smoke test macOS packaged app bundle",
  ]) {
    const stepNameIndex = yaml.indexOf(`- name: ${stepName}`);
    assert.ok(
      stepNameIndex > tauriBuildIndex,
      `${stepName} must run after tauri-action builds the real release artifacts`,
    );
  }
});

test("release workflow builds 5 standalone CLI targets without Linux GUI packages and publishes cli-manifest.json", () => {
  const yaml = readWorkflow(RELEASE_WORKFLOW_PATH);
  const cliJob = extractJobBlock(yaml, "cli-binaries");
  for (const target of [
    "x86_64-unknown-linux-gnu",
    "aarch64-unknown-linux-gnu",
    "aarch64-apple-darwin",
    "x86_64-apple-darwin",
    "x86_64-pc-windows-msvc",
  ]) {
    assert.ok(cliJob.includes(target), `cli-binaries job must build target ${target}`);
  }
  assert.doesNotMatch(
    cliJob,
    /libwebkit2gtk|libgtk-3|libayatana-appindicator/,
    "cli-binaries job must not install desktop GUI apt packages",
  );
  assert.match(cliJob, /ldd "\$bin_path"/, "cli-binaries must assert Linux ldd zero-GUI dependencies");
  assert.match(cliJob, /env -u DISPLAY -u WAYLAND_DISPLAY/, "cli-binaries must smoke test headless Linux binary");

  const publishJob = extractJobBlock(yaml, "publish-release");
  assert.match(
    publishJob,
    /needs:\s*\[release-preflight,\s*desktop-installers,\s*cli-binaries\]/,
    "publish-release must wait for cli-binaries",
  );
  assert.match(publishJob, /scripts\/cli-manifest\.mjs generate/);
  assert.match(publishJob, /scripts\/cli-manifest\.mjs verify/);
  assert.match(publishJob, /scripts\/install-aiwc\.sh/);
  assert.match(publishJob, /scripts\/install-aiwc\.ps1/);
});

test("every scripts/check-*.mjs guard is wired into an active npm script or CI workflow", () => {
  const scriptsDir = path.join(REPO_ROOT, "scripts");
  const packageJson = JSON.parse(
    fs.readFileSync(path.join(REPO_ROOT, "package.json"), "utf8"),
  );
  const ciYaml = readCiWorkflow();
  const boundarySh = fs.readFileSync(
    path.join(scriptsDir, "check-module-boundaries.sh"),
    "utf8",
  );
  const lintArch = fs.readFileSync(
    path.join(scriptsDir, "lint-architecture.mjs"),
    "utf8",
  );

  // Active execution entrypoints checked for guard wiring.
  const activeSurface = [
    packageJson.scripts["guards:test"] ?? "",
    packageJson.scripts["check:boundaries"] ?? "",
    packageJson.scripts["rust:guards:test"] ?? "",
    packageJson.scripts["postbuild"] ?? "",
    packageJson.scripts["entry-chunk:check"] ?? "",
    packageJson.scripts["workspace-hack:check"] ?? "",
    packageJson.scripts["plugin-guards:check"] ?? "",
    ciYaml,
    boundarySh,
    lintArch,
  ].join("\n");

  const helperLibraries = new Set(["check-rust-production-pattern.mjs"]);
  const guardScripts = fs
    .readdirSync(scriptsDir)
    .filter((name) => /^check-.*\.mjs$/.test(name) && !name.endsWith(".test.mjs"))
    .filter((name) => !helperLibraries.has(name))
    .sort();

  assert.ok(guardScripts.length > 0, "expected check-*.mjs guards under scripts/");
  const unwired = guardScripts.filter((name) => !activeSurface.includes(name));
  assert.deepEqual(
    unwired,
    [],
    `unwired guard script(s) found (wire into package.json guards:test / check:boundaries / ci.yml): ${unwired.join(", ")}`,
  );

  const guardsTest = packageJson.scripts["guards:test"] ?? "";
  assert.ok(
    guardsTest.includes("scripts/check-asset-service-delegates.test.mjs"),
    "guards:test must run scripts/check-asset-service-delegates.test.mjs",
  );
  assert.ok(
    guardsTest.includes("node scripts/check-asset-service-delegates.mjs"),
    "guards:test must execute node scripts/check-asset-service-delegates.mjs",
  );
});

test("static guard allowlists contain no dead repository paths", async () => {
  const missing = [];
  const checkExists = (source, relPath) => {
    const normalized = String(relPath ?? "").trim().replace(/^\.\//, "");
    if (!normalized) return;
    const candidate = fs.existsSync(path.join(REPO_ROOT, normalized))
      ? path.join(REPO_ROOT, normalized)
      : path.join(REPO_ROOT, "backend/asset_core/src", normalized);
    if (!fs.existsSync(candidate)) {
      missing.push(`${source}: ${relPath}`);
    }
  };

  // 1. scripts/table-ownership.json
  const ownership = JSON.parse(
    fs.readFileSync(path.join(REPO_ROOT, "scripts/table-ownership.json"), "utf8"),
  );
  for (const relPath of ownership.bootstrap_migration_allowlist ?? []) {
    checkExists("table-ownership.json#bootstrap_migration_allowlist", relPath);
  }
  for (const [table, entry] of Object.entries(ownership.tables ?? {})) {
    for (const relPath of entry.allowed_paths_in_asset_core ?? []) {
      checkExists(`table-ownership.json#${table}.allowed_paths_in_asset_core`, relPath);
    }
    for (const relPath of entry.allowed_paths_in_owner ?? []) {
      checkExists(`table-ownership.json#${table}.allowed_paths_in_owner`, relPath);
    }
  }

  // 2. tools/arch_guard/src/rules/integration_entries.rs (enforced via `pnpm rust:arch-guard` in ci.yml rust job)
  const ciYaml = readCiWorkflow();
  const rustBlock = extractJobBlock(ciYaml, "rust");
  assert.match(
    rustBlock,
    /pnpm rust:arch-guard/,
    "ci.yml rust job must run pnpm rust:arch-guard (covers integration_entries allowlist & AST guards)",
  );
  const integrationEntriesSrc = fs.readFileSync(
    path.join(REPO_ROOT, "tools/arch_guard/src/rules/integration_entries.rs"),
    "utf8",
  );
  const allowlistMatch = integrationEntriesSrc.match(
    /pub const ALLOWED_INTEGRATION_TEST_ENTRIES: &\[&str\] = &\[([\s\S]*?)\];/,
  );
  assert.ok(
    allowlistMatch,
    "integration_entries.rs must define ALLOWED_INTEGRATION_TEST_ENTRIES",
  );
  const allowedEntries = [...allowlistMatch[1].matchAll(/"([^"]+)"/g)].map((m) => m[1]);
  assert.ok(
    allowedEntries.length > 0,
    "ALLOWED_INTEGRATION_TEST_ENTRIES must be non-empty",
  );
  for (const relPath of allowedEntries) {
    checkExists("integration_entries.rs#ALLOWED_INTEGRATION_TEST_ENTRIES", relPath);
  }

  assert.deepEqual(
    missing,
    [],
    `dead allowlist path(s) found:\n${missing.join("\n")}`,
  );
});
