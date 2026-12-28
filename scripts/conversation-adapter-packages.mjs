import { spawnSync } from "node:child_process";
import crypto from "node:crypto";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { pathToFileURL } from "node:url";

const root = path.resolve(import.meta.dirname, "..");
const catalogRoot = path.join(root, "builtin-assets");
const adaptersRoot = path.join(catalogRoot, "adapters");
const cleaningRoot = path.join(adaptersRoot, "cleaning");
const wrappersRoot = path.join(adaptersRoot, "wrappers");
const driversRoot = path.join(adaptersRoot, "drivers");
const indexPath = path.join(catalogRoot, "index.json");
const legacyCatalogPath = path.join(catalogRoot, "catalog.json");
const outputRoot = path.join(root, "target", "conversation-adapter-packages");
const LINE_LIMIT_HARD = 1000;
const TEMPORARY_LINE_LIMIT_EXEMPTIONS = {};
const IGNORED_PACKAGE_FILES = new Set([".DS_Store", "Thumbs.db", "desktop.ini"]);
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
const FORBIDDEN_LEGACY_ADAPTER_DIRS = [
  "common",
  "antigravity",
  "chatgpt-web",
  "claude-code",
  "codebuddy",
  "codex",
  "doubao-web",
  "gemini-web",
  "opencode",
  "qwen-web",
  "zcode",
];
const crc32Table = Array.from({ length: 256 }, (_, index) => {
  let value = index;
  for (let bit = 0; bit < 8; bit += 1) {
    value = (value & 1) === 1 ? 0xedb88320 ^ (value >>> 1) : value >>> 1;
  }
  return value >>> 0;
});

/**
 * 受控图标池：与前端 `ConversationCardKindRegistry.tsx` 的 `iconHints` 键一一对应。
 */
export const CONTROLLED_CARD_ICON_HINTS = new Set([
  "accordion",
  "book-open",
  "brain",
  "code",
  "command",
  "diff",
  "eye",
  "file-change",
  "result",
  "skill",
  "subagent",
  "subagent-tree",
  "subagent_tree",
  "terminal",
  "tool",
]);

/** Answer 属轮次固定骨架：适配器声明它就是重复定义骨架。 */
const ANSWER_SEMANTIC_ROLE = "answer";

const DEFAULT_PLUGINS_REPO = "util6/assetiweave-plugins";
const DEFAULT_RELEASE_TAG = "conversation-adapter-packages-main";

function readFlagValue(argv, name) {
  const prefix = `${name}=`;
  for (let index = 0; index < argv.length; index += 1) {
    const arg = argv[index];
    if (arg === name) {
      const next = argv[index + 1];
      assert(next && !next.startsWith("--"), `missing value for ${name}`);
      return next;
    }
    if (arg.startsWith(prefix)) {
      return arg.slice(prefix.length);
    }
  }
  return null;
}

export function buildReleaseArtifactUrl(
  packageId,
  version,
  { repo = DEFAULT_PLUGINS_REPO, tag = DEFAULT_RELEASE_TAG } = {},
) {
  return `https://github.com/${repo}/releases/download/${tag}/${packageId}-${version}-universal.zip`;
}

