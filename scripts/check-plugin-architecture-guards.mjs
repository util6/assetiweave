#!/usr/bin/env node

import fs from "node:fs";
import path from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";
import {
  isExplicitlyTestOnlyRustFile,
  maskRustNonCode,
  stripTestOnlyItems,
  walkRustFiles,
} from "./rust-test-files.mjs";

export const RULE_NO_BLOCKING_HTTP = "no-blocking-http-in-plugin-paths";
export const RULE_NO_EMBEDDED_PLUGIN_ASSETS = "no-embedded-plugin-assets";
export const RULE_NO_OUT_OF_PACKAGE_SDK = "no-out-of-package-sdk-require";
export const RULE_NO_LEGACY_WEB_CAPTURE = "no-legacy-web-capture-regression";
export const RULE_NO_COMPANION_CONTENT_SCRIPTS = "no-companion-ai-content-scripts";
export const RULE_DEAD_GUARD_SCOPE = "dead-guard-scope";

/**
 * Legacy `agent_market` paths (`infrastructure/agent_market/**`,
 * `infrastructure/http_client.rs`, `infrastructure/extensions/upstream_probe.rs`)
 * are intentionally Out of Scope for Spec #330 and are therefore excluded from
 * the blocking-HTTP scan scope below.
 */
const PLUGIN_BLOCKING_HTTP_SCOPES = [
  "backend/plugin_manager/src",
  "backend/conversations/src",
  "desktop/src/adapters/tauri/commands/conversations",
  "desktop/src/adapters/tauri/background_tasks/conversations",
  "backend/cli/src",
];

const RUST_EMBEDDING_ROOTS = ["backend", "desktop"];

function toPosix(relPath) {
  return relPath.split(path.sep).join("/");
}

function lineNumberAt(source, index) {
  let line = 1;
  for (let cursor = 0; cursor < index && cursor < source.length; cursor += 1) {
    if (source[cursor] === "\n") line += 1;
  }
  return line;
}

function collectScopedRustFiles(rootDir, relativeScopes) {
  const files = new Set();
  for (const relScope of relativeScopes) {
    const absScope = path.join(rootDir, relScope);
    if (!fs.existsSync(absScope)) continue;
    if (fs.statSync(absScope).isFile()) {
      if (absScope.endsWith(".rs")) files.add(absScope);
      continue;
    }
    for (const file of walkRustFiles(absScope)) {
      files.add(file);
    }
  }
  return [...files].sort();
}

function isNonProductionRustPath(rootDir, file) {
  const rel = toPosix(path.relative(rootDir, file));
  if (
    rel.split("/").includes("tests") ||
    rel.split("/").includes("target") ||
    isExplicitlyTestOnlyRustFile(file)
  ) {
    return true;
  }
  return false;
}

/**
 * Blank Rust line/block comments and `#[cfg(test)]` items while
 * preserving string literals and newline offsets so line numbers stay exact.
 */
