import fs from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";

// Builds a clean, history-free snapshot of the public plugin sources for the
// `util6/assetiweave-plugins` repository. Only whitelisted paths are exported;
// repository-private material (.env, .specstory, agent-docs/, backend/,
// frontend/, desktop/, the archived Go `cli/` tree, and the deprecated
// agent-market catalog) is never read or copied.

const root = path.resolve(import.meta.dirname, "..");
const DEFAULT_TARGET = "target/assetiweave-plugins-export";

// Individual generated metadata files that make a rebuild reproducible.
const INCLUDED_FILES = ["builtin-assets/index.json", "builtin-assets/catalog.json"];

// Directories copied wholesale (minus private file patterns below).
const INCLUDED_DIRS = [
  "builtin-assets/adapters",
  "builtin-assets/history",
  // Authoring documentation for conversation adapters/plugins.
  "builtin-assets/skills/assetiweave-conversation-organizer",
];

// Packaging / verification scripts required to rebuild and check packages.
const INCLUDED_SCRIPTS = [
  "scripts/conversation-adapter-packages.mjs",
  "scripts/verify-adapter-live.mjs",
];

// Private roots documented in the manifest; none of these are ever exported.
const EXCLUDED = [
  ".git",
  ".env",
  ".env.*",
  ".specstory",
  "agent-docs",
  "backend",
  "frontend",
  "desktop",
  "cli",
  "src-tauri",
  "builtin-assets/agent-market",
  "node_modules",
  "target",
  "pnpm-lock.yaml",
];

// File-level noise and secrets filtered out even inside whitelisted dirs.
const PRIVATE_FILE_PATTERNS = [
  /(^|\/)\.DS_Store$/,
  /(^|\/)Thumbs\.db$/,
  /(^|\/)desktop\.ini$/,
  /(^|\/)\.env(\.[^/]*)?$/,
  /\.local\.[^/]+$/,
];

const README = `# AssetIWeave Plugins

Public, history-free distribution of AssetIWeave conversation adapter/plugin
sources and their generated catalog metadata.

This snapshot is produced by \`scripts/export-plugins-repo.mjs\` in the
\`util6/assetiweave\` authoring repository and contains only whitelisted public
material. Rebuild packages locally with:

\`\`\`bash
node scripts/conversation-adapter-packages.mjs check
node scripts/conversation-adapter-packages.mjs build --update
\`\`\`
`;

const GENERATED = {
  "README.md": () => README,
};

function assert(condition, message) {
  if (!condition) throw new Error(message);
}

function isPrivate(relative) {
  return PRIVATE_FILE_PATTERNS.some((pattern) => pattern.test(relative));
}

function isExcluded(relative) {
  return EXCLUDED.some(
    (entry) => relative === entry || relative.startsWith(`${entry}/`),
  );
}

function walk(relativeDir, collector) {
  const absoluteDir = path.join(root, relativeDir);
  if (!fs.existsSync(absoluteDir)) return;
  for (const entry of fs.readdirSync(absoluteDir, { withFileTypes: true })) {
    const relative = `${relativeDir}/${entry.name}`;
    if (isExcluded(relative) || isPrivate(relative)) continue;
    if (entry.isSymbolicLink()) {
      throw new Error(`plugin export refuses symbolic links: ${relative}`);
    }
    if (entry.isDirectory()) {
      walk(relative, collector);
    } else if (entry.isFile()) {
      collector.add(relative);
    }
  }
}

/** Pure manifest of what a snapshot would contain. No filesystem writes. */
export function buildExportManifest(target = DEFAULT_TARGET) {
  const files = new Set();
  for (const relative of INCLUDED_FILES) {
    const absolute = path.join(root, relative);
    assert(fs.existsSync(absolute) && fs.statSync(absolute).isFile(), `missing required export file: ${relative}`);
    files.add(relative);
  }
  for (const relativeDir of INCLUDED_DIRS) {
    assert(fs.existsSync(path.join(root, relativeDir)), `missing required export directory: ${relativeDir}`);
    walk(relativeDir, files);
  }
  for (const relative of INCLUDED_SCRIPTS) {
    const absolute = path.join(root, relative);
    assert(fs.existsSync(absolute) && fs.statSync(absolute).isFile(), `missing required export script: ${relative}`);
    files.add(relative);
  }
  for (const relative of Object.keys(GENERATED)) {
    files.add(relative);
  }

  const sorted = [...files].sort((left, right) => left.localeCompare(right));
  return {
    schema: 1,
    target: target.split(path.sep).join("/"),
    excluded: [...EXCLUDED],
    files: sorted,
  };
}

/** Materialises the snapshot into a fresh directory with no Git history. */
export function exportPluginsRepo(target = DEFAULT_TARGET) {
  const manifest = buildExportManifest(target);
  const absoluteTarget = path.resolve(root, target);
  assert(
    absoluteTarget !== root && !absoluteTarget.startsWith(`${path.join(root, "builtin-assets")}`),
    `refusing to overwrite source tree: ${target}`,
  );
  fs.rmSync(absoluteTarget, { force: true, recursive: true });
  fs.mkdirSync(absoluteTarget, { recursive: true });

  for (const relative of manifest.files) {
    const destination = path.join(absoluteTarget, relative);
    fs.mkdirSync(path.dirname(destination), { recursive: true });
    if (GENERATED[relative]) {
      fs.writeFileSync(destination, GENERATED[relative]());
    } else {
      fs.copyFileSync(path.join(root, relative), destination);
    }
  }
  return manifest;
}

export function runCli(argv = process.argv) {
  const dryRun = argv.includes("--dry-run");
  const targetFlag = argv.indexOf("--target");
  const target = targetFlag >= 0 ? argv[targetFlag + 1] : DEFAULT_TARGET;

  if (dryRun) {
    process.stdout.write(`${JSON.stringify(buildExportManifest(target), null, 2)}\n`);
    return;
  }

  const manifest = exportPluginsRepo(target);
  console.log(`exported ${manifest.files.length} files to ${manifest.target}`);
}

if (process.argv[1] && import.meta.url === pathToFileURL(path.resolve(process.argv[1])).href) {
  runCli(process.argv);
}
