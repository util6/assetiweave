#!/usr/bin/env node

import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import {
  acquirePoolWorktree,
  cleanupWorktrees,
  createWorktree,
  loadWorktreeManifest,
  releaseWorktree,
} from "./worktree-runner.mjs";

function withTempGitRepo(fn) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "aiw-worktree-runner-"));
  const runGit = (...args) =>
    execFileSync("git", args, { cwd: dir, encoding: "utf8", stdio: ["ignore", "pipe", "pipe"] });

  try {
    runGit("init", "-b", "main");
    runGit("config", "user.name", "Test");
    runGit("config", "user.email", "test@example.com");

    fs.writeFileSync(
      path.join(dir, ".gitignore"),
      ".env\n.env.*\n.claude/settings.local.json\nnode_modules/\ntarget/\n.cargo-target/\n.worktrees/\n.worktree-state/\n.worktree-env.*\n",
      "utf8",
    );
    fs.writeFileSync(
      path.join(dir, ".worktree-copy.json"),
      JSON.stringify(
        {
          schemaVersion: 1,
          worktreeRoot: ".worktrees",
          copyFiles: [".env", ".env.*", ".claude/settings.local.json"],
          forbiddenPatterns: ["target", ".cargo-target", "dist", "build", "out", "node_modules"],
        },
        null,
        2,
      ),
      "utf8",
    );
    fs.writeFileSync(path.join(dir, "pnpm-lock.yaml"), "lockfileVersion: '9.0'\n", "utf8");
    fs.writeFileSync(path.join(dir, "tracked.txt"), "v1\n", "utf8");

    runGit("add", ".gitignore", ".worktree-copy.json", "pnpm-lock.yaml", "tracked.txt");
    runGit("commit", "-m", "initial commit");

    // Populate ignored local configs + node_modules + target (target MUST NEVER be copied)
    fs.writeFileSync(path.join(dir, ".env"), "SECRET_TOKEN=local\n", "utf8");
    fs.mkdirSync(path.join(dir, ".claude"), { recursive: true });
    fs.writeFileSync(path.join(dir, ".claude/settings.local.json"), '{"allow":true}\n', "utf8");
    fs.mkdirSync(path.join(dir, "node_modules/pkg"), { recursive: true });
    fs.writeFileSync(path.join(dir, "node_modules/pkg/index.js"), "module.exports = 1;\n", "utf8");
    fs.mkdirSync(path.join(dir, "target/debug"), { recursive: true });
    fs.writeFileSync(path.join(dir, "target/debug/huge.bin"), "DO_NOT_COPY", "utf8");

    fn(dir, runGit);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
}