function stripCommentsAndCfgTestKeepStrings(source) {
  const chars = source.split("");
  const length = source.length;
  let index = 0;

  // Step 1: blank comments only (keep string literals intact).
  while (index < length) {
    if (source.startsWith("//", index)) {
      const start = index;
      while (index < length && source[index] !== "\n") index += 1;
      for (let i = start; i < index; i += 1) {
        if (chars[i] !== "\n" && chars[i] !== "\r") chars[i] = " ";
      }
      continue;
    }
    if (source.startsWith("/*", index)) {
      const start = index;
      let depth = 1;
      index += 2;
      while (index < length && depth > 0) {
        if (source.startsWith("/*", index)) {
          depth += 1;
          index += 2;
        } else if (source.startsWith("*/", index)) {
          depth -= 1;
          index += 2;
        } else {
          index += 1;
        }
      }
      for (let i = start; i < index; i += 1) {
        if (chars[i] !== "\n" && chars[i] !== "\r") chars[i] = " ";
      }
      continue;
    }
    if (source[index] === '"') {
      index += 1;
      let escaped = false;
      while (index < length) {
        const ch = source[index];
        index += 1;
        if (escaped) escaped = false;
        else if (ch === "\\") escaped = true;
        else if (ch === '"') break;
      }
      continue;
    }
    index += 1;
  }

  // Step 2: blank `#[cfg(test)]` items (including string literals inside them)
  // while keeping line breaks intact so line numbers match the original file.
  let cursor = 0;
  while (cursor < length) {
    const ch = chars[cursor];
    if (ch === '"') {
      cursor += 1;
      let escaped = false;
      while (cursor < length) {
        const inner = chars[cursor];
        cursor += 1;
        if (escaped) escaped = false;
        else if (inner === "\\") escaped = true;
        else if (inner === '"') break;
      }
      continue;
    }
    if (ch === "#") {
      const slice = chars.slice(cursor, Math.min(length, cursor + 32)).join("");
      const cfgMatch = /^#\s*\[\s*cfg\s*\(\s*test\s*\)\s*\]/.exec(slice);
      if (cfgMatch) {
        const start = cursor;
        cursor += cfgMatch[0].length;
        let depth = 0;
        let inBody = false;
        while (cursor < length) {
          const itemCh = chars[cursor];
          if (itemCh === '"') {
            cursor += 1;
            let escaped = false;
            while (cursor < length) {
              const inner = chars[cursor];
              cursor += 1;
              if (escaped) escaped = false;
              else if (inner === "\\") escaped = true;
              else if (inner === '"') break;
            }
            continue;
          }
          if (itemCh === "{") {
            depth += 1;
            inBody = true;
            cursor += 1;
            continue;
          }
          if (itemCh === "}" && inBody) {
            depth -= 1;
            cursor += 1;
            if (depth === 0) break;
            continue;
          }
          if (itemCh === ";" && !inBody) {
            cursor += 1;
            break;
          }
          cursor += 1;
        }
        for (let i = start; i < cursor; i += 1) {
          if (chars[i] !== "\n" && chars[i] !== "\r") chars[i] = " ";
        }
        continue;
      }
    }
    cursor += 1;
  }
  return chars.join("");
}

function checkBlockingHttp(rootDir, violations) {
  const files = collectScopedRustFiles(rootDir, PLUGIN_BLOCKING_HTTP_SCOPES);
  const blockingPatterns = [
    /\breqwest\s*::\s*blocking\b/g,
    /\breqwest\s*::\s*\{[^}]*\bblocking\b[^}]*\}/g,
  ];

  for (const file of files) {
    if (isNonProductionRustPath(rootDir, file)) continue;
    const raw = fs.readFileSync(file, "utf8");
    const prodCode = stripTestOnlyItems(raw);
    const rel = toPosix(path.relative(rootDir, file));

    for (const pattern of blockingPatterns) {
      pattern.lastIndex = 0;
      let match;
      while ((match = pattern.exec(prodCode)) !== null) {
        violations.push({
          rule: RULE_NO_BLOCKING_HTTP,
          file: rel,
          line: lineNumberAt(raw, match.index),
          message: `forbidden blocking HTTP usage '${match[0].replace(/\s+/g, " ")}' in plugin/adapter path`,
        });
      }
    }
  }

  const pluginCargo = path.join(rootDir, "backend/plugin_manager/Cargo.toml");
  if (fs.existsSync(pluginCargo)) {
    const rawCargo = fs.readFileSync(pluginCargo, "utf8");
    const lines = rawCargo.split(/\r?\n/);
    for (let i = 0; i < lines.length; i += 1) {
      const line = lines[i].replace(/#.*$/, "");
      if (/\bblocking\b/.test(line) && /reqwest/.test(line)) {
        violations.push({
          rule: RULE_NO_BLOCKING_HTTP,
          file: "backend/plugin_manager/Cargo.toml",
          line: i + 1,
          message: "plugin_manager Cargo.toml must never enable reqwest blocking",
        });
      }
    }
  }

  return files.length;
}