export function runCli(argv = process.argv) {
  const command = argv[2] ?? "check";
  const update = argv.includes("--update");
  const rewriteAllUrls = argv.includes("--rewrite-all-urls");
  const releaseOptions = {
    repo: readFlagValue(argv, "--repo") ?? process.env.ASSETIWEAVE_PLUGINS_REPO ?? DEFAULT_PLUGINS_REPO,
    tag: readFlagValue(argv, "--tag") ?? process.env.ASSETIWEAVE_PLUGINS_RELEASE_TAG ?? DEFAULT_RELEASE_TAG,
  };
  if (!["check", "build"].includes(command)) {
    throw new Error(
      "usage: node scripts/conversation-adapter-packages.mjs <check|build> [--update] [--repo <owner/repo>] [--tag <tag>] [--rewrite-all-urls]",
    );
  }

  assertCanonicalAssetLayout();
  const allMjsFiles = [];
  allMjsFiles.push(...validateCleaningLayer());
  const { wrapperCount, mjsFiles: wrapperMjsFiles } = validateWrappersLayer();
  allMjsFiles.push(...wrapperMjsFiles);

  const index = readJson(indexPath);
  const legacyCatalog = readJson(legacyCatalogPath);
  assert(index.schema_version === 2, "Catalog v2 index schema_version must be 2");
  assert(Array.isArray(index.packages) && index.packages.length > 0, "Catalog v2 index packages are required");

  if (command === "build") {
    fs.rmSync(outputRoot, { force: true, recursive: true });
    fs.mkdirSync(outputRoot, { recursive: true });
  }

  const seenPackageVersions = new Set();
  const cardKindEntries = [];
  const driverDirNames = listSubdirectories(driversRoot);
  const catalogAdapterIds = new Set();

  for (const packageIndex of index.packages) {
    validatePackageId(packageIndex.package_id);
    const historyPath = resolveCatalogPath(packageIndex.history_url);
    const history = readJson(historyPath);
    assert(history.schema_version === 2, `history schema_version must be 2: ${packageIndex.package_id}`);
    assert(history.package_id === packageIndex.package_id, `history package_id mismatch: ${packageIndex.package_id}`);
    assert(Array.isArray(history.releases) && history.releases.length > 0, `history releases are required: ${packageIndex.package_id}`);
    catalogAdapterIds.add(history.adapter_id);

    const adapterDir = driverDirectoryForId(history.adapter_id);
    const driverGuard = assertGuardedAdapterArchitecture(history.adapter_id, adapterDir, { layer: "driver" });
    allMjsFiles.push(...driverGuard.mjsFiles);
    const packageManifestPath = path.join(adapterDir, history.package_manifest_file ?? "conversation-adapter-package.json");
    const adapterManifestPath = path.join(adapterDir, history.adapter_manifest_file ?? "conversation-adapter.json");
    const packageManifest = readJson(packageManifestPath);
    const adapterManifest = readJson(adapterManifestPath);
    assert(packageManifest.package_id === history.package_id, `package manifest id mismatch: ${history.package_id}`);
    assert(adapterManifest.id === history.adapter_id, `adapter manifest id mismatch: ${history.package_id}`);
    assert(adapterManifest.kind !== "wrapper", `wrapper manifest must live under wrappers/, not drivers/: ${history.adapter_id}`);
    assert(adapterManifest.id !== "t3code" && packageManifest.adapter_id !== "t3code",
      `ADE attribution red-line: driver manifest must never register adapter_id="t3code"`);
    assertNoForbiddenUiFields(adapterManifest, `drivers/${history.adapter_id}/conversation-adapter.json`);
    cardKindEntries.push(...cardKindDeclarations(history.adapter_id, adapterManifest.card_kinds ?? []));
    assert(adapterManifest.version === packageManifest.version, `adapter/package version mismatch: ${history.package_id}`);
    assert(packageManifest.adapter_manifest === path.basename(adapterManifestPath), `adapter manifest path mismatch: ${history.package_id}`);
    assert(packageManifest.runtime?.protocol === "embedded-js", `unsupported runtime protocol: ${history.package_id} (expected embedded-js)`);
    assert(adapterManifest.runtime?.type === "embedded_js", `unsupported adapter runtime type: ${history.package_id} (expected embedded_js)`);
    assertVersion(packageManifest.version, `package manifest version: ${history.package_id}`);
    assertVersion(packageManifest.min_core_version, `minimum Core version: ${history.package_id}`);

    let release = history.releases.find((candidate) => candidate.version === packageManifest.version);
    if (!release && update) {
      release = releaseFromPackageManifest(history, packageManifest, releaseOptions);
      history.releases.unshift(release);
    }
    assert(release, `history is missing active package version: ${history.package_id}@${packageManifest.version}`);
    if (update) {
      packageIndex.stable_version = release.version;
      release.runtime_protocol = packageManifest.runtime.protocol;
      release.core_compatibility = `>=${packageManifest.min_core_version}, <1.0.0`;
      release.source = {
        type: "github",
        url: `https://github.com/util6/assetiweave/tree/main/builtin-assets/adapters/drivers/${history.adapter_id}`,
      };
      release.artifact_url = buildReleaseArtifactUrl(history.package_id, release.version, releaseOptions);
      if (rewriteAllUrls) {
        for (const entry of history.releases) {
          entry.artifact_url = buildReleaseArtifactUrl(history.package_id, entry.version, releaseOptions);
        }
      }
    }
    assert(packageIndex.stable_version === release.version || packageIndex.beta_version === release.version,
      `index does not reference active package version: ${history.package_id}@${release.version}`);
    assert(release.runtime_protocol === packageManifest.runtime.protocol, `history runtime protocol mismatch: ${history.package_id}`);
    assert(typeof release.core_compatibility === "string" && release.core_compatibility.trim(),
      `Core compatibility is required: ${history.package_id}@${release.version}`);
    const immutableKey = `${history.package_id}@${release.version}`;
    assert(!seenPackageVersions.has(immutableKey), `duplicate immutable package version: ${immutableKey}`);
    seenPackageVersions.add(immutableKey);

    const contentHash = hashDirectory(adapterDir);
    const adapterContentHash = computeAdapterContentHash(adapterDir, adapterManifestPath, adapterManifest);
    const legacyItem = legacyCatalog.items.find((item) => item.id === history.package_id);
    assert(legacyItem, `legacy compatibility catalog is missing ${history.package_id}`);
    if (update) {
      legacyItem.version = packageManifest.version;
      legacyItem.expected_package_hash = contentHash;
      legacyItem.expected_content_hash = adapterContentHash;
      legacyItem.source = {
        type: "github",
        url: `https://github.com/util6/assetiweave/tree/main/builtin-assets/adapters/drivers/${history.adapter_id}`,
      };
      if (Array.isArray(legacyItem.tags)) {
        legacyItem.tags = legacyItem.tags.map((tag) => (tag === "node" ? "embedded-js" : tag));
      }
    } else {
      assert(legacyItem.expected_package_hash === contentHash,
        `package content hash mismatch: ${history.package_id}; run pnpm conversation-adapters:build --update`);
      if (legacyItem.expected_content_hash) {
        assert(legacyItem.expected_content_hash === adapterContentHash,
          `adapter content hash mismatch: ${history.package_id}; run pnpm conversation-adapters:build --update`);
      }
      assert(legacyItem.source?.url?.endsWith(`/builtin-assets/adapters/drivers/${history.adapter_id}`),
        `catalog source url must point to drivers/${history.adapter_id}: ${history.package_id}`);
    }

    const artifactName = `${history.package_id}-${release.version}-universal.zip`;
    assert(release.artifact_url.endsWith(`/${artifactName}`), `artifact filename mismatch: ${immutableKey}`);
    const artifactPath = command === "build"
      ? path.join(outputRoot, artifactName)
      : path.join(fs.mkdtempSync(path.join(os.tmpdir(), "assetiweave-adapter-artifact-")), artifactName);
    buildZip(adapterDir, artifactPath);
    const artifactBytes = fs.readFileSync(artifactPath);
    const artifactHash = sha256(artifactBytes);
    if (command === "build") {
      fs.writeFileSync(`${artifactPath}.sha256`, `${artifactHash}  ${artifactName}\n`);
    }
    if (update) {
      release.artifact_sha256 = artifactHash;
      release.artifact_size = artifactBytes.length;
    } else {
      assert(release.artifact_sha256 === artifactHash,
        `artifact hash mismatch: ${immutableKey}; run pnpm conversation-adapters:build --update`);
      assert(release.artifact_size === artifactBytes.length,
        `artifact size mismatch: ${immutableKey}; run pnpm conversation-adapters:build --update`);
    }
    if (command === "check") {
      fs.rmSync(path.dirname(artifactPath), { force: true, recursive: true });
    }
    if (update) {
      writeJson(historyPath, history);
    }
  }

  for (const dirName of driverDirNames) {
    assert(catalogAdapterIds.has(dirName), `driver directory is missing from catalog index.json: drivers/${dirName}`);
  }

  assertCardKindNamingConsistency(cardKindEntries);

  assertAdapterEsmSyntax(allMjsFiles, {
    validateCleaningPipelinePath: path.join(cleaningRoot, "pipeline.mjs"),
  });

  if (update) {
    index.updated_at = `${new Date().toISOString().slice(0, 10)}T00:00:00Z`;
    legacyCatalog.updated_at = index.updated_at;
    writeJson(indexPath, index);
    writeJson(legacyCatalogPath, legacyCatalog);
  }

  const verb = command === "build" ? "built" : "checked";
  console.log(`${verb} ${index.packages.length} drivers, ${wrapperCount} wrappers, and cleaning core${update ? " and updated hashes" : ""}`);
}

