#!/usr/bin/env node

import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import test from "node:test";

const REPO_ROOT = path.resolve(import.meta.dirname, "..");
const INSTALL_SH = path.join(REPO_ROOT, "scripts", "install-aiwc.sh");

function currentUnixTriple() {
  if (process.platform === "darwin" && process.arch === "arm64") return "aarch64-apple-darwin";
  if (process.platform === "darwin" && process.arch === "x64") return "x86_64-apple-darwin";
  if (process.platform === "linux" && process.arch === "arm64") return "aarch64-unknown-linux-gnu";
  if (process.platform === "linux" && process.arch === "x64") return "x86_64-unknown-linux-gnu";
  return null;
}

function createTarGz(tempDir, content) {
  const stageDir = path.join(tempDir, "stage");
  fs.mkdirSync(stageDir, { recursive: true });
  const binPath = path.join(stageDir, "aiwc");
  fs.writeFileSync(binPath, content, { mode: 0o755 });
  const archivePath = path.join(tempDir, "aiwc.tar.gz");
  const tarResult = spawnSync("tar", ["-czf", archivePath, "-C", stageDir, "aiwc"], {
    encoding: "utf8",
  });
  assert.equal(tarResult.status, 0, tarResult.stderr);
  return fs.readFileSync(archivePath);
}