function isForbiddenEmbeddedPath(targetPath) {
  const normalized = targetPath.replace(/\\/g, "/");
  if (
    normalized.includes("builtin-assets/index.json") ||
    normalized.includes("builtin-assets/history/") ||
    normalized.includes("builtin-assets/catalog.json") ||
    normalized.includes("web-plugin-sdk.cjs")
  ) {
    return true;
  }
  const adaptersMarker = "builtin-assets/adapters/";
  const idx = normalized.indexOf(adaptersMarker);
  if (idx >= 0) {
    const rest = normalized.slice(idx + adaptersMarker.length);
    if (!rest.startsWith("common/") && !rest.startsWith("cleaning/")) {
      return true;
    }
  }
  return false;
}

function extractBalancedMacroArgs(source, openParenIndex) {
  let depth = 0;
  let inString = false;
  let escaped = false;
  for (let i = openParenIndex; i < source.length; i += 1) {
    const ch = source[i];
    if (inString) {
      if (escaped) escaped = false;
      else if (ch === "\\") escaped = true;
      else if (ch === '"') inString = false;
      continue;
    }
    if (ch === '"') {
      inString = true;
      continue;
    }
    if (ch === "(") depth += 1;
    else if (ch === ")") {
      depth -= 1;
      if (depth === 0) {
        return source.slice(openParenIndex + 1, i);
      }
    }
  }
  return "";
}

function checkEmbeddedPluginAssets(rootDir, violations) {
  const files = collectScopedRustFiles(rootDir, RUST_EMBEDDING_ROOTS);
  const includeRe = /\binclude_(?:str|bytes)\s*!\s*\(/g;

  for (const file of files) {
    if (isNonProductionRustPath(rootDir, file)) continue;
    const raw = fs.readFileSync(file, "utf8");
    const prodWithStrings = stripCommentsAndCfgTestKeepStrings(raw);
    const rel = toPosix(path.relative(rootDir, file));

    includeRe.lastIndex = 0;
    let match;
    while ((match = includeRe.exec(prodWithStrings)) !== null) {
      const openParen = match.index + match[0].length - 1;
      const args = extractBalancedMacroArgs(prodWithStrings, openParen);
      const literals = [...args.matchAll(/"([^"]*)"/g)].map((m) => m[1]);
      if (literals.length === 0) continue;
      const joined = literals.join("");
      if (isForbiddenEmbeddedPath(joined) || literals.some(isForbiddenEmbeddedPath)) {
        violations.push({
          rule: RULE_NO_EMBEDDED_PLUGIN_ASSETS,
          file: rel,
          line: lineNumberAt(raw, match.index),
          message: `forbidden compile-time embedding of plugin asset '${joined}'`,
        });
      }
    }
  }

  return files.length;
}

function stripJsCommentsPreserveLines(source) {
  const chars = source.split("");
  const length = source.length;
  let i = 0;
  while (i < length) {
    if (source[i] === "'" || source[i] === '"' || source[i] === "`") {
      const quote = source[i];
      i += 1;
      let escaped = false;
      while (i < length) {
        const ch = source[i];
        i += 1;
        if (escaped) escaped = false;
        else if (ch === "\\") escaped = true;
        else if (ch === quote) break;
      }
      continue;
    }
    if (source.startsWith("//", i)) {
      const start = i;
      while (i < length && source[i] !== "\n") i += 1;
      for (let k = start; k < i; k += 1) {
        if (chars[k] !== "\n" && chars[k] !== "\r") chars[k] = " ";
      }
      continue;
    }
    if (source.startsWith("/*", i)) {
      const start = i;
      i += 2;
      while (i < length && !source.startsWith("*/", i)) i += 1;
      if (i < length) i += 2;
      for (let k = start; k < i; k += 1) {
        if (chars[k] !== "\n" && chars[k] !== "\r") chars[k] = " ";
      }
      continue;
    }
    i += 1;
  }
  return chars.join("");
}

function walkJsFiles(dir) {
  if (!fs.existsSync(dir)) return [];
  const results = [];
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) results.push(...walkJsFiles(full));
    else if (entry.isFile() && /\.(?:mjs|cjs|js)$/i.test(entry.name)) results.push(full);
  }
  return results;
}