function validateCleaningLayer() {
  assert(fs.existsSync(cleaningRoot) && fs.statSync(cleaningRoot).isDirectory(),
    "missing builtin-assets/adapters/cleaning directory");
  const pkgPath = path.join(cleaningRoot, "cleaning-package.json");
  assert(fs.existsSync(pkgPath) && fs.statSync(pkgPath).isFile(),
    "missing builtin-assets/adapters/cleaning/cleaning-package.json");
  const pkg = readJson(pkgPath);
  assert(pkg.kind === "cleaning_core", "cleaning-package.json kind must be cleaning_core");
  assert(pkg.entry && fs.existsSync(path.join(cleaningRoot, pkg.entry)),
    `cleaning entry file not found: ${pkg.entry}`);
  const result = assertGuardedAdapterArchitecture("cleaning", cleaningRoot, { layer: "cleaning" });
  return result.mjsFiles;
}

function validateWrappersLayer() {
  assert(fs.existsSync(wrappersRoot) && fs.statSync(wrappersRoot).isDirectory(),
    "missing builtin-assets/adapters/wrappers directory");
  const wrapperDirs = listSubdirectories(wrappersRoot);
  assert(wrapperDirs.length > 0, "no wrapper plugins found under builtin-assets/adapters/wrappers");
  const mjsFiles = [];
  for (const wrapperId of wrapperDirs) {
    const dir = path.join(wrappersRoot, wrapperId);
    const pkg = readJson(path.join(dir, "conversation-adapter-package.json"));
    const manifest = readJson(path.join(dir, "conversation-adapter.json"));
    assert(manifest.id === wrapperId, `wrapper manifest id mismatch: ${wrapperId}`);
    assert(manifest.kind === "wrapper", `wrapper manifest kind must be 'wrapper': ${wrapperId}`);
    assert(Array.isArray(manifest.wraps) && manifest.wraps.length > 0,
      `wrapper must declare non-empty wraps: ${wrapperId}`);
    assert(!manifest.wraps.includes(wrapperId) && !manifest.wraps.includes("t3code"),
      `wrapper wraps must not reference itself or ADE wrapper 't3code': ${wrapperId}`);
    assertNoForbiddenUiFields(manifest, `wrappers/${wrapperId}/conversation-adapter.json`);
    assert(manifest.runtime?.type === "embedded_js", `wrapper runtime.type must be embedded_js: ${wrapperId}`);
    assert(pkg.runtime?.protocol === "embedded-js", `wrapper package runtime.protocol must be embedded-js: ${wrapperId}`);
    const result = assertGuardedAdapterArchitecture(wrapperId, dir, { layer: "wrapper" });
    mjsFiles.push(...result.mjsFiles);
  }
  return { wrapperCount: wrapperDirs.length, mjsFiles };
}