test("manifest rejects forbidden build artifact directories", () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "aiw-wt-manifest-"));
  try {
    fs.writeFileSync(
      path.join(dir, ".worktree-copy.json"),
      JSON.stringify({ copyFiles: [".env", "target/debug"], forbiddenPatterns: ["target"] }),
      "utf8",
    );
    assert.throws(() => loadWorktreeManifest(dir), /forbidden|target/i);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

test("createWorktree copies ignored files, uses CoW for matching lockfile, never copies target, and isolates app data env", () => {
  withTempGitRepo((dir) => {
    let offlineCalls = 0;
    let cowCalls = 0;
    const result = createWorktree({
      repoRoot: dir,
      name: "wt-1",
      cowCloneFn: (src, dst) => {
        cowCalls += 1;
        fs.cpSync(src, dst, { recursive: true });
      },
      offlineInstallFn: () => {
        offlineCalls += 1;
      },
    });

    assert.equal(cowCalls, 1);
    assert.equal(offlineCalls, 0);
    assert.equal(result.nodeModulesStrategy, "cow-clone");
    assert.equal(fs.readFileSync(path.join(result.worktreePath, ".env"), "utf8"), "SECRET_TOKEN=local\n");
    assert.equal(
      fs.readFileSync(path.join(result.worktreePath, ".claude/settings.local.json"), "utf8"),
      '{"allow":true}\n',
    );
    assert.equal(fs.existsSync(path.join(result.worktreePath, "node_modules/pkg/index.js")), true);
    assert.equal(
      fs.existsSync(path.join(result.worktreePath, "target/debug/huge.bin")),
      false,
      "Rust target/ must NEVER be copied from main worktree",
    );

    assert.ok(result.env.ASSETIWEAVE_HOME.startsWith(result.worktreePath));
    assert.ok(result.env.ASSETIWEAVE_DB_PATH.startsWith(result.env.ASSETIWEAVE_HOME));
    assert.ok(result.env.ASSETIWEAVE_LOG_DIR.startsWith(result.worktreePath));
    assert.ok(result.env.ASSETIWEAVE_MEMORY_ROOT.startsWith(result.worktreePath));
    assert.equal(fs.existsSync(path.join(result.worktreePath, ".worktree-env.sh")), true);
  });
});

test("worktree falls back to offline install when CoW is unsupported or lockfile differs", () => {
  withTempGitRepo((dir, runGit) => {
    // Case 1: CoW unsupported -> offline install fallback
    let offlineCalls = 0;
    const r1 = createWorktree({
      repoRoot: dir,
      name: "wt-no-cow",
      cowCloneFn: () => {
        throw new Error("ENOTSUP: copy-on-write not supported");
      },
      offlineInstallFn: (wtPath) => {
        offlineCalls += 1;
        fs.mkdirSync(path.join(wtPath, "node_modules"), { recursive: true });
      },
    });
    assert.equal(offlineCalls, 1);
    assert.equal(r1.nodeModulesStrategy, "offline-fallback");

    // Case 2: lockfile differs on another branch -> offline install directly
    runGit("checkout", "-b", "other-lock");
    fs.writeFileSync(path.join(dir, "pnpm-lock.yaml"), "lockfileVersion: '9.1'\n", "utf8");
    runGit("add", "pnpm-lock.yaml");
    runGit("commit", "-m", "update lockfile");
    runGit("checkout", "main");

    let cowCalls2 = 0;
    let offlineCalls2 = 0;
    const r2 = createWorktree({
      repoRoot: dir,
      name: "wt-diff-lock",
      baseRef: "other-lock",
      cowCloneFn: () => {
        cowCalls2 += 1;
      },
      offlineInstallFn: (wtPath) => {
        offlineCalls2 += 1;
        fs.mkdirSync(path.join(wtPath, "node_modules"), { recursive: true });
      },
    });
    assert.equal(cowCalls2, 0);
    assert.equal(offlineCalls2, 1);
    assert.equal(r2.nodeModulesStrategy, "offline-install");
  });
});

test("pool reuse enforces capacity, resets tracked state on release, and preserves hot caches", () => {
  withTempGitRepo((dir) => {
    const slot1 = acquirePoolWorktree({
      repoRoot: dir,
      poolSize: 2,
      cowCloneFn: (src, dst) => fs.cpSync(src, dst, { recursive: true }),
      offlineInstallFn: () => {},
    });
    const slot2 = acquirePoolWorktree({
      repoRoot: dir,
      poolSize: 2,
      cowCloneFn: (src, dst) => fs.cpSync(src, dst, { recursive: true }),
      offlineInstallFn: () => {},
    });

    assert.notEqual(slot1.env.ASSETIWEAVE_HOME, slot2.env.ASSETIWEAVE_HOME);
    assert.throws(
      () => acquirePoolWorktree({ repoRoot: dir, poolSize: 2 }),
      /pool exhausted/i,
    );

    // Dirty tracked file, make a stray commit, and add .cargo-target cache in slot1
    fs.writeFileSync(path.join(slot1.worktreePath, "tracked.txt"), "dirty-committed\n", "utf8");
    execFileSync("git", ["add", "tracked.txt"], { cwd: slot1.worktreePath, stdio: "ignore" });
    execFileSync("git", ["commit", "-m", "stray slot commit"], { cwd: slot1.worktreePath, stdio: "ignore" });
    fs.writeFileSync(path.join(slot1.worktreePath, "stray-untracked.txt"), "junk\n", "utf8");
    fs.mkdirSync(path.join(slot1.worktreePath, ".cargo-target/debug"), { recursive: true });
    fs.writeFileSync(path.join(slot1.worktreePath, ".cargo-target/debug/warm.rlib"), "warm", "utf8");

    releaseWorktree({ repoRoot: dir, name: slot1.name });

    // Tracked state, stray commits, and stray untracked files reset to main HEAD; hot caches preserved!
    const mainHead = execFileSync("git", ["rev-parse", "HEAD"], { cwd: dir, encoding: "utf8" }).trim();
    const slotHead = execFileSync("git", ["rev-parse", "HEAD"], { cwd: slot1.worktreePath, encoding: "utf8" }).trim();
    assert.equal(slotHead, mainHead, "pool slot HEAD must reset to repoRoot HEAD");
    assert.equal(fs.readFileSync(path.join(slot1.worktreePath, "tracked.txt"), "utf8"), "v1\n");
    assert.equal(fs.existsSync(path.join(slot1.worktreePath, "stray-untracked.txt")), false);
    assert.equal(fs.existsSync(path.join(slot1.worktreePath, "node_modules/pkg/index.js")), true);
    assert.equal(fs.existsSync(path.join(slot1.worktreePath, ".cargo-target/debug/warm.rlib")), true);

    // Can re-acquire slot1 now!
    const reacquired = acquirePoolWorktree({
      repoRoot: dir,
      poolSize: 2,
      cowCloneFn: (src, dst) => fs.cpSync(src, dst, { recursive: true }),
      offlineInstallFn: () => {},
    });
    assert.equal(reacquired.name, slot1.name);

    // Cleanup with remove removes worktrees
    cleanupWorktrees({ repoRoot: dir, remove: true });
    assert.equal(fs.existsSync(slot1.worktreePath), false);
    assert.equal(fs.existsSync(slot2.worktreePath), false);
  });
});

test("pool reuse re-syncs node_modules when lockfile upgrades on both main and worktree", () => {
  withTempGitRepo((dir, runGit) => {
    const slot1 = acquirePoolWorktree({
      repoRoot: dir,
      poolSize: 1,
      cowCloneFn: (src, dst) => fs.cpSync(src, dst, { recursive: true }),
      offlineInstallFn: () => {},
    });
    assert.equal(slot1.nodeModulesStrategy, "cow-clone");

    // Re-acquiring while lockfile is unchanged should preserve node_modules
    releaseWorktree({ repoRoot: dir, name: slot1.name });
    const preserved = acquirePoolWorktree({
      repoRoot: dir,
      poolSize: 1,
      cowCloneFn: (src, dst) => fs.cpSync(src, dst, { recursive: true }),
      offlineInstallFn: () => {},
    });
    assert.equal(preserved.nodeModulesStrategy, "preserved");
    releaseWorktree({ repoRoot: dir, name: slot1.name });

    // Upgrade lockfile on main AND update main node_modules marker content
    fs.writeFileSync(path.join(dir, "pnpm-lock.yaml"), "lockfileVersion: '9.9-upgraded'\n", "utf8");
    fs.writeFileSync(path.join(dir, "node_modules/pkg/index.js"), "export const v = 2;\n", "utf8");
    runGit("add", "pnpm-lock.yaml");
    runGit("commit", "-m", "upgrade lockfile to H2");

    // Release resets pool-1 to main HEAD (H2), so mainLockHash === wtLockHash (both H2),
    // but installed node_modules in pool-1 still came from H1 and must NOT be preserved.
    releaseWorktree({ repoRoot: dir, name: slot1.name });
    let cowCalls = 0;
    const upgraded = acquirePoolWorktree({
      repoRoot: dir,
      poolSize: 1,
      cowCloneFn: (src, dst) => {
        cowCalls += 1;
        fs.cpSync(src, dst, { recursive: true });
      },
      offlineInstallFn: () => {},
    });
    assert.equal(cowCalls, 1);
    assert.equal(upgraded.nodeModulesStrategy, "cow-clone");
    assert.equal(
      fs.readFileSync(path.join(upgraded.worktreePath, "node_modules/pkg/index.js"), "utf8"),
      "export const v = 2;\n",
    );

    // Subsequent release/acquire at H2 should now preserve
    releaseWorktree({ repoRoot: dir, name: slot1.name });
    const preservedAfterUpgrade = acquirePoolWorktree({
      repoRoot: dir,
      poolSize: 1,
      cowCloneFn: () => {
        throw new Error("should preserve after H2 marker updated");
      },
      offlineInstallFn: () => {},
    });
    assert.equal(preservedAfterUpgrade.nodeModulesStrategy, "preserved");
  });
});