function checkAdapterSdkIsolation(rootDir, violations) {
  const adaptersRoot = path.join(rootDir, "builtin-assets/adapters");
  if (!fs.existsSync(adaptersRoot)) return 0;

  const wrappersRoot = path.resolve(adaptersRoot, "wrappers");
  const packages = [];
  for (const entry of fs.readdirSync(adaptersRoot, { withFileTypes: true })) {
    if (!entry.isDirectory() || entry.name === "common" || entry.name === "cleaning") continue;
    if (entry.name === "drivers" || entry.name === "wrappers") {
      const layerRoot = path.resolve(adaptersRoot, entry.name);
      for (const child of fs.readdirSync(layerRoot, { withFileTypes: true })) {
        if (!child.isDirectory()) continue;
        packages.push({
          pkgDir: path.resolve(layerRoot, child.name),
          allowWrapperImport: entry.name === "drivers",
          wrappersRoot,
        });
      }
      continue;
    }
    packages.push({
      pkgDir: path.resolve(adaptersRoot, entry.name),
      allowWrapperImport: false,
      wrappersRoot,
    });
  }

  let fileCount = 0;
  for (const { pkgDir: adapterDir, allowWrapperImport, wrappersRoot: allowedWrappersRoot } of packages) {
    const jsFiles = walkJsFiles(adapterDir);

    for (const file of jsFiles) {
      fileCount += 1;
      const raw = fs.readFileSync(file, "utf8");
      const code = stripJsCommentsPreserveLines(raw);
      const rel = toPosix(path.relative(rootDir, file));

      // 1. Env var escape hatch must never appear in adapter scripts.
      const envRe = /\bASSETIWEAVE_WEB_PLUGIN_SDK\b/g;
      let match;
      while ((match = envRe.exec(code)) !== null) {
        violations.push({
          rule: RULE_NO_OUT_OF_PACKAGE_SDK,
          file: rel,
          line: lineNumberAt(raw, match.index),
          message: "adapter must not read environment variable ASSETIWEAVE_WEB_PLUGIN_SDK",
        });
      }

      // 2. createRequire indirection is banned.
      const createRequireRe = /\bcreateRequire\b/g;
      while ((match = createRequireRe.exec(code)) !== null) {
        violations.push({
          rule: RULE_NO_OUT_OF_PACKAGE_SDK,
          file: rel,
          line: lineNumberAt(raw, match.index),
          message: "adapter must not use createRequire for dynamic module loading",
        });
      }

      // 3. Dynamic (non-literal) require(...) or import(...) is banned.
      const callRe = /(?:^|[^\w$.])(require|import)\s*\(\s*([^)]*?)\s*\)/g;
      while ((match = callRe.exec(code)) !== null) {
        const arg = match[2].trim();
        const literalMatch = arg.match(/^['"]([^'"]*)['"]$/);
        if (!literalMatch) {
          violations.push({
            rule: RULE_NO_OUT_OF_PACKAGE_SDK,
            file: rel,
            line: lineNumberAt(raw, match.index),
            message: `adapter must not use dynamic ${match[1]}(${arg})`,
          });
          continue;
        }
        checkStaticSpecifier(
          literalMatch[1],
          file,
          adapterDir,
          rel,
          lineNumberAt(raw, match.index),
          violations,
          allowWrapperImport ? allowedWrappersRoot : null,
        );
      }

      // 4. Static ESM import/export ... from "..."
      const staticEsmRe = /(?:^|\n)\s*(?:import|export)\s+(?:[^'"\n]*?\s+from\s+)?['"]([^'"]+)['"]/g;
      while ((match = staticEsmRe.exec(code)) !== null) {
        checkStaticSpecifier(
          match[1],
          file,
          adapterDir,
          rel,
          lineNumberAt(raw, match.index),
          violations,
          allowWrapperImport ? allowedWrappersRoot : null,
        );
      }
    }
  }

  return fileCount;
}

