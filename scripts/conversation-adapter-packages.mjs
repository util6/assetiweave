import crypto from "node:crypto";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { pathToFileURL } from "node:url";

const root = path.resolve(import.meta.dirname, "..");
const catalogRoot = path.join(root, "builtin-assets");
const indexPath = path.join(catalogRoot, "index.json");
const legacyCatalogPath = path.join(catalogRoot, "catalog.json");
const outputRoot = path.join(root, "target", "conversation-adapter-packages");
const LINE_LIMIT_WARN = 500;
const LINE_LIMIT_HARD = 1000;
const TEMPORARY_LINE_LIMIT_EXEMPTIONS = {};
const IGNORED_PACKAGE_FILES = new Set([".DS_Store", "Thumbs.db", "desktop.ini"]);
const PAYLOAD_POLICY_ADAPTERS = [
  "antigravity", "claude-code", "codebuddy", "codex", "opencode", "zcode",
];
const WEB_ADAPTERS = [
  "chatgpt-web", "gemini-web", "qwen-web",
];
const T3CODE_ADAPTERS = [
  "antigravity", "claude-code", "codebuddy", "codex", "opencode",
];
const generatedCopies = [
  ...[
    "antigravity", "chatgpt-web", "claude-code", "codebuddy", "codex",
    "gemini-web", "opencode", "qwen-web", "zcode",
  ].map((adapterId) => [
    "builtin-assets/adapters/common/shell-projector.cjs",
    `builtin-assets/adapters/${adapterId}/shell-projector.cjs`,
  ]),
  ...PAYLOAD_POLICY_ADAPTERS.flatMap((adapterId) => [
    [
      "builtin-assets/adapters/common/payload-policy.mjs",
      `builtin-assets/adapters/${adapterId}/payload-policy.mjs`,
    ],
    [
      "builtin-assets/adapters/common/payload-policy",
      `builtin-assets/adapters/${adapterId}/payload-policy`,
    ],
    [
      "builtin-assets/adapters/common/protocol-frames",
      `builtin-assets/adapters/${adapterId}/protocol-frames`,
    ],
    [
      "builtin-assets/adapters/common/sqlite.mjs",
      `builtin-assets/adapters/${adapterId}/sqlite.mjs`,
    ],
    [
      "builtin-assets/adapters/common/stable-read.mjs",
      `builtin-assets/adapters/${adapterId}/stable-read.mjs`,
    ],
    [
      "builtin-assets/adapters/common/jsonl-reader.mjs",
      `builtin-assets/adapters/${adapterId}/jsonl-reader.mjs`,
    ],
  ]),
  ...WEB_ADAPTERS.flatMap((adapterId) => [
    [
      "builtin-assets/adapters/common/web-adapter-runtime.mjs",
      `builtin-assets/adapters/${adapterId}/web-adapter-runtime.mjs`,
    ],
    [
      "builtin-assets/adapters/common/web-session-stream.mjs",
      `builtin-assets/adapters/${adapterId}/web-session-stream.mjs`,
    ],
    [
      "builtin-assets/adapters/common/payload-policy.mjs",
      `builtin-assets/adapters/${adapterId}/payload-policy.mjs`,
    ],
    [
      "builtin-assets/adapters/common/payload-policy",
      `builtin-assets/adapters/${adapterId}/payload-policy`,
    ],
  ]),
  ...T3CODE_ADAPTERS.map((adapterId) => [
    "builtin-assets/adapters/common/t3code-alignment.mjs",
    `builtin-assets/adapters/${adapterId}/t3code-alignment.mjs`,
  ]),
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
 *
 * 池外的 `icon_hint` 不会报错但会退化成 renderer 图标，于是「同语义角色同图标」
 * 在多宿主之间失效；因此清单侧直接收口到池内键。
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
  syncOrCheckGeneratedCopies(command, update);
  selfTestGeneratedCopyDriftDetection();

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
  for (const packageIndex of index.packages) {
    validatePackageId(packageIndex.package_id);
    const historyPath = resolveCatalogPath(packageIndex.history_url);
    const history = readJson(historyPath);
    assert(history.schema_version === 2, `history schema_version must be 2: ${packageIndex.package_id}`);
    assert(history.package_id === packageIndex.package_id, `history package_id mismatch: ${packageIndex.package_id}`);
    assert(Array.isArray(history.releases) && history.releases.length > 0, `history releases are required: ${packageIndex.package_id}`);

    const adapterDir = adapterDirectoryFromHistory(history);
    assertGuardedAdapterArchitecture(history.adapter_id, adapterDir);
    const packageManifestPath = path.join(adapterDir, history.package_manifest_file ?? "conversation-adapter-package.json");
    const adapterManifestPath = path.join(adapterDir, history.adapter_manifest_file ?? "conversation-adapter.json");
    const packageManifest = readJson(packageManifestPath);
    const adapterManifest = readJson(adapterManifestPath);
    assert(packageManifest.package_id === history.package_id, `package manifest id mismatch: ${history.package_id}`);
    assert(adapterManifest.id === history.adapter_id, `adapter manifest id mismatch: ${history.package_id}`);
    cardKindEntries.push(...cardKindDeclarations(history.adapter_id, adapterManifest.card_kinds ?? []));
    assert(adapterManifest.version === packageManifest.version, `adapter/package version mismatch: ${history.package_id}`);
    assert(packageManifest.adapter_manifest === path.basename(adapterManifestPath), `adapter manifest path mismatch: ${history.package_id}`);
    assert(packageManifest.runtime?.protocol === "stdio-ndjson-v1", `unsupported runtime protocol: ${history.package_id}`);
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
    } else {
      assert(legacyItem.expected_package_hash === contentHash,
        `package content hash mismatch: ${history.package_id}; run pnpm conversation-adapters:build --update`);
      if (legacyItem.expected_content_hash) {
        assert(legacyItem.expected_content_hash === adapterContentHash,
          `adapter content hash mismatch: ${history.package_id}; run pnpm conversation-adapters:build --update`);
      }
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

  assertCardKindNamingConsistency(cardKindEntries);

  if (update) {
    index.updated_at = `${new Date().toISOString().slice(0, 10)}T00:00:00Z`;
    legacyCatalog.updated_at = index.updated_at;
    writeJson(indexPath, index);
    writeJson(legacyCatalogPath, legacyCatalog);
  }

  const verb = command === "build" ? "built" : "checked";
  console.log(`${verb} ${index.packages.length} conversation adapter packages${update ? " and updated hashes" : ""}`);
}

/**
 * 校验单个适配器的卡片声明，并归一化成可跨宿主比对的命名条目。
 *
 * 规则全部来自 #369 的卡片声明契约：
 * - `*.answer` 与 `semantic_role: "answer"` 一律禁止（Answer 是轮次骨架）；
 * - 每张过程卡片必须有可打印 `label`，且同时给出 `labels.zh` / `labels.en`；
 * - `icon_hint` 必须落在受控图标池内，未知键会静默退化成 renderer 图标。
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

/**
 * 跨宿主比对命名：
 * - 同一 `semantic_role` + `default_renderer` 组合必须中英文标签一致（
 *   `codex.skill` 与 `codex.skill-content` 就是靠这层区分「同一角色、不同渲染」）；
 * - 同一 `semantic_role` 必须全宿主同一个图标键，聚合分组才有一致图标。
 */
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

// Matches `createRequire(<arg>)` optionally followed by the actual load call,
// tolerating one level of nested parentheses such as `(path.trim())`.
const CREATE_REQUIRE_CALL_RE = /\bcreateRequire\b\s*\((?:[^()]|\([^()]*\))*\)(?:\s*\((?:[^()]|\([^()]*\))*\))?/;

/**
 * Finds every module resolution that cannot be verified statically:
 *
 * - `require(...)` / `import(...)` with a non-literal argument, including the
 *   `const p = process.env.X; require(p)` indirection;
 * - any `createRequire` usage at all, because `createRequire(__filename)(p)` is a
 *   call-expression loader that resolves whatever the outer call returns. That
 *   also covers member-access (`module.createRequire(...)`) and destructured or
 *   renamed bindings (`const { createRequire: load } = require("node:module")`),
 *   which a detector keyed on the callee name `require` alone cannot see.
 *
 * The architecture guard fails closed on every entry so an out-of-package SDK
 * escape hatch (previously `process.env.ASSETIWEAVE_WEB_PLUGIN_SDK`) cannot be
 * reintroduced silently.
 */
export function findDynamicModuleCalls(sourceText) {
  const withoutComments = stripComments(sourceText);
  const envNames = [...withoutComments.matchAll(/\b(?:const|let|var)\s+([A-Za-z_$][\w$]*)\s*=\s*process\.env\b/g)]
    .map((match) => match[1]);
  const calls = [];
  // Strings are intentionally not stripped: a `createRequire` mention inside a
  // literal is a false positive we accept to keep the check bypass-proof.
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
  // Report the loader call itself rather than the import line that binds it.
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

export function assertGuardedAdapterArchitecture(adapterId, adapterDir, options = {}) {
  const warn = options.warn ?? ((msg) => console.warn(msg));
  if (options.allowlist && !options.allowlist.has(adapterId)) {
    return { guarded: false, checkedFiles: 0, warnings: [] };
  }
  const canonicalDir = path.resolve(adapterDir);
  const exemptions = options.exemptions ?? TEMPORARY_LINE_LIMIT_EXEMPTIONS[adapterId] ?? new Set();
  const warnings = [];
  let checkedFiles = 0;

  for (const file of listFiles(canonicalDir)) {
    if (!/\.(?:mjs|cjs|js|ts|py)$/i.test(file)) continue;
    checkedFiles += 1;
    const relative = path.relative(canonicalDir, file).split(path.sep).join("/");
    const text = fs.readFileSync(file, "utf8");

    if (!exemptions.has(relative)) {
      const lineCount = text.length === 0 ? 0 : text.replace(/\r?\n$/, "").split(/\r?\n/).length;
      if (lineCount > LINE_LIMIT_HARD) {
        throw new Error(`[${adapterId}] ${relative} has ${lineCount} lines, exceeding hard limit (${LINE_LIMIT_HARD})`);
      }
      if (lineCount > LINE_LIMIT_WARN) {
        const message = `[${adapterId}] warning: ${relative} has ${lineCount} lines (attention threshold ${LINE_LIMIT_WARN})`;
        warnings.push(message);
        warn(message);
      }
    }

    for (const specifier of extractModuleSpecifiers(text)) {
      if (specifier.startsWith("node:")) continue;
      if (specifier.startsWith("/")) {
        throw new Error(`[${adapterId}] ${relative} imports absolute path outside package boundary: ${specifier}`);
      }
      if (specifier.startsWith(".")) {
        const target = path.resolve(path.dirname(file), specifier);
        if (target !== canonicalDir && !target.startsWith(`${canonicalDir}${path.sep}`)) {
          throw new Error(`[${adapterId}] ${relative} imports outside package boundary: ${specifier}`);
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
  }

  return { guarded: true, checkedFiles, warnings };
}

function adapterDirectoryFromHistory(history) {
  const source = history.releases[0]?.source;
  assert(source?.type === "github", `a GitHub source is required to build ${history.package_id}`);
  const marker = "/builtin-assets/adapters/";
  const markerIndex = source.url.indexOf(marker);
  assert(markerIndex >= 0, `source URL must point into builtin-assets/adapters: ${history.package_id}`);
  const relative = source.url.slice(markerIndex + 1);
  const directory = path.join(root, relative);
  assert(fs.statSync(directory).isDirectory(), `adapter directory does not exist: ${directory}`);
  return directory;
}

/** Resolves every catalog package to its adapter directory and active release. */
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
      adapterDir: adapterDirectoryFromHistory(history),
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
    breaking_change: false,
  };
}

function syncOrCheckGeneratedCopies(command, update) {
  for (const [sourceRelative, targetRelative] of generatedCopies) {
    const source = path.join(root, sourceRelative);
    const target = path.join(root, targetRelative);
    assert(fs.existsSync(source), `canonical Adapter source is missing: ${sourceRelative}`);
    if (command === "build" && update) {
      fs.rmSync(target, { force: true, recursive: true });
      fs.mkdirSync(path.dirname(target), { recursive: true });
      fs.cpSync(source, target, {
        recursive: true,
        filter: (src) => !IGNORED_PACKAGE_FILES.has(path.basename(src)),
      });
      continue;
    }
    assert(fs.existsSync(target), `generated Adapter copy is missing: ${targetRelative}; run pnpm conversation-adapters:build --update`);
    assert(pathsEqual(source, target),
      `generated Adapter copy drifted: ${targetRelative}; run pnpm conversation-adapters:build --update`);
  }
}

export function pathsEqual(left, right) {
  const leftStat = fs.lstatSync(left);
  const rightStat = fs.lstatSync(right);
  if (leftStat.isSymbolicLink() || rightStat.isSymbolicLink()) return false;
  if (leftStat.isDirectory() !== rightStat.isDirectory()) return false;
  if (leftStat.isDirectory()) {
    const leftEntries = fs.readdirSync(left).filter((name) => !IGNORED_PACKAGE_FILES.has(name)).sort();
    const rightEntries = fs.readdirSync(right).filter((name) => !IGNORED_PACKAGE_FILES.has(name)).sort();
    if (leftEntries.length !== rightEntries.length) return false;
    return leftEntries.every((entry, index) => entry === rightEntries[index]
      && pathsEqual(path.join(left, entry), path.join(right, entry)));
  }
  if (!leftStat.isFile() || !rightStat.isFile()) return false;
  return fs.readFileSync(left).equals(fs.readFileSync(right));
}

export function selfTestGeneratedCopyDriftDetection() {
  const fixture = fs.mkdtempSync(path.join(os.tmpdir(), "assetiweave-adapter-drift-"));
  try {
    const source = path.join(fixture, "canonical.txt");
    const target = path.join(fixture, "generated.txt");
    fs.writeFileSync(source, "canonical\n");
    fs.copyFileSync(source, target);
    assert(pathsEqual(source, target), "generated-copy verifier rejected an identical fixture");
    fs.appendFileSync(target, "drift\n");
    assert(!pathsEqual(source, target), "generated-copy verifier did not detect fixture drift");

    const sourceDir = path.join(fixture, "canonical-dir");
    const targetDir = path.join(fixture, "generated-dir");
    fs.mkdirSync(path.join(sourceDir, "nested"), { recursive: true });
    fs.writeFileSync(path.join(sourceDir, "a.mjs"), "export const a = 1;\n");
    fs.writeFileSync(path.join(sourceDir, "nested", "b.mjs"), "export const b = 2;\n");
    fs.cpSync(sourceDir, targetDir, { recursive: true });
    fs.writeFileSync(path.join(targetDir, ".DS_Store"), "ignored");
    assert(pathsEqual(sourceDir, targetDir), "generated-copy verifier rejected an identical nested directory");

    fs.writeFileSync(path.join(targetDir, "nested", "b.mjs"), "export const b = 999;\n");
    assert(!pathsEqual(sourceDir, targetDir), "generated-copy verifier did not detect modified nested file");

    fs.writeFileSync(path.join(targetDir, "nested", "b.mjs"), "export const b = 2;\n");
    fs.writeFileSync(path.join(targetDir, "nested", "orphan.mjs"), "export const orphan = true;\n");
    assert(!pathsEqual(sourceDir, targetDir), "generated-copy verifier did not detect extra orphan file in directory");

    fs.rmSync(path.join(targetDir, "nested", "orphan.mjs"));
    fs.rmSync(path.join(targetDir, "nested", "b.mjs"));
    assert(!pathsEqual(sourceDir, targetDir), "generated-copy verifier did not detect missing nested file in directory");
  } finally {
    fs.rmSync(fixture, { force: true, recursive: true });
  }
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
  let contentHash = sha256(Buffer.from(`manifest:${manifestHash}\nexecutable:${executableHash}`, "utf8"));
  const policyPath = path.join(adapterDir, "payload-policy.mjs");
  if (fs.existsSync(policyPath) && fs.statSync(policyPath).isFile()) {
    const policyHash = sha256(fs.readFileSync(policyPath));
    contentHash = sha256(Buffer.from(`${contentHash}\npolicy:${policyHash}`, "utf8"));
  }
  return contentHash;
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