function isAllowedMatchingWrapperTarget(driverId, targetPath) {
  const canonicalWrappers = path.resolve(wrappersRoot);
  if (!targetPath.startsWith(`${canonicalWrappers}${path.sep}`)) {
    return false;
  }
  const rel = path.relative(canonicalWrappers, targetPath).split(path.sep);
  const wrapperId = rel[0];
  if (!wrapperId) return false;
  const manifestPath = path.join(canonicalWrappers, wrapperId, "conversation-adapter.json");
  if (!fs.existsSync(manifestPath)) return false;
  try {
    const manifest = readJson(manifestPath);
    return manifest.kind === "wrapper" && Array.isArray(manifest.wraps) && manifest.wraps.includes(driverId);
  } catch {
    return false;
  }
}

function listSubdirectories(parent) {
  return fs.readdirSync(parent, { withFileTypes: true })
    .filter((entry) => entry.isDirectory())
    .map((entry) => entry.name)
    .sort((a, b) => a.localeCompare(b));
}

function driverDirectoryForId(adapterId) {
  const dir = path.join(driversRoot, adapterId);
  assert(fs.existsSync(dir) && fs.statSync(dir).isDirectory(),
    `driver directory does not exist: builtin-assets/adapters/drivers/${adapterId}`);
  return dir;
}

/**
 * 校验单个适配器的卡片声明，并归一化成可跨宿主比对的命名条目。
 */
export function cardKindDeclarations(adapterId, cardKinds) {
  assert(Array.isArray(cardKinds) && cardKinds.length > 0,
    `adapter ${adapterId} must declare at least one process card kind`);
  const namespace = `${adapterId}.`;
  const seen = new Set();
  const entries = [];
  for (const cardKind of cardKinds) {
    assert(cardKind && typeof cardKind === "object" && !Array.isArray(cardKind),
      `adapter ${adapterId} has a malformed card kind declaration`);
    const id = cardKind.id;
    assert(typeof id === "string" && id.startsWith(namespace),
      `adapter ${adapterId} card kind ${id} must use namespace "${namespace}"`);
    assert(!seen.has(id), `adapter ${adapterId} declares duplicate card kind ${id}`);
    seen.add(id);

    const semanticRole = typeof cardKind.semantic_role === "string" ? cardKind.semantic_role.trim() : "";
    assert(semanticRole.toLowerCase() !== ANSWER_SEMANTIC_ROLE && !/\.answer$/i.test(id),
      `adapter ${adapterId} must not declare the answer skeleton card kind ${id}: ${id}`);

    const label = typeof cardKind.label === "string" ? cardKind.label.trim() : "";
    assert(label && label.length <= 80 && !/[\u0000-\u001f\u007f]/.test(label),
      `adapter ${adapterId} card kind ${id} must declare a printable label of at most 80 bytes`);

    const labels = cardKind.labels;
    const zh = typeof labels?.zh === "string" ? labels.zh.trim() : "";
    const en = typeof labels?.en === "string" ? labels.en.trim() : "";
    assert(zh && en, `adapter ${adapterId} card kind ${id} must declare zh/en labels: ${id}`);

    const iconHint = typeof cardKind.icon_hint === "string" ? cardKind.icon_hint.trim() : "";
    assert(CONTROLLED_CARD_ICON_HINTS.has(iconHint),
      `adapter ${adapterId} card kind ${id} must declare a controlled icon_hint: ${id}`);

    entries.push({
      adapterId,
      cardId: id,
      semanticRole,
      renderer: String(cardKind.default_renderer ?? ""),
      zh,
      en,
      iconHint,
    });
  }
  return entries;
}

export function assertCardKindNamingConsistency(entries) {
  const byCard = new Map();
  const byRole = new Map();
  for (const entry of entries) {
    const cardKey = `${entry.semanticRole}|${entry.renderer}`;
    const knownCard = byCard.get(cardKey);
    if (!knownCard) {
      byCard.set(cardKey, entry);
    } else {
      assert(knownCard.zh === entry.zh,
        `semantic_role ${entry.semanticRole} 的中文名不一致: ${knownCard.cardId} (${knownCard.zh}) vs ${entry.cardId} (${entry.zh})`);
      assert(knownCard.en === entry.en,
        `semantic_role ${entry.semanticRole} 的英文名不一致: ${knownCard.cardId} (${knownCard.en}) vs ${entry.cardId} (${entry.en})`);
    }
    const knownRole = byRole.get(entry.semanticRole);
    if (!knownRole) {
      byRole.set(entry.semanticRole, entry);
    } else {
      assert(knownRole.iconHint === entry.iconHint,
        `semantic_role ${entry.semanticRole} 的图标不一致: ${knownRole.cardId} (${knownRole.iconHint}) vs ${entry.cardId} (${entry.iconHint})`);
    }
  }
  return byRole;
}

