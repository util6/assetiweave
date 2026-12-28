#!/usr/bin/env node

import crypto from "node:crypto";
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
export const RULE_CLEANING_NO_HOST_IO = "cleaning-no-host-io";
export const RULE_LAYER_BOUNDARY = "adapter-layer-unidirectional-boundary";
export const RULE_NO_FORBIDDEN_RUNTIME_PRIMITIVES = "no-forbidden-adapter-runtime-primitives";
export const RULE_SINGLE_SOURCE_OF_TRUTH = "adapter-single-source-of-truth";
export const RULE_NO_BARREL_SHELL = "no-passthrough-barrel-shell";
export const RULE_NO_DUPLICATE_DRIVER_HELPER = "no-duplicate-driver-helper";
export const RULE_ADE_ATTRIBUTION_REDLINE = "ade-attribution-redline";
export const RULE_NO_LEGACY_WEB_CAPTURE = "no-legacy-web-capture-regression";
export const RULE_NO_COMPANION_CONTENT_SCRIPTS = "no-companion-ai-content-scripts";
export const RULE_NO_DRIVER_HORIZONTAL_LAYERS = "no-driver-horizontal-layer-dirs";
export const RULE_CLEANING_PASS_HYGIENE = "cleaning-pass-hygiene";
export const RULE_EMBEDDED_JS_DEV_PROFILE = "embedded-js-dev-profile-safety";
export const RULE_RQUICKJS_DROP_ORDER = "rquickjs-struct-drop-order";
export const RULE_NO_UNBOUNDED_ADAPTER_BUFFERING = "no-unbounded-adapter-buffering";
export const RULE_DEAD_GUARD_SCOPE = "dead-guard-scope";

const FORBIDDEN_DRIVER_HORIZONTAL_DIRS = new Set([
  "domain",
  "lib",
  "raw",
  "store",
  "infra",
  "service",
]);

const CONTRACT_ENTRYPOINTS = new Set([
  "probe",
  "listSessions",
  "readSession",
  "beforeClean",
  "afterClean",
]);

const ALLOWED_BARREL_ENTRY_FILENAMES = new Set([
  "index.mjs",
  "index.js",
  "driver.mjs",
  "wrapper.mjs",
  "pipeline.mjs",
  "reproject.mjs",
  "shell-projector.mjs",
]);

const FORBIDDEN_UI_MANIFEST_FIELDS = new Set([
  "renderer_script",
  "ui_bundle",
  "component",
  "html",
  "custom_renderer",
]);

const DUPLICATE_FILE_MIN_BYTES = 100;

/**
 * Shrinking-only ratchet for pre-existing T03–T07 self-contained driver helper names.
 * Drivers cannot import across driver boundaries or into `cleaning/` internals; any
 * NEW duplicate helper name (including `executionTextValue` / `emitProgress`) fails hard.
 */
