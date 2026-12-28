import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { existsSync, lstatSync, mkdtempSync, readlinkSync, rmSync } from "node:fs";
import path from "node:path";
import test from "node:test";
import { tmpdir } from "node:os";

const root = path.resolve(import.meta.dirname, "..");
const installScript = path.join(root, "scripts", "install.js");
const executableName = (name) => (process.platform === "win32" ? `${name}.exe` : name);

test("cli installer installs standalone aiwc without assetiweave-engine", () => {
  const fixtureRoot = mkdtempSync(path.join(tmpdir(), "assetiweave-cli-install-"));
  const installDir = path.join(fixtureRoot, "bin");
  const appHome = path.join(fixtureRoot, "home");
  const profile = process.env.CARGO_PROFILE?.trim() || "release";
  const pathEnv = [installDir, process.env.PATH].filter(Boolean).join(path.delimiter);
  try {
    const install = spawnSync(process.execPath, [installScript], {
      cwd: root,
      encoding: "utf8",
      env: {
        ...process.env,
        CARGO_PROFILE: profile,
        ASSETIWEAVE_INSTALL_DIR: installDir,
        ASSETIWEAVE_INSTALL_SKIP_BUILD: "1",
      },
    });
    assert.equal(install.status, 0, `${install.stdout}\n${install.stderr}`);

    const aiwcPath = path.join(installDir, executableName("aiwc"));
    const legacyAliasPath = path.join(installDir, executableName("assetiweave-cli"));
    const enginePath = path.join(installDir, executableName("assetiweave-engine"));
    const cmdShimPath = path.join(installDir, "aiwc.cmd");
    assert.ok(existsSync(aiwcPath), `expected ${aiwcPath} to exist`);
    assert.equal(existsSync(enginePath), false, "assetiweave-engine must not be installed");
    assert.equal(existsSync(cmdShimPath), false, "aiwc.cmd shim must not be installed");
    if (process.platform !== "win32") {
      assert.equal(lstatSync(legacyAliasPath).isSymbolicLink(), true);
      assert.equal(readlinkSync(legacyAliasPath), "aiwc");
    }

    const testEnv = {
      ...process.env,
      ASSETIWEAVE_HOME: appHome,
      ASSETIWEAVE_DB_PATH: path.join(fixtureRoot, "app.db"),
      PATH: pathEnv,
    };
    // Initialize the isolated DB first because `c adapter list` is strictly read-only (#487).
    const bootstrap = spawnSync(executableName("aiwc"), ["doctor", "--format", "json"], {
      cwd: root,
      encoding: "utf8",
      env: testEnv,
    });
    assert.equal(bootstrap.status, 0, `${bootstrap.stdout}\n${bootstrap.stderr}`);

    const command = spawnSync(executableName("aiwc"), [
      "c",
      "adapter",
      "list",
      "--format",
      "json",
    ], {
      cwd: root,
      encoding: "utf8",
      env: testEnv,
    });
    assert.equal(command.status, 0, `${command.stdout}\n${command.stderr}`);
    const response = JSON.parse(command.stdout);
    assert.equal(response.ok, true);
    assert.ok(Array.isArray(response.data));
  } finally {
    rmSync(fixtureRoot, { force: true, recursive: true });
  }
});