export function extractModuleSpecifiers(sourceText) {
  const withoutComments = stripComments(sourceText);
  const specifiers = [];
  const staticImportRe = /(?:^|\n)\s*(?:import|export)\s+(?:[^'"\n]*?\s+from\s+)?['"]([^'"]+)['"]/g;
  const dynamicCallRe = /(?:^|[^\w$.])(?:import|require)\s*\(\s*['"]([^'"]+)['"]\s*\)/g;
  let match;
  while ((match = staticImportRe.exec(withoutComments)) !== null) {
    specifiers.push(match[1]);
  }
  while ((match = dynamicCallRe.exec(withoutComments)) !== null) {
    specifiers.push(match[1]);
  }
  return specifiers;
}

const CREATE_REQUIRE_CALL_RE = /\bcreateRequire\b\s*\((?:[^()]|\([^()]*\))*\)(?:\s*\((?:[^()]|\([^()]*\))*\))?/;

export function findDynamicModuleCalls(sourceText) {
  const withoutComments = stripComments(sourceText);
  const envNames = [...withoutComments.matchAll(/\b(?:const|let|var)\s+([A-Za-z_$][\w$]*)\s*=\s*process\.env\b/g)]
    .map((match) => match[1]);
  const calls = [];
  const createRequireFindings = [];
  for (const line of withoutComments.split(/\r?\n/)) {
    if (!/\bcreateRequire\b/.test(line)) continue;
    const call = line.match(CREATE_REQUIRE_CALL_RE)?.[0].trim();
    createRequireFindings.push({
      expression: call ?? line.trim(),
      isCall: Boolean(call),
      viaEnv: /process\.env/.test(line),
    });
  }
  const reported = createRequireFindings.some((finding) => finding.isCall)
    ? createRequireFindings.filter((finding) => finding.isCall)
    : createRequireFindings;
  for (const { expression, viaEnv } of reported) {
    calls.push({ argument: expression, viaEnv, kind: "createRequire" });
  }
  const dynamicRe = /(?:^|[^\w$.])(?:require|import)\s*\(\s*([^)]*?)\s*\)/g;
  let match;
  while ((match = dynamicRe.exec(withoutComments)) !== null) {
    const argument = match[1].trim();
    if (/^['"][^'"]*['"]$/.test(argument)) continue;
    const viaEnv = /process\.env/.test(argument)
      || envNames.some((name) => new RegExp(`\\b${name.replace(/[$]/g, "\\$")}\\b`).test(argument));
    calls.push({ argument, viaEnv, kind: "require" });
  }
  return calls;
}

function stripComments(sourceText) {
  return String(sourceText ?? "")
    .replace(/\/\*[\s\S]*?\*\//g, "")
    .replace(/^\s*\/\/.*$/gm, "");
}

function assertNoForbiddenUiFields(manifest, label) {
  for (const field of FORBIDDEN_UI_MANIFEST_FIELDS) {
    assert(!(field in manifest), `renderer red-line: ${label} must not declare '${field}'`);
  }
}

function stripExtensionRegexes(sourceText) {
  return sourceText.replace(/\/[^/\n]*sqlite\|sqlite3\|db[^/\n]*\/[a-z]*/gi, "");
}

function isPassThroughBarrelFile(relativePath, sourceText) {
  const base = path.posix.basename(relativePath);
  if (ALLOWED_BARREL_ENTRY_FILENAMES.has(base)) return false;
  const statements = stripComments(sourceText)
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter((line) => line.length > 0);
  if (statements.length === 0) return false;
  return statements.every((line) =>
    /^export\s+(?:\*|\{[^}]*\})\s+from\s+['"][^'"]+['"];?$/.test(line),
  );
}