function checkStaticSpecifier(
  specifier,
  file,
  adapterDir,
  rel,
  line,
  violations,
  allowedWrappersRoot = null,
) {
  if (specifier.startsWith("node:")) return;
  if (specifier.startsWith("/")) {
    violations.push({
      rule: RULE_NO_OUT_OF_PACKAGE_SDK,
      file: rel,
      line,
      message: `adapter imports absolute path outside package boundary: '${specifier}'`,
    });
    return;
  }
  if (specifier.startsWith(".")) {
    const resolved = path.resolve(path.dirname(file), specifier);
    const inOwnPackage = resolved === adapterDir || resolved.startsWith(`${adapterDir}${path.sep}`);
    const inAllowedWrapper =
      allowedWrappersRoot !== null && resolved.startsWith(`${allowedWrappersRoot}${path.sep}`);
    if (!inOwnPackage && !inAllowedWrapper) {
      violations.push({
        rule: RULE_NO_OUT_OF_PACKAGE_SDK,
        file: rel,
        line,
        message: `adapter imports path escaping package boundary: '${specifier}'`,
      });
    }
  }
}

function walkFilesMatching(dir, predicate, results = []) {
  if (!fs.existsSync(dir)) return results;
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    if (entry.name === "target" || entry.name === "node_modules" || entry.name === ".git") continue;
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      walkFilesMatching(full, predicate, results);
    } else if (entry.isFile() && predicate(full, entry.name)) {
      results.push(full);
    }
  }
  return results;
}

const LEGACY_WEB_CAPTURE_PATTERN =
  /--remote-debugging-port\b|\bremote-debugging-port\b|\bweb_plugin_protocol\b|harvester\.json/;

function maskJsCommentsKeepStrings(source) {
  return source
    .split("\n")
    .map((line) => {
      const trimmed = line.trim();
      if (trimmed.startsWith("//") || trimmed.startsWith("/*") || trimmed.startsWith("*")) {
        return "";
      }
      return line;
    })
    .join("\n");
}

function checkLegacyWebCaptureRegression(rootDir, violations) {
  let scanned = 0;

  for (const file of collectScopedRustFiles(rootDir, ["backend", "desktop/src"])) {
    if (isNonProductionRustPath(rootDir, file)) continue;
    scanned += 1;
    const raw = fs.readFileSync(file, "utf8");
    const code = stripCommentsAndCfgTestKeepStrings(raw);
    const lines = code.split("\n");
    const rel = toPosix(path.relative(rootDir, file));
    for (let i = 0; i < lines.length; i += 1) {
      const match = LEGACY_WEB_CAPTURE_PATTERN.exec(lines[i]);
      if (match) {
        violations.push({
          rule: RULE_NO_LEGACY_WEB_CAPTURE,
          file: rel,
          line: i + 1,
          message: `forbidden legacy web capture token '${match[0]}' in production Rust code`,
        });
      }
    }
  }

  for (const scope of ["frontend/src", "builtin-assets/adapters"]) {
    const absScope = path.join(rootDir, scope);
    const files = walkFilesMatching(absScope, (_full, name) =>
      scope === "frontend/src"
        ? /\.(ts|tsx|js|jsx|mjs|cjs)$/.test(name)
        : /\.(json|js|mjs|cjs|ts)$/.test(name),
    );
    for (const file of files.sort()) {
      const rel = toPosix(path.relative(rootDir, file));
      const base = path.basename(file);
      if (
        scope === "frontend/src" &&
        (/\.(test|spec)\.(ts|tsx|js|jsx)$/.test(base) ||
          rel.includes("/__tests__/") ||
          rel.includes("/tests/"))
      ) {
        continue;
      }
      if (scope === "builtin-assets/adapters" && base === "conversation-adapter-package.json") {
        continue;
      }
      scanned += 1;
      const raw = fs.readFileSync(file, "utf8");
      const code = base.endsWith(".json") ? raw : maskJsCommentsKeepStrings(raw);
      const lines = code.split("\n");
      for (let i = 0; i < lines.length; i += 1) {
        const match = LEGACY_WEB_CAPTURE_PATTERN.exec(lines[i]);
        if (match) {
          violations.push({
            rule: RULE_NO_LEGACY_WEB_CAPTURE,
            file: rel,
            line: i + 1,
            message: `forbidden legacy web capture token '${match[0]}' in ${scope}`,
          });
        }
      }
    }
  }

  return scanned;
}