export const LEGACY_DUPLICATE_DRIVER_HELPER_RATCHET = new Set([
  "accumulateTurnUsage",
  "anchorHostTurn",
  "anchorText",
  "basenameOf",
  "buildAbsorbedProtocolPart",
  "buildPromptEnvelopePart",
  "buildSessionsFromFile",
  "claimedSetFrom",
  "classifyPromptText",
  "collapseWhitespace",
  "collectJsonlFiles",
  "compactObject",
  "convergePlanChecklistParts",
  "detectClientFlavor",
  "dirnameOf",
  "displayTurns",
  "dispositionFor",
  "executionKindForTool",
  "extractReasoningText",
  "fileVersionToken",
  "getRememberedSource",
  "hasSubstantiveTurnOutput",
  "inferProjectPath",
  "innerTagText",
  "isAbsolutePath",
  "isAgentToolNotificationText",
  "isDefaultNativeScope",
  "isExplicitT3StateSource",
  "isInternalExecutionPath",
  "isNativeFileClaimed",
  "isPromptEnvelopePart",
  "isSubagentSessionPath",
  "isSubstantiveOutput",
  "joinPath",
  "linkChildrenToAnchors",
  "listNativeSessions",
  "matchWireRule",
  "metadata",
  "nestedStringField",
  "normalizedTitleSet",
  "parseJson",
  "parseJsonValue",
  "parseJsonl",
  "parseMetadataObject",
  "parseTagAttrs",
  "pick",
  "promptEnvelopePart",
  "quoteIdent",
  "readJsonFile",
  "readNativeSession",
  "readNativeSessionBundle",
  "readNativeSessions",
  "readStableJsonlLines",
  "reasoningPart",
  "rememberActiveSource",
  "rememberSource",
  "resolveCandidateNativeRoots",
  "resolveCandidateRoots",
  "resolvePrompt",
  "resolveT3StateRoot",
  "safeListDir",
  "safeStat",
  "sanitizeSessionShortTitle",
  "sessionRows",
  "sessionVersionToken",
  "sharesChecklistIdentity",
  "smallMetadata",
  "sourceExecutionId",
  "stripChecklistInternalMeta",
  "stripSubagentPrefixForWrapper",
  "stripTagsBySet",
  "subagentAnchorPart",
  "subagentExternalId",
  "subagentPurpose",
  "summarizeChildSession",
  "summarizeReport",
  "tableColumns",
  "textPart",
  "tokenCount",
  "toolResultPart",
  "toolText",
  "turnHasAnswer",
  "updateChecklistLabel",
  "updateSubagentAnchor",
]);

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
export function stripCommentsAndCfgTestKeepStrings(source) {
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
    if (!rest.startsWith("cleaning/") && !rest.startsWith("wrappers/")) {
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

function stripExtensionRegexes(source) {
  return source.replace(/\/[^/\n]*sqlite\|sqlite3\|db[^/\n]*\/[a-z]*/gi, "");
}

function checkAdapterSdkIsolation(rootDir, violations) {
  const adaptersRoot = path.join(rootDir, "builtin-assets/adapters");
  if (!fs.existsSync(adaptersRoot)) return 0;

  const cleaningRoot = path.resolve(adaptersRoot, "cleaning");
  const wrappersRoot = path.resolve(adaptersRoot, "wrappers");
  const driversRoot = path.resolve(adaptersRoot, "drivers");
  const packages = [];
  for (const entry of fs.readdirSync(adaptersRoot, { withFileTypes: true })) {
    if (!entry.isDirectory()) continue;
    if (entry.name === "cleaning") {
      packages.push({
        pkgDir: cleaningRoot,
        layer: "cleaning",
        allowWrapperImport: false,
        wrappersRoot,
        cleaningRoot,
        driversRoot,
      });
      continue;
    }
    if (entry.name === "common") continue;
    if (entry.name === "drivers" || entry.name === "wrappers") {
      const layerRoot = path.resolve(adaptersRoot, entry.name);
      for (const child of fs.readdirSync(layerRoot, { withFileTypes: true })) {
        if (!child.isDirectory()) continue;
        packages.push({
          pkgDir: path.resolve(layerRoot, child.name),
          layer: entry.name === "drivers" ? "driver" : "wrapper",
          allowWrapperImport: entry.name === "drivers",
          wrappersRoot,
          cleaningRoot,
          driversRoot,
        });
      }
      continue;
    }
    packages.push({
      pkgDir: path.resolve(adaptersRoot, entry.name),
      layer: "legacy",
      allowWrapperImport: false,
      wrappersRoot,
      cleaningRoot,
      driversRoot,
    });
  }

  let fileCount = 0;
  for (const pkg of packages) {
    const { pkgDir: adapterDir, layer } = pkg;
    const jsFiles = walkJsFiles(adapterDir);

    for (const file of jsFiles) {
      fileCount += 1;
      const raw = fs.readFileSync(file, "utf8");
      const code = stripJsCommentsPreserveLines(raw);
      const rel = toPosix(path.relative(rootDir, file));

      // 0. Cleaning layer must remain pure (zero host I/O calls).
      if (layer === "cleaning") {
        const hostIoRe = /\bhost\.(?:fs|sqlite|proto|http|exec|hash|path|progress|warn)\b/g;
        let hostMatch;
        while ((hostMatch = hostIoRe.exec(code)) !== null) {
          violations.push({
            rule: RULE_CLEANING_NO_HOST_IO,
            file: rel,
            line: lineNumberAt(raw, hostMatch.index),
            message: `cleaning layer must not invoke host I/O '${hostMatch[0]}'`,
          });
        }
      }

      // 1. Forbidden runtime primitives across ALL layers (embedded JS sandbox).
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

      const processEnvRe = /\bprocess\.env\b/g;
      while ((match = processEnvRe.exec(code)) !== null) {
        violations.push({
          rule: RULE_NO_FORBIDDEN_RUNTIME_PRIMITIVES,
          file: rel,
          line: lineNumberAt(raw, match.index),
          message: "adapter must not access process.env in embedded JS runtime",
        });
      }

      const childProcessRe = /\bchild_process\b/g;
      while ((match = childProcessRe.exec(code)) !== null) {
        violations.push({
          rule: RULE_NO_FORBIDDEN_RUNTIME_PRIMITIVES,
          file: rel,
          line: lineNumberAt(raw, match.index),
          message: "adapter must not reference child_process in embedded JS runtime",
        });
      }

      const codeWithoutExtRegexes = stripExtensionRegexes(code);
      const sqlite3Re = /\bsqlite3\b/g;
      while ((match = sqlite3Re.exec(codeWithoutExtRegexes)) !== null) {
        violations.push({
          rule: RULE_NO_FORBIDDEN_RUNTIME_PRIMITIVES,
          file: rel,
          line: lineNumberAt(raw, match.index),
          message: "adapter must not reference sqlite3 CLI/module in embedded JS runtime",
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
          pkg,
          rel,
          lineNumberAt(raw, match.index),
          violations,
        );
      }

      // 4. Static ESM import/export ... from "..."
      const staticEsmRe = /(?:^|\n)\s*(?:import|export)\s+(?:[^'"\n]*?\s+from\s+)?['"]([^'"]+)['"]/g;
      while ((match = staticEsmRe.exec(code)) !== null) {
        checkStaticSpecifier(
          match[1],
          file,
          pkg,
          rel,
          lineNumberAt(raw, match.index),
          violations,
        );
      }

      // 5. Non-entry pass-through barrel shell detection.
      const baseName = path.basename(file);
      if (!ALLOWED_BARREL_ENTRY_FILENAMES.has(baseName)) {
        const statements = code
          .split(/\r?\n/)
          .map((l) => l.trim())
          .filter((l) => l.length > 0);
        if (
          statements.length > 0 &&
          statements.every((l) => /^export\s+(?:\*|\{[^}]*\})\s+from\s+['"][^'"]+['"];?$/.test(l))
        ) {
          violations.push({
            rule: RULE_NO_BARREL_SHELL,
            file: rel,
            line: 1,
            message: "non-entry pass-through barrel file (only export ... from) is forbidden",
          });
        }
      }
    }
  }

  return fileCount;
}

function checkStaticSpecifier(specifier, file, pkg, rel, line, violations) {
  const { pkgDir: adapterDir, layer, allowWrapperImport, wrappersRoot, cleaningRoot, driversRoot } = pkg;
  if (specifier.startsWith("node:")) {
    violations.push({
      rule: RULE_NO_FORBIDDEN_RUNTIME_PRIMITIVES,
      file: rel,
      line,
      message: `adapter must not import Node built-in '${specifier}' in embedded JS runtime`,
    });
    return;
  }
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
    if (layer === "driver" && (resolved === cleaningRoot || resolved.startsWith(`${cleaningRoot}${path.sep}`))) {
      violations.push({
        rule: RULE_LAYER_BOUNDARY,
        file: rel,
        line,
        message: `driver must not import cleaning/ internal module: '${specifier}'`,
      });
      return;
    }
    if (
      layer === "driver" &&
      resolved.startsWith(`${driversRoot}${path.sep}`) &&
      resolved !== adapterDir &&
      !resolved.startsWith(`${adapterDir}${path.sep}`)
    ) {
      violations.push({
        rule: RULE_LAYER_BOUNDARY,
        file: rel,
        line,
        message: `driver must not import another driver module: '${specifier}'`,
      });
      return;
    }
    const inOwnPackage = resolved === adapterDir || resolved.startsWith(`${adapterDir}${path.sep}`);
    const inAllowedWrapper =
      allowWrapperImport && resolved.startsWith(`${wrappersRoot}${path.sep}`);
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

function checkSingleSourceOfTruth(rootDir, violations) {
  let scanned = 0;

  // 1. Zero generatedCopies in packaging scripts or adapter manifests/scripts.
  const pkgScript = path.join(rootDir, "scripts/conversation-adapter-packages.mjs");
  if (fs.existsSync(pkgScript)) {
    scanned += 1;
    const raw = fs.readFileSync(pkgScript, "utf8");
    const lines = raw.split(/\r?\n/);
    for (let i = 0; i < lines.length; i += 1) {
      if (/\bgeneratedCopies\b/.test(lines[i])) {
        violations.push({
          rule: RULE_SINGLE_SOURCE_OF_TRUTH,
          file: "scripts/conversation-adapter-packages.mjs",
          line: i + 1,
          message: "generatedCopies is retired; keep a single source of truth for cleaning/ and adapters",
        });
      }
    }
  }

  const adaptersRoot = path.join(rootDir, "builtin-assets/adapters");
  if (!fs.existsSync(adaptersRoot)) return scanned;

  // 2. Zero duplicated large files (>= 100 bytes) across adapter directories.
  const byHash = new Map();
  const adapterFiles = walkFilesMatching(adaptersRoot, () => true);
  for (const file of adapterFiles.sort()) {
    scanned += 1;
    const rel = toPosix(path.relative(rootDir, file));
    const buf = fs.readFileSync(file);
    if (/\.(json|js|mjs|cjs|ts)$/.test(file) && /\bgeneratedCopies\b/.test(buf.toString("utf8"))) {
      violations.push({
        rule: RULE_SINGLE_SOURCE_OF_TRUTH,
        file: rel,
        line: 1,
        message: "generatedCopies is forbidden inside builtin-assets/adapters/",
      });
    }
    if (buf.length < DUPLICATE_FILE_MIN_BYTES) continue;
    const hash = crypto.createHash("sha256").update(buf).digest("hex");
    const list = byHash.get(hash) ?? [];
    list.push({ rel, dir: path.dirname(rel) });
    byHash.set(hash, list);
  }
  for (const list of byHash.values()) {
    const distinctDirs = new Set(list.map((item) => item.dir));
    if (distinctDirs.size > 1) {
      violations.push({
        rule: RULE_SINGLE_SOURCE_OF_TRUTH,
        file: list[1].rel,
        line: 1,
        message: `duplicate file content across adapter directories (also at ${list[0].rel})`,
      });
    }
  }

  return scanned;
}

function checkDuplicateDriverHelpers(rootDir, violations, { checkRatchetStaleness = false } = {}) {
  const driversRoot = path.join(rootDir, "builtin-assets/adapters/drivers");
  if (!fs.existsSync(driversRoot)) return 0;

  const fnToDrivers = new Map();
  let scanned = 0;

  for (const entry of fs.readdirSync(driversRoot, { withFileTypes: true })) {
    if (!entry.isDirectory()) continue;
    const driverId = entry.name;
    const driverDir = path.join(driversRoot, driverId);
    for (const file of walkJsFiles(driverDir)) {
      scanned += 1;
      const raw = fs.readFileSync(file, "utf8");
      const code = stripJsCommentsPreserveLines(raw);
      const rel = toPosix(path.relative(rootDir, file));
      const fnRe = /^(?:export\s+)?(?:async\s+)?function\s+([A-Za-z_$][\w$]*)\s*\(/gm;
      let m;
      while ((m = fnRe.exec(code)) !== null) {
        const name = m[1];
        if (CONTRACT_ENTRYPOINTS.has(name)) continue;
        const drivers = fnToDrivers.get(name) ?? new Map();
        const locs = drivers.get(driverId) ?? [];
        locs.push({ rel, line: lineNumberAt(raw, m.index) });
        drivers.set(driverId, locs);
        fnToDrivers.set(name, drivers);
      }
    }
  }

  const activeDuplicates = new Set();
  for (const [name, drivers] of [...fnToDrivers.entries()].sort((a, b) => a[0].localeCompare(b[0]))) {
    if (drivers.size < 2) continue;
    activeDuplicates.add(name);
    if (LEGACY_DUPLICATE_DRIVER_HELPER_RATCHET.has(name)) continue;
    const driverList = [...drivers.keys()].sort().join(", ");
    const firstLoc = drivers.values().next().value[0];
    violations.push({
      rule: RULE_NO_DUPLICATE_DRIVER_HELPER,
      file: firstLoc.rel,
      line: firstLoc.line,
      message: `duplicate top-level helper function '${name}' defined across ${drivers.size} drivers (${driverList})`,
    });
  }

  if (checkRatchetStaleness) {
    for (const name of [...LEGACY_DUPLICATE_DRIVER_HELPER_RATCHET].sort()) {
      if (!activeDuplicates.has(name)) {
        violations.push({
          rule: RULE_NO_DUPLICATE_DRIVER_HELPER,
          file: "scripts/check-plugin-architecture-guards.mjs",
          line: 1,
          message: `stale LEGACY_DUPLICATE_DRIVER_HELPER_RATCHET entry '${name}' is no longer duplicated; remove it to shrink the ratchet`,
        });
      }
    }
  }

  return scanned;
}

function checkAdeAttributionAndRendererRedlines(rootDir, violations) {
  let scanned = 0;
  const adaptersRoot = path.join(rootDir, "builtin-assets/adapters");
  if (fs.existsSync(adaptersRoot)) {
    const manifestFiles = walkFilesMatching(
      adaptersRoot,
      (_full, name) => name === "conversation-adapter.json" || name === "conversation-adapter-package.json",
    );
    for (const file of manifestFiles.sort()) {
      scanned += 1;
      const rel = toPosix(path.relative(rootDir, file));
      const base = path.basename(file);
      let manifest;
      try {
        manifest = JSON.parse(fs.readFileSync(file, "utf8"));
      } catch {
        continue;
      }
      const inWrappers = rel.includes("/wrappers/");
      const inDrivers = rel.includes("/drivers/");

      if (base === "conversation-adapter.json") {
        if (manifest.kind === "wrapper") {
          if (!Array.isArray(manifest.wraps) || manifest.wraps.length === 0) {
            violations.push({
              rule: RULE_ADE_ATTRIBUTION_REDLINE,
              file: rel,
              line: 1,
              message: `wrapper manifest '${manifest.id ?? rel}' must declare non-empty wraps`,
            });
          } else if (manifest.wraps.includes(manifest.id) || manifest.wraps.includes("t3code")) {
            violations.push({
              rule: RULE_ADE_ATTRIBUTION_REDLINE,
              file: rel,
              line: 1,
              message: `wrapper manifest '${manifest.id ?? rel}' wraps must not target itself or 't3code'`,
            });
          }
          if (inDrivers) {
            violations.push({
              rule: RULE_ADE_ATTRIBUTION_REDLINE,
              file: rel,
              line: 1,
              message: "kind:'wrapper' manifest must live under wrappers/, not drivers/",
            });
          }
        } else {
          if (inWrappers) {
            violations.push({
              rule: RULE_ADE_ATTRIBUTION_REDLINE,
              file: rel,
              line: 1,
              message: "manifest under wrappers/ must declare kind: 'wrapper'",
            });
          }
          if (manifest.id === "t3code") {
            violations.push({
              rule: RULE_ADE_ATTRIBUTION_REDLINE,
              file: rel,
              line: 1,
              message: "non-wrapper manifest must never register id = 't3code'",
            });
          }
        }
        for (const field of FORBIDDEN_UI_MANIFEST_FIELDS) {
          if (field in manifest) {
            violations.push({
              rule: RULE_ADE_ATTRIBUTION_REDLINE,
              file: rel,
              line: 1,
              message: `renderer red-line: manifest must not declare '${field}'`,
            });
          }
        }
      } else if (base === "conversation-adapter-package.json") {
        if (!inWrappers && manifest.adapter_id === "t3code") {
          violations.push({
            rule: RULE_ADE_ATTRIBUTION_REDLINE,
            file: rel,
            line: 1,
            message: "non-wrapper package manifest must never register adapter_id = 't3code'",
          });
        }
      }
    }
  }

  const externalManifestRs = path.join(
    rootDir,
    "backend/conversations/src/adapters/runner/external_manifest.rs",
  );
  if (fs.existsSync(externalManifestRs)) {
    scanned += 1;
    const raw = fs.readFileSync(externalManifestRs, "utf8");
    if (!/RESERVED_WRAPPER_ADAPTER_IDS\s*:\s*&\[&str\]\s*=\s*&\[[^\]]*"t3code"/.test(raw)) {
      violations.push({
        rule: RULE_ADE_ATTRIBUTION_REDLINE,
        file: "backend/conversations/src/adapters/runner/external_manifest.rs",
        line: 1,
        message: "RESERVED_WRAPPER_ADAPTER_IDS must retain 't3code'",
      });
    }
  }

  return scanned;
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

function checkDriverHorizontalLayerDirs(rootDir, violations) {
  const driversDir = path.join(rootDir, "builtin-assets/adapters/drivers");
  if (!fs.existsSync(driversDir)) return 0;
  let scanned = 0;
  const walk = (dir) => {
    for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
      if (!entry.isDirectory()) continue;
      const full = path.join(dir, entry.name);
      scanned += 1;
      if (FORBIDDEN_DRIVER_HORIZONTAL_DIRS.has(entry.name)) {
        violations.push({
          rule: RULE_NO_DRIVER_HORIZONTAL_LAYERS,
          file: toPosix(path.relative(rootDir, full)),
          line: 1,
          message: `forbidden horizontal layer directory '${entry.name}/' inside driver; organize by business capability (e.g. bindings/, sources/, cards/, storage/, rollout/)`,
        });
      }
      walk(full);
    }
  };
  for (const entry of fs.readdirSync(driversDir, { withFileTypes: true })) {
    if (entry.isDirectory()) {
      walk(path.join(driversDir, entry.name));
    }
  }
  return scanned;
}

function checkCleaningPassHygiene(rootDir, violations) {
  const passesDir = path.join(rootDir, "builtin-assets/adapters/cleaning/passes");
  if (!fs.existsSync(passesDir)) return 0;
  let scanned = 0;
  const passEntries = fs.readdirSync(passesDir, { withFileTypes: true })
    .filter((entry) => entry.isFile() && /\.(mjs|js)$/.test(entry.name))
    .sort((a, b) => a.name.localeCompare(b.name));
  for (const entry of passEntries) {
    const full = path.join(passesDir, entry.name);
    const rel = toPosix(path.relative(rootDir, full));
    scanned += 1;
    if (/^\d+-/.test(entry.name)) {
      violations.push({
        rule: RULE_CLEANING_PASS_HYGIENE,
        file: rel,
        line: 1,
        message: `cleaning pass filename '${entry.name}' must not use a numeric prefix; declare ordering via PIPELINE_STEPS and { id, after, run }`,
      });
    }
    const raw = maskJsCommentsKeepStrings(fs.readFileSync(full, "utf8"));
    const lines = raw.split("\n");
    for (let i = 0; i < lines.length; i += 1) {
      const importMatch = /\b(?:import|export)\s+[\s\S]*?\bfrom\s+["'](\.[^"']+)["']/.exec(lines[i]);
      if (!importMatch) continue;
      const spec = importMatch[1];
      if (spec.startsWith("./") || spec.startsWith("../passes/")) {
        violations.push({
          rule: RULE_CLEANING_PASS_HYGIENE,
          file: rel,
          line: i + 1,
          message: `cleaning pass must not import another pass ('${spec}'); move shared helpers into cleaning/shared/`,
        });
      }
    }
  }
  return scanned;
}

function stripTomlComment(line) {
  let inSingle = false;
  let inDouble = false;
  for (let i = 0; i < line.length; i += 1) {
    const ch = line[i];
    if (ch === "\\" && inDouble) {
      i += 1;
      continue;
    }
    if (ch === "'" && !inDouble) inSingle = !inSingle;
    else if (ch === '"' && !inSingle) inDouble = !inDouble;
    else if (ch === "#" && !inSingle && !inDouble) return line.slice(0, i);
  }
  return line;
}

function checkEmbeddedJsDevProfile(rootDir, violations) {
  const cargoTomlPath = path.join(rootDir, "Cargo.toml");
  if (!fs.existsSync(cargoTomlPath)) return 0;
  const lines = fs.readFileSync(cargoTomlPath, "utf8").split("\n");
  const sections = new Map();
  let currentSection = null;

  for (let i = 0; i < lines.length; i += 1) {
    const cleaned = stripTomlComment(lines[i]).trim();
    if (!cleaned) continue;
    const headerMatch = /^\[([^\]]+)\]$/.exec(cleaned);
    if (headerMatch) {
      currentSection = headerMatch[1].trim();
      if (!sections.has(currentSection)) {
        sections.set(currentSection, { line: i + 1, entries: new Map() });
      }
      continue;
    }
    if (!currentSection) continue;
    const kvMatch = /^([A-Za-z0-9_-]+)\s*=\s*(.+)$/.exec(cleaned);
    if (kvMatch) {
      sections.get(currentSection).entries.set(kvMatch[1], {
        value: kvMatch[2].trim(),
        line: i + 1,
      });
    }
  }

  const findPackageSection = (pkg) => {
    for (const key of [
      `profile.dev.package.${pkg}`,
      `profile.dev.package."${pkg}"`,
      `profile.dev.package.'${pkg}'`,
    ]) {
      if (sections.has(key)) return sections.get(key);
    }
    return null;
  };

  for (const pkg of ["rquickjs-sys", "rquickjs-core", "zstd-sys"]) {
    const sec = findPackageSection(pkg);
    const optEntry = sec?.entries.get("opt-level");
    const optNum = optEntry && /^\d+$/.test(optEntry.value) ? Number(optEntry.value) : null;
    if (!sec || optNum === null || optNum < 2) {
      violations.push({
        rule: RULE_EMBEDDED_JS_DEV_PROFILE,
        file: "Cargo.toml",
        line: optEntry?.line ?? sec?.line ?? 1,
        message: `missing [profile.dev.package.${pkg}] opt-level = 2; unoptimized QuickJS/zstd causes tauri:dev adapter sync timeouts`,
      });
    }
  }

  const wildcard = findPackageSection("*");
  const wildcardDebug = wildcard?.entries.get("debug");
  if (wildcardDebug && (wildcardDebug.value === "false" || wildcardDebug.value === "0")) {
    violations.push({
      rule: RULE_EMBEDDED_JS_DEV_PROFILE,
      file: "Cargo.toml",
      line: wildcardDebug.line,
      message: `forbidden [profile.dev.package."*"] debug = ${wildcardDebug.value}; breaks macOS Apple ld sqlx-macros alignment (mis-aligned LINKEDIT string pool)`,
    });
  }
  return 1;
}

function extractRustStructs(code) {
  const structs = [];
  const headerRe = /\bstruct\s+([A-Za-z_][A-Za-z0-9_]*)(?:<[^>{}]*>)?\s*\{/g;
  let match;
  while ((match = headerRe.exec(code)) !== null) {
    const name = match[1];
    const openIdx = match.index + match[0].length - 1;
    let depth = 1;
    let i = openIdx + 1;
    while (i < code.length && depth > 0) {
      if (code[i] === "{") depth += 1;
      else if (code[i] === "}") depth -= 1;
      i += 1;
    }
    if (depth !== 0) continue;
    const body = code.slice(openIdx + 1, i - 1);
    const fields = [];
    let start = 0;
    let angle = 0;
    let paren = 0;
    let bracket = 0;
    let brace = 0;
    const pushField = (rawSegment, offset) => {
      const trimmed = rawSegment.trim();
      if (!trimmed) return;
      const withoutAttrs = trimmed.replace(/#\[[\s\S]*?\]\s*/g, "").trim();
      const fieldMatch = /^(?:pub(?:\([^)]*\))?\s+)?([A-Za-z_][A-Za-z0-9_]*)\s*:\s*([\s\S]+)$/.exec(withoutAttrs);
      if (fieldMatch) {
        fields.push({
          name: fieldMatch[1],
          type: fieldMatch[2].replace(/\s+/g, " ").trim(),
          line: lineNumberAt(code, openIdx + 1 + offset),
        });
      }
    };
    for (let j = 0; j < body.length; j += 1) {
      const ch = body[j];
      if (ch === "<") angle += 1;
      else if (ch === ">" && angle > 0) angle -= 1;
      else if (ch === "(") paren += 1;
      else if (ch === ")" && paren > 0) paren -= 1;
      else if (ch === "[") bracket += 1;
      else if (ch === "]" && bracket > 0) bracket -= 1;
      else if (ch === "{") brace += 1;
      else if (ch === "}" && brace > 0) brace -= 1;
      else if (ch === "," && angle === 0 && paren === 0 && bracket === 0 && brace === 0) {
        pushField(body.slice(start, j), start);
        start = j + 1;
      }
    }
    pushField(body.slice(start), start);
    structs.push({ name, line: lineNumberAt(code, match.index), fields });
  }
  return structs;
}

function checkRquickjsStructDropOrder(rootDir, violations) {
  const scopeDir = path.join(rootDir, "backend/conversations/src/adapters/runner/embedded_js");
  if (!fs.existsSync(scopeDir)) return 0;
  const runtimeTypeRe = /\b(?:rquickjs::)?(?:Async)?Runtime\b/;
  const contextTypeRe = /\b(?:rquickjs::)?(?:Async)?Context\b/;
  const persistentTypeRe = /\bPersistent\s*</;
  let scanned = 0;

  for (const file of walkRustFiles(scopeDir)) {
    if (isExplicitlyTestOnlyRustFile(rootDir, file)) continue;
    scanned += 1;
    const raw = fs.readFileSync(file, "utf8");
    const code = maskRustNonCode(stripTestOnlyItems(raw));
    const structs = extractRustStructs(code);
    const persistentHolders = new Set();
    for (const s of structs) {
      if (s.fields.some((f) => persistentTypeRe.test(f.type))) {
        persistentHolders.add(s.name);
      }
    }
    const holdsPersistentType = (typeStr) => {
      if (persistentTypeRe.test(typeStr)) return true;
      for (const holder of persistentHolders) {
        if (new RegExp(`\\b${holder}\\b`).test(typeStr)) return true;
      }
      return false;
    };

    const rel = toPosix(path.relative(rootDir, file));
    for (const s of structs) {
      const runtimeIndices = [];
      const contextIndices = [];
      const persistentIndices = [];
      s.fields.forEach((f, idx) => {
        if (runtimeTypeRe.test(f.type)) runtimeIndices.push(idx);
        else if (contextTypeRe.test(f.type)) contextIndices.push(idx);
        else if (holdsPersistentType(f.type)) persistentIndices.push(idx);
      });
      if (runtimeIndices.length === 0) continue;

      const firstRuntimeIdx = runtimeIndices[0];
      const firstContextIdx = contextIndices.length > 0 ? contextIndices[0] : Infinity;
      const badContext = contextIndices.find((idx) => idx > firstRuntimeIdx);
      const badPersistent = persistentIndices.find(
        (idx) => idx > firstContextIdx || idx > firstRuntimeIdx,
      );
      if (badContext !== undefined || badPersistent !== undefined) {
        const offender = s.fields[badPersistent ?? badContext];
        violations.push({
          rule: RULE_RQUICKJS_DROP_ORDER,
          file: rel,
          line: offender?.line ?? s.line,
          message: `struct '${s.name}' violates rquickjs drop order (field '${offender?.name ?? "?"}'); Rust drops struct fields in declaration order: declare all Persistent<...> handles before Context and declare Runtime strictly last to prevent JS_FreeRuntime SIGABRT`,
        });
      }
    }
  }
  return scanned;
}

function checkUnboundedAdapterBuffering(rootDir, violations) {
  const scopes = [
    "builtin-assets/adapters/drivers",
    "builtin-assets/adapters/wrappers",
  ];
  let scanned = 0;
  const queryCallRe = /\b(?:host\.sqlite\.query|queryAll)\s*\(([\s\S]{0,400}?)\)/g;
  const heavyTableRe = /\bFROM\s+["'`]?(?:part|message|steps|session_part|session_message)\b/i;

  for (const scope of scopes) {
    const absScope = path.join(rootDir, scope);
    for (const file of walkFilesMatching(absScope, (_full, name) => name.endsWith(".mjs")).sort()) {
      scanned += 1;
      const rel = toPosix(path.relative(rootDir, file));
      const masked = maskJsCommentsKeepStrings(fs.readFileSync(file, "utf8"));
      const lines = masked.split("\n");

      for (let i = 0; i < lines.length; i += 1) {
        if (/\bhost\.fs\.decompressZstd\s*\(/.test(lines[i])) {
          violations.push({
            rule: RULE_NO_UNBOUNDED_ADAPTER_BUFFERING,
            file: rel,
            line: i + 1,
            message: "avoid full-file host.fs.decompressZstd(); stream .jsonl.zst line-by-line via host.fs.forEachJsonlLine() to stay under the 128 MiB QuickJS heap cap",
          });
        }
        if (/\bhost\.fs\.readText\s*\([^)]*\)\s*\.split\s*\(/.test(lines[i])) {
          violations.push({
            rule: RULE_NO_UNBOUNDED_ADAPTER_BUFFERING,
            file: rel,
            line: i + 1,
            message: "avoid buffering whole files via host.fs.readText(...).split(); use host.fs.forEachJsonlLine() with early return false",
          });
        }
      }

      queryCallRe.lastIndex = 0;
      let match;
      while ((match = queryCallRe.exec(masked)) !== null) {
        const inner = match[1];
        if (heavyTableRe.test(inner) && !/\bLIMIT\s+1\b/i.test(inner)) {
          violations.push({
            rule: RULE_NO_UNBOUNDED_ADAPTER_BUFFERING,
            file: rel,
            line: lineNumberAt(masked, match.index),
            message: "avoid buffering high-cardinality body table via query/queryAll; use host.sqlite.forEachRow() with SQL filtering and LENGTH() guards",
          });
        }
      }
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
  const singleSourceScanned = checkSingleSourceOfTruth(resolvedRoot, violations);
  const duplicateHelpersScanned = checkDuplicateDriverHelpers(resolvedRoot, violations, {
    checkRatchetStaleness: requireScopesExist,
  });
  const adeManifestsScanned = checkAdeAttributionAndRendererRedlines(resolvedRoot, violations);
  const legacyCaptureScanned = checkLegacyWebCaptureRegression(resolvedRoot, violations);
  const companionManifestsScanned = checkCompanionManifestNoContentScripts(resolvedRoot, violations);
  const driverDirsScanned = checkDriverHorizontalLayerDirs(resolvedRoot, violations);
  const cleaningPassesScanned = checkCleaningPassHygiene(resolvedRoot, violations);
  const devProfileScanned = checkEmbeddedJsDevProfile(resolvedRoot, violations);
  const rquickjsDropScanned = checkRquickjsStructDropOrder(resolvedRoot, violations);
  const adapterBufferingScanned = checkUnboundedAdapterBuffering(resolvedRoot, violations);

  return {
    violations,
    stats: {
      blockingScanned,
      embeddedScanned,
      adapterFilesScanned,
      singleSourceScanned,
      duplicateHelpersScanned,
      adeManifestsScanned,
      legacyCaptureScanned,
      companionManifestsScanned,
      driverDirsScanned,
      cleaningPassesScanned,
      devProfileScanned,
      rquickjsDropScanned,
      adapterBufferingScanned,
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