export function assertAdapterEsmSyntax(
  mjsFiles,
  { validateCleaningPipelinePath = null } = {},
) {
  const uniqueFiles = [...new Set(mjsFiles)];
  if (uniqueFiles.length === 0 && !validateCleaningPipelinePath) {
    return { checkedCount: 0 };
  }
  const runnerScript = [
    'import fs from "node:fs";',
    'import vm from "node:vm";',
    'import { pathToFileURL } from "node:url";',
    'const payload = JSON.parse(fs.readFileSync(0, "utf8"));',
    'for (const file of payload.files) {',
    '  const source = fs.readFileSync(file, "utf8");',
    '  try {',
    '    new vm.SourceTextModule(source, { identifier: file });',
    '  } catch (err) {',
    '    console.error(`[ESM_SYNTAX_ERROR] ${file}: ${err?.name ?? "Error"}: ${err?.message ?? String(err)}`);',
    '    process.exit(1);',
    '  }',
    '}',
    'if (payload.validateCleaningPipelinePath) {',
    '  try {',
    '    const mod = await import(pathToFileURL(payload.validateCleaningPipelinePath).href);',
    '    mod.validatePipelineOrder(mod.PIPELINE_STEPS);',
    '  } catch (err) {',
    '    console.error(`[PIPELINE_ORDER_ERROR] ${payload.validateCleaningPipelinePath}: ${err?.message ?? String(err)}`);',
    '    process.exit(1);',
    '  }',
    '}',
  ].join("\n");

  const result = spawnSync(
    process.execPath,
    ["--experimental-vm-modules", "--no-warnings", "--input-type=module", "-e", runnerScript],
    {
      input: JSON.stringify({ files: uniqueFiles, validateCleaningPipelinePath }),
      encoding: "utf8",
      maxBuffer: 16 * 1024 * 1024,
    },
  );
  if (result.error) {
    throw new Error(`failed to execute adapter ESM syntax check: ${result.error.message}`);
  }
  if (result.status !== 0) {
    const detail = (result.stderr || result.stdout || "").trim() || `exit code ${result.status}`;
    throw new Error(`adapter ESM syntax / pipeline check failed:\n${detail}`);
  }
  return { checkedCount: uniqueFiles.length };
}

export function assertGuardedAdapterArchitecture(adapterId, adapterDir, options = {}) {
  if (options.allowlist && !options.allowlist.has(adapterId)) {
    return { guarded: false, checkedFiles: 0, warnings: [], mjsFiles: [] };
  }
  const canonicalDir = path.resolve(adapterDir);
  const exemptions = options.exemptions ?? TEMPORARY_LINE_LIMIT_EXEMPTIONS[adapterId] ?? new Set();
  const layer = options.layer ?? "driver";
  const warnings = [];
  const mjsFiles = [];
  let checkedFiles = 0;

  for (const file of listFiles(canonicalDir)) {
    if (!/\.(?:mjs|cjs|js|ts|py)$/i.test(file)) continue;
    checkedFiles += 1;
    if (file.endsWith(".mjs")) mjsFiles.push(file);
    const relative = path.relative(canonicalDir, file).split(path.sep).join("/");
    const text = fs.readFileSync(file, "utf8");
    const withoutComments = stripComments(text);

    if (!exemptions.has(relative)) {
      const lineCount = text.length === 0 ? 0 : text.replace(/\r?\n$/, "").split(/\r?\n/).length;
      if (lineCount > LINE_LIMIT_HARD) {
        throw new Error(`[${adapterId}] ${relative} has ${lineCount} lines, exceeding hard limit (${LINE_LIMIT_HARD})`);
      }
    }

    if (isPassThroughBarrelFile(relative, text)) {
      throw new Error(`[${adapterId}] ${relative} is a non-entry pass-through barrel file (only export ... from)`);
    }

    if (layer === "cleaning" && /\bhost\.(?:fs|sqlite|proto|http|exec|hash|path|progress|warn)\b/.test(withoutComments)) {
      throw new Error(`[${adapterId}] ${relative} must not access host I/O inside cleaning layer`);
    }

    if (/\bchild_process\b/.test(withoutComments)) {
      throw new Error(`[${adapterId}] ${relative} references disallowed child_process in embedded JS runtime`);
    }

    for (const specifier of extractModuleSpecifiers(text)) {
      if (specifier.startsWith("node:")) {
        throw new Error(`[${adapterId}] ${relative} imports disallowed Node built-in in embedded JS runtime: ${specifier}`);
      }
      if (specifier.startsWith("/")) {
        throw new Error(`[${adapterId}] ${relative} imports absolute path outside package boundary: ${specifier}`);
      }
      if (specifier.startsWith(".")) {
        const target = path.resolve(path.dirname(file), specifier);
        const insidePackage = target === canonicalDir || target.startsWith(`${canonicalDir}${path.sep}`);
        const allowedSiblingWrapper =
          layer === "driver" && isAllowedMatchingWrapperTarget(adapterId, target);
        if (!insidePackage && !allowedSiblingWrapper) {
          throw new Error(`[${adapterId}] ${relative} imports outside package boundary: ${specifier}`);
        }
        if (file.endsWith(".mjs") && (!fs.existsSync(target) || !fs.statSync(target).isFile())) {
          throw new Error(`[${adapterId}] ${relative} imports missing relative module '${specifier}' (resolved: ${target})`);
        }
      }
    }

    for (const { argument, viaEnv, kind } of findDynamicModuleCalls(text)) {
      if (kind === "createRequire") {
        const envHint = viaEnv ? " (reads process.env)" : "";
        throw new Error(`[${adapterId}] ${relative} loads a module through createRequire${envHint}, so it cannot be verified as in-package: ${argument}`);
      }
      if (viaEnv) {
        throw new Error(`[${adapterId}] ${relative} resolves a module via process.env (external SDK lookup is not allowed): ${argument}`);
      }
      throw new Error(`[${adapterId}] ${relative} resolves a module dynamically, so it cannot be verified as in-package: ${argument}`);
    }

    if (/\bprocess\.env\b/.test(withoutComments)) {
      throw new Error(`[${adapterId}] ${relative} accesses disallowed process.env in embedded JS runtime`);
    }

    const withoutExtRegexes = stripExtensionRegexes(withoutComments);
    if (/\bsqlite3\b/.test(withoutExtRegexes)) {
      throw new Error(`[${adapterId}] ${relative} references disallowed sqlite3 CLI/module in embedded JS runtime`);
    }
  }

  return { guarded: true, checkedFiles, warnings, mjsFiles };
}