async function startServer(routes) {
  const server = http.createServer((req, res) => {
    const entry = routes.get(req.url);
    if (!entry) {
      res.writeHead(404);
      res.end("not found");
      return;
    }
    res.writeHead(200, { "Content-Type": entry.contentType });
    res.end(entry.body);
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const address = server.address();
  return {
    baseUrl: `http://127.0.0.1:${address.port}`,
    close: () => new Promise((resolve) => server.close(resolve)),
  };
}

function runInstaller(envOverrides) {
  const env = { ...process.env };
  delete env.HTTP_PROXY;
  delete env.HTTPS_PROXY;
  delete env.ALL_PROXY;
  delete env.http_proxy;
  delete env.https_proxy;
  delete env.all_proxy;
  env.NO_PROXY = "127.0.0.1,localhost";
  Object.assign(env, envOverrides);
  return new Promise((resolve, reject) => {
    const child = spawn("bash", [INSTALL_SH], {
      cwd: REPO_ROOT,
      env,
      stdio: ["ignore", "pipe", "pipe"],
    });
    let stdout = "";
    let stderr = "";
    const timer = setTimeout(() => {
      child.kill("SIGKILL");
      reject(new Error(`install-aiwc.sh timed out after 15s\nstderr:\n${stderr}`));
    }, 15000);
    child.stdout.on("data", (chunk) => {
      stdout += chunk.toString("utf8");
    });
    child.stderr.on("data", (chunk) => {
      stderr += chunk.toString("utf8");
    });
    child.on("error", (err) => {
      clearTimeout(timer);
      reject(err);
    });
    child.on("close", (status) => {
      clearTimeout(timer);
      resolve({ status, stdout, stderr });
    });
  });
}

test("install-aiwc.sh installs standalone binary, symlink, metadata, and handles PATH idempotently", { skip: currentUnixTriple() === null }, async () => {
  const triple = currentUnixTriple();
  const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), "aiwc-install-sh-"));
  const archiveBytes = createTarGz(tmpDir, "#!/bin/sh\necho aiwc-mock-1.2.3\n");
  const archiveSha = createHash("sha256").update(archiveBytes).digest("hex");

  const routes = new Map([
    ["/aiwc.tar.gz", { contentType: "application/octet-stream", body: archiveBytes }],
  ]);
  const archiveServer = await startServer(routes);
  const manifest = {
    schema_version: 1,
    version: "1.2.3",
    tag: "v1.2.3",
    targets: {
      [triple]: {
        url: `${archiveServer.baseUrl}/aiwc.tar.gz`,
        sha256: archiveSha,
        format: "tar.gz",
      },
    },
  };
  const badManifest = {
    ...manifest,
    targets: {
      [triple]: {
        url: `${archiveServer.baseUrl}/aiwc.tar.gz`,
        sha256: "f".repeat(64),
        format: "tar.gz",
      },
    },
  };
  const manifestServer = await startServer(
    new Map([
      ["/cli-manifest.json", { contentType: "application/json", body: JSON.stringify(manifest) }],
      ["/bad-manifest.json", { contentType: "application/json", body: JSON.stringify(badManifest) }],
    ]),
  );

  try {
    const fakeHome = path.join(tmpDir, "home");
    const appHome = path.join(tmpDir, "app-home");
    const installDir = path.join(tmpDir, "bin");
    fs.mkdirSync(fakeHome, { recursive: true });

    // 1. Fresh install with PATH modification enabled.
    const first = await runInstaller({
      HOME: fakeHome,
      SHELL: "/bin/zsh",
      PATH: "/usr/bin:/bin",
      ASSETIWEAVE_HOME: appHome,
      ASSETIWEAVE_INSTALL_DIR: installDir,
      ASSETIWEAVE_CLI_MANIFEST_URL: `${manifestServer.baseUrl}/cli-manifest.json`,
      ASSETIWEAVE_NO_MODIFY_PATH: "0",
    });
    assert.equal(first.status, 0, first.stderr);
    const installedBin = path.join(installDir, "aiwc");
    const aliasLink = path.join(installDir, "assetiweave-cli");
    assert.ok(fs.existsSync(installedBin));
    assert.equal(fs.readlinkSync(aliasLink), "aiwc");

    const meta = JSON.parse(fs.readFileSync(path.join(appHome, "cli-install-meta.json"), "utf8"));
    assert.equal(meta.schema_version, 1);
    assert.equal(meta.managed_by, "standalone");
    assert.equal(meta.installed_version, "1.2.3");
    assert.equal(meta.path_auto_configured_once, true);
    assert.equal(meta.install_path, installedBin);

    const zshrc = fs.readFileSync(path.join(fakeHome, ".zshrc"), "utf8");
    assert.equal(zshrc.match(/AssetIWeave CLI PATH >>>/g)?.length, 1);

    // 2. Re-install is idempotent (PATH marker block not duplicated).
    const second = await runInstaller({
      HOME: fakeHome,
      SHELL: "/bin/zsh",
      PATH: "/usr/bin:/bin",
      ASSETIWEAVE_HOME: appHome,
      ASSETIWEAVE_INSTALL_DIR: installDir,
      ASSETIWEAVE_CLI_MANIFEST_URL: `${manifestServer.baseUrl}/cli-manifest.json`,
      ASSETIWEAVE_NO_MODIFY_PATH: "0",
    });
    assert.equal(second.status, 0, second.stderr);
    const zshrcAfter = fs.readFileSync(path.join(fakeHome, ".zshrc"), "utf8");
    assert.equal(zshrcAfter.match(/AssetIWeave CLI PATH >>>/g)?.length, 1);

    // 3. ASSETIWEAVE_NO_MODIFY_PATH=1 does not touch rc file.
    const cleanHome = path.join(tmpDir, "clean-home");
    const cleanInstall = path.join(tmpDir, "clean-bin");
    fs.mkdirSync(cleanHome, { recursive: true });
    const noPath = await runInstaller({
      HOME: cleanHome,
      SHELL: "/bin/zsh",
      PATH: "/usr/bin:/bin",
      ASSETIWEAVE_HOME: path.join(tmpDir, "clean-app-home"),
      ASSETIWEAVE_INSTALL_DIR: cleanInstall,
      ASSETIWEAVE_CLI_MANIFEST_URL: `${manifestServer.baseUrl}/cli-manifest.json`,
      ASSETIWEAVE_NO_MODIFY_PATH: "1",
    });
    assert.equal(noPath.status, 0, noPath.stderr);
    assert.equal(fs.existsSync(path.join(cleanHome, ".zshrc")), false);

    // 4. SHA256 mismatch aborts without writing binary.
    const badDir = path.join(tmpDir, "bad-bin");
    const failed = await runInstaller({
      HOME: cleanHome,
      SHELL: "/bin/zsh",
      PATH: "/usr/bin:/bin",
      ASSETIWEAVE_HOME: path.join(tmpDir, "bad-app-home"),
      ASSETIWEAVE_INSTALL_DIR: badDir,
      ASSETIWEAVE_CLI_MANIFEST_URL: `${manifestServer.baseUrl}/bad-manifest.json`,
      ASSETIWEAVE_NO_MODIFY_PATH: "1",
    });
    assert.notEqual(failed.status, 0);
    assert.match(failed.stderr, /SHA256 mismatch/);
    assert.equal(fs.existsSync(path.join(badDir, "aiwc")), false);
  } finally {
    await manifestServer.close();
    await archiveServer.close();
    fs.rmSync(tmpDir, { recursive: true, force: true });
  }
});