function checkCompanionManifestNoContentScripts(rootDir, violations) {
  let scanned = 0;
  for (const rel of [
    "extensions/web-companion/manifest.json",
    "extensions/web-companion/dist/manifest.json",
  ]) {
    const abs = path.join(rootDir, rel);
    if (!fs.existsSync(abs)) continue;
    scanned += 1;
    let parsed;
    try {
      parsed = JSON.parse(fs.readFileSync(abs, "utf8"));
    } catch (error) {
      violations.push({
        rule: RULE_NO_COMPANION_CONTENT_SCRIPTS,
        file: rel,
        line: 1,
        message: `companion manifest is invalid JSON: ${error instanceof Error ? error.message : String(error)}`,
      });
      continue;
    }
    if ("content_scripts" in parsed) {
      violations.push({
        rule: RULE_NO_COMPANION_CONTENT_SCRIPTS,
        file: rel,
        line: 1,
        message: "companion manifest must never declare content_scripts (zero AI-site DOM injection)",
      });
    }
    if ("web_accessible_resources" in parsed) {
      violations.push({
        rule: RULE_NO_COMPANION_CONTENT_SCRIPTS,
        file: rel,
        line: 1,
        message: "companion manifest must never declare web_accessible_resources",
      });
    }
    if (Array.isArray(parsed.permissions) && parsed.permissions.includes("scripting")) {
      violations.push({
        rule: RULE_NO_COMPANION_CONTENT_SCRIPTS,
        file: rel,
        line: 1,
        message: "companion manifest must never request chrome.scripting permission",
      });
    }
  }
  return scanned;
}

export function checkPluginArchitectureGuards(
  rootDir = process.cwd(),
  { requireScopesExist = false } = {},
) {
  const resolvedRoot = path.resolve(rootDir);
  const violations = [];

  if (requireScopesExist) {
    for (const relScope of PLUGIN_BLOCKING_HTTP_SCOPES) {
      if (!fs.existsSync(path.join(resolvedRoot, relScope))) {
        violations.push({
          rule: RULE_DEAD_GUARD_SCOPE,
          file: relScope,
          line: 1,
          message: `configured guard scope '${relScope}' does not exist; update PLUGIN_BLOCKING_HTTP_SCOPES in scripts/check-plugin-architecture-guards.mjs`,
        });
      }
    }
  }

  const blockingScanned = checkBlockingHttp(resolvedRoot, violations);
  const embeddedScanned = checkEmbeddedPluginAssets(resolvedRoot, violations);
  const adapterFilesScanned = checkAdapterSdkIsolation(resolvedRoot, violations);
  const legacyCaptureScanned = checkLegacyWebCaptureRegression(resolvedRoot, violations);
  const companionManifestsScanned = checkCompanionManifestNoContentScripts(resolvedRoot, violations);

  return {
    violations,
    stats: {
      blockingScanned,
      embeddedScanned,
      adapterFilesScanned,
      legacyCaptureScanned,
      companionManifestsScanned,
    },
  };
}

export function formatViolation(v) {
  return `${v.file}:${v.line} [${v.rule}] ${v.message}`;
}

const isDirectExecution =
  process.argv[1] &&
  fileURLToPath(import.meta.url) === path.resolve(process.argv[1]);

if (isDirectExecution) {
  const targetRoot = process.argv[2] ? path.resolve(process.argv[2]) : process.cwd();
  const { violations, stats } = checkPluginArchitectureGuards(targetRoot, {
    requireScopesExist: true,
  });
  if (violations.length > 0) {
    console.error(`Plugin architecture guard failed (${violations.length} violation(s)):`);
    for (const v of violations) {
      console.error(`  ${formatViolation(v)}`);
    }
    process.exit(1);
  }
  console.log(
    `Plugin architecture guards passed (blocking-scope Rust: ${stats.blockingScanned}, embedding-scan Rust: ${stats.embeddedScanned}, adapter JS: ${stats.adapterFilesScanned}, legacy-capture scan: ${stats.legacyCaptureScanned}, companion manifests: ${stats.companionManifestsScanned})`,
  );
}