/** Resolves every catalog package to its driver directory and active release. */
export function collectPackageAdapters() {
  const index = readJson(indexPath);
  return index.packages.map((packageIndex) => {
    const history = readJson(resolveCatalogPath(packageIndex.history_url));
    const release = history.releases.find(
      (candidate) => candidate.version === packageIndex.stable_version || candidate.version === packageIndex.beta_version,
    ) ?? history.releases[0];
    return {
      packageId: history.package_id,
      adapterId: history.adapter_id,
      adapterDir: driverDirectoryForId(history.adapter_id),
      version: release.version,
      artifactName: `${history.package_id}-${release.version}-universal.zip`,
    };
  });
}

function assertCanonicalAssetLayout() {
  for (const relative of [
    "parser-catalog",
    "src-tauri/builtin-assets",
    "src-tauri/bundled/conversation-adapters",
    "builtin-assets/skills/assetiweave-conversation-organizer/scripts/zcode-conversation-adapter",
  ]) {
    assert(!fs.existsSync(path.join(root, relative)), `legacy duplicate asset path still exists: ${relative}`);
  }
  for (const legacyDir of FORBIDDEN_LEGACY_ADAPTER_DIRS) {
    assert(
      !fs.existsSync(path.join(adaptersRoot, legacyDir)),
      `legacy flat adapter directory still exists: builtin-assets/adapters/${legacyDir}`,
    );
  }
  const actualTopLevel = listSubdirectories(adaptersRoot);
  for (const entry of actualTopLevel) {
    assert(
      ["cleaning", "drivers", "wrappers"].includes(entry),
      `unexpected directory under builtin-assets/adapters/: ${entry} (only cleaning, wrappers, drivers allowed)`,
    );
  }
}

function releaseFromPackageManifest(history, packageManifest, releaseOptions) {
  const previous = history.releases[0];
  assert(previous, `cannot derive a release without history: ${history.package_id}`);
  const changelog = packageManifest.changelog?.find((entry) => entry.version === packageManifest.version);
  assert(changelog, `package changelog is missing ${history.package_id}@${packageManifest.version}`);
  return {
    ...previous,
    version: packageManifest.version,
    channel: "stable",
    released_at: `${changelog.date}T00:00:00Z`,
    core_compatibility: `>=${packageManifest.min_core_version}, <1.0.0`,
    artifact_url: buildReleaseArtifactUrl(history.package_id, packageManifest.version, releaseOptions),
    artifact_size: 0,
    artifact_sha256: "",
    changelog_markdown: `## ${packageManifest.version}\n\n${changelog.notes.map((note) => `- ${note}`).join("\n")}`,
    breaking_change: previous.runtime_protocol !== packageManifest.runtime.protocol,
    runtime_protocol: packageManifest.runtime.protocol,
    source: {
      type: "github",
      url: `https://github.com/util6/assetiweave/tree/main/builtin-assets/adapters/drivers/${history.adapter_id}`,
    },
  };
}

