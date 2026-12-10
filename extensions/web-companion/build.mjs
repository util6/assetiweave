#!/usr/bin/env node
/**
 * @file build.mjs — 一键构建可直接 `Load unpacked` 的标准 MV3 目录。
 *
 * 产物：extensions/web-companion/dist/{manifest.json,background.js,popup.html,popup.js,popup.css}
 */

import { cp, mkdir, readFile, rm } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { build } from "vite";

const extensionRoot = path.dirname(fileURLToPath(import.meta.url));
const distDir = path.join(extensionRoot, "dist");

async function assertZeroIntrusionManifest() {
  const manifest = JSON.parse(await readFile(path.join(extensionRoot, "manifest.json"), "utf8"));
  if (manifest.content_scripts) {
    throw new Error("manifest.json must not declare any content script");
  }
  if (manifest.web_accessible_resources) {
    throw new Error("manifest.json must not expose web accessible resources");
  }
}

async function main() {
  await assertZeroIntrusionManifest();
  await rm(distDir, { recursive: true, force: true });
  await mkdir(distDir, { recursive: true });

  await build({
    configFile: false,
    root: extensionRoot,
    base: "./",
    logLevel: "warn",
    resolve: {
      alias: { "@": path.join(extensionRoot, "src") },
    },
    build: {
      outDir: distDir,
      emptyOutDir: false,
      target: "chrome116",
      minify: false,
      sourcemap: false,
      rollupOptions: {
        input: {
          background: path.join(extensionRoot, "src/background/index.ts"),
          popup: path.join(extensionRoot, "src/popup/index.ts"),
        },
        output: {
          format: "es",
          entryFileNames: "[name].js",
          chunkFileNames: "[name].js",
          assetFileNames: "[name][extname]",
        },
      },
    },
  });

  await cp(path.join(extensionRoot, "manifest.json"), path.join(distDir, "manifest.json"));
  await cp(
    path.join(extensionRoot, "src/popup/popup.html"),
    path.join(distDir, "popup.html"),
  );
  await cp(path.join(extensionRoot, "src/popup/popup.css"), path.join(distDir, "popup.css"));

  process.stdout.write(`web-companion: built ${path.relative(process.cwd(), distDir)}\n`);
}

main().catch((error) => {
  process.stderr.write(`web-companion build failed: ${error?.stack ?? error}\n`);
  process.exitCode = 1;
});