export function buildZip(directory, artifactPath) {
  fs.mkdirSync(path.dirname(artifactPath), { recursive: true });
  fs.rmSync(artifactPath, { force: true });
  const files = listFiles(directory).map((file) => path.relative(directory, file).split(path.sep).join("/"));
  assert(files.length <= 0xffff, "ZIP contains too many files");

  const localParts = [];
  const centralParts = [];
  let localOffset = 0;
  for (const relative of files) {
    const name = Buffer.from(relative, "utf8");
    const contents = fs.readFileSync(path.join(directory, relative));
    assert(name.length <= 0xffff, `ZIP path is too long: ${relative}`);
    assert(contents.length <= 0xffffffff, `ZIP file is too large: ${relative}`);
    const checksum = crc32(contents);
    const localHeader = Buffer.alloc(30);
    localHeader.writeUInt32LE(0x04034b50, 0);
    localHeader.writeUInt16LE(20, 4);
    localHeader.writeUInt16LE(0x0800, 6);
    localHeader.writeUInt16LE(0, 8);
    localHeader.writeUInt16LE(0, 10);
    localHeader.writeUInt16LE(0x0021, 12);
    localHeader.writeUInt32LE(checksum, 14);
    localHeader.writeUInt32LE(contents.length, 18);
    localHeader.writeUInt32LE(contents.length, 22);
    localHeader.writeUInt16LE(name.length, 26);
    localHeader.writeUInt16LE(0, 28);
    localParts.push(localHeader, name, contents);

    const centralHeader = Buffer.alloc(46);
    centralHeader.writeUInt32LE(0x02014b50, 0);
    centralHeader.writeUInt16LE(20, 4);
    centralHeader.writeUInt16LE(20, 6);
    centralHeader.writeUInt16LE(0x0800, 8);
    centralHeader.writeUInt16LE(0, 10);
    centralHeader.writeUInt16LE(0, 12);
    centralHeader.writeUInt16LE(0x0021, 14);
    centralHeader.writeUInt32LE(checksum, 16);
    centralHeader.writeUInt32LE(contents.length, 20);
    centralHeader.writeUInt32LE(contents.length, 24);
    centralHeader.writeUInt16LE(name.length, 28);
    centralHeader.writeUInt16LE(0, 30);
    centralHeader.writeUInt16LE(0, 32);
    centralHeader.writeUInt16LE(0, 34);
    centralHeader.writeUInt16LE(0, 36);
    centralHeader.writeUInt32LE(0, 38);
    centralHeader.writeUInt32LE(localOffset, 42);
    centralParts.push(centralHeader, name);
    localOffset += localHeader.length + name.length + contents.length;
  }

  const centralDirectory = Buffer.concat(centralParts);
  const end = Buffer.alloc(22);
  end.writeUInt32LE(0x06054b50, 0);
  end.writeUInt16LE(0, 4);
  end.writeUInt16LE(0, 6);
  end.writeUInt16LE(files.length, 8);
  end.writeUInt16LE(files.length, 10);
  end.writeUInt32LE(centralDirectory.length, 12);
  end.writeUInt32LE(localOffset, 16);
  end.writeUInt16LE(0, 20);
  fs.writeFileSync(artifactPath, Buffer.concat([...localParts, centralDirectory, end]));
}

function crc32(bytes) {
  let value = 0xffffffff;
  for (const byte of bytes) {
    value = crc32Table[(value ^ byte) & 0xff] ^ (value >>> 8);
  }
  return (value ^ 0xffffffff) >>> 0;
}

function computeAdapterContentHash(adapterDir, adapterManifestPath, adapterManifest) {
  const manifestHash = sha256(fs.readFileSync(adapterManifestPath));
  const entryRel = adapterManifest.runtime?.entry
    ?? (Array.isArray(adapterManifest.command) ? adapterManifest.command[0] : null);
  const executablePath = entryRel ? path.join(adapterDir, entryRel) : null;
  const executableHash = executablePath && fs.existsSync(executablePath) && fs.statSync(executablePath).isFile()
    ? sha256(fs.readFileSync(executablePath))
    : "";
  return sha256(Buffer.from(`manifest:${manifestHash}\nexecutable:${executableHash}`, "utf8"));
}

function hashDirectory(directory) {
  const hash = crypto.createHash("sha256");
  for (const file of listFiles(directory)) {
    const relative = path.relative(directory, file).split(path.sep).join("/");
    hash.update(relative);
    hash.update("\0");
    hash.update(fs.readFileSync(file));
    hash.update("\0");
  }
  return hash.digest("hex");
}

function listFiles(directory) {
  const files = [];
  for (const entry of fs.readdirSync(directory, { withFileTypes: true })) {
    if (IGNORED_PACKAGE_FILES.has(entry.name)) {
      continue;
    }
    const entryPath = path.join(directory, entry.name);
    if (entry.isSymbolicLink()) {
      throw new Error(`package contains a symbolic link: ${entryPath}`);
    }
    if (entry.isDirectory()) {
      files.push(...listFiles(entryPath));
    } else if (entry.isFile()) {
      files.push(entryPath);
    }
  }
  return files.sort((left, right) => left.localeCompare(right));
}

function resolveCatalogPath(relativePath) {
  const resolved = path.resolve(catalogRoot, relativePath);
  assert(resolved.startsWith(`${catalogRoot}${path.sep}`), `history path escapes builtin-assets: ${relativePath}`);
  return resolved;
}

function validatePackageId(value) {
  assert(/^[a-z0-9](?:[a-z0-9._-]*[a-z0-9])?$/.test(value) && value.includes("."),
    `package_id must be publisher scoped and path safe: ${value}`);
}

function assertVersion(value, label) {
  assert(/^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?(?:\+[0-9A-Za-z.-]+)?$/.test(value), `${label} must be SemVer: ${value}`);
}

function sha256(bytes) {
  return crypto.createHash("sha256").update(bytes).digest("hex");
}

function readJson(file) {
  return JSON.parse(fs.readFileSync(file, "utf8"));
}

function writeJson(file, value) {
  fs.writeFileSync(file, `${JSON.stringify(value, null, 2)}\n`);
}

function assert(condition, message) {
  if (!condition) {
    throw new Error(message);
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(path.resolve(process.argv[1])).href) {
  runCli(process.argv);
}
