import { access, readdir, readFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";

const repositoryRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const registryPath = path.join(repositoryRoot, "builtin-assets", "app-registry.json");
const targetRoot = path.join(repositoryRoot, "builtin-assets", "targets");
const adapterRoot = path.join(repositoryRoot, "builtin-assets", "adapters");
const acpMarketBuiltinPath = path.join(
  repositoryRoot,
  "backend",
  "agent_providers",
  "src",
  "acp_market_builtin.json",
);
const frontendComponentsRoot = path.join(repositoryRoot, "frontend", "src", "components");
const frontendPagesRoot = path.join(repositoryRoot, "frontend", "src", "pages");
const rustAppKindPath = path.join(
  repositoryRoot,
  "backend",
  "skills",
  "src",
  "mounting",
  "model.rs",
);
const frontendAppKindPath = path.join(
  repositoryRoot,
  "frontend",
  "src",
  "types",
  "index.ts",
);
const bundledIconRoot = path.join(repositoryRoot, "assets", "assetiweave");
const bundledIconFiles = [
  "app-icon-display.png",
  "app-icon-minimized.png",
  "icon.png",
  "32x32.png",
  "128x128.png",
  "128x128@2x.png",
  "icon.icns",
  "icon.ico",
];

const APP_ID_PATTERN = /^[a-z][a-z0-9-]*$/;
const BRAND_KEY_PATTERN = /^[a-z0-9][a-z0-9-]*$/;
const HEX_COLOR_PATTERN = /^#[0-9a-fA-F]{6}$/;

export function normalizeBrandKey(value) {
  return String(value).trim().toLowerCase().replace(/_/g, "-");
}

export function parseRegistrySource(source) {
  const registry = JSON.parse(source);
  if (!registry || typeof registry !== "object" || Array.isArray(registry)) {
    throw new Error("app registry must deserialize to an object");
  }
  return registry;
}

export function validateRegistry(registry) {
  const errors = [];
  if (!registry || typeof registry !== "object" || Array.isArray(registry)) {
    return ["app registry must be an object"];
  }
  if (registry.schema_version !== 1) {
    errors.push("schema_version must be 1");
  }
  if (!Array.isArray(registry.apps) || registry.apps.length === 0) {
    return [...errors, "apps must be a non-empty array"];
  }

  const keys = new Map();

  for (const app of registry.apps) {
    if (!app || typeof app !== "object" || Array.isArray(app)) {
      errors.push("each app entry must be an object");
      continue;
    }
    const label = typeof app.id === "string" && app.id ? app.id : "<unknown>";
    if (typeof app.id !== "string" || !APP_ID_PATTERN.test(app.id)) {
      errors.push(`${label}: invalid app id`);
    }
    if (typeof app.display_name !== "string" || app.display_name.trim().length === 0) {
      errors.push(`${label}: display_name must be a non-empty string`);
    }
    if (typeof app.legacy_icon !== "string" || app.legacy_icon.length === 0) {
      errors.push(`${label}: legacy_icon must be a non-empty string`);
    }
    if (typeof app.accent_color !== "string" || !HEX_COLOR_PATTERN.test(app.accent_color)) {
      errors.push(`${label}: accent_color must be a six-digit hex color`);
    }
    if (typeof app.default_profile !== "boolean") {
      errors.push(`${label}: default_profile must be a boolean`);
    }
    if (typeof app.default_shortcut_enabled !== "boolean") {
      errors.push(`${label}: default_shortcut_enabled must be a boolean`);
    }
    if (app.default_shortcut_enabled === true && app.default_profile !== true) {
      errors.push(`${label}: default_shortcut_enabled requires default_profile`);
    }
    if (app.id === "custom") {
      errors.push("custom must not be a brand entry");
    }

    const aliases = Array.isArray(app.aliases) ? app.aliases : null;
    if (!aliases) {
      errors.push(`${label}: aliases must be an array of non-empty strings`);
    }

    const entryKeys = [app.id, ...(aliases ?? [])];
    for (const key of entryKeys) {
      if (typeof key !== "string" || key.length === 0) {
        if (key !== app.id) {
          errors.push(`${label}: aliases must be an array of non-empty strings`);
        }
        continue;
      }
      if (key !== app.id && !BRAND_KEY_PATTERN.test(key)) {
        errors.push(`${label}: alias '${key}' must be a lowercase slug`);
      }
      const normalized = normalizeBrandKey(key);
      const existing = keys.get(normalized);
      if (existing !== undefined) {
        errors.push(
          `duplicate brand key '${normalized}' shared by '${existing}' and '${app.id}'`,
        );
      } else {
        keys.set(normalized, app.id);
      }
      if (normalized === "workbuddy" && app.id !== "workbuddy") {
        errors.push("workbuddy must remain an independent brand assertion");
      }
    }

    if (typeof app.svg !== "string") {
      errors.push(`${label}: svg must be a string`);
      continue;
    }
    for (const error of validateSvgSource(app.svg)) {
      errors.push(`${label}: ${error}`);
    }
  }

  return errors;
}

const SAFE_GEOMETRIC_PRIMITIVE_PATTERN =
  /<(?:path|circle|rect|polygon|polyline|line|ellipse)\b/i;
const DISALLOWED_SVG_TAG_PATTERN =
  /<\/?\s*(?:script|foreignObject|image|iframe|object|embed|use|style)\b/i;
const DISALLOWED_SVG_ATTR_PATTERN =
  /(?:\bon[a-z]+\s*=|(?:xlink:)?href\s*=\s*["']\s*(?:https?:|javascript:|data:)|javascript:)/i;
const VIEWBOX_PATTERN =
  /\bviewBox=["']\s*(-?\d+(?:\.\d+)?)(?:\s+|,)+(-?\d+(?:\.\d+)?)(?:\s+|,)+(\d+(?:\.\d+)?)(?:\s+|,)+(\d+(?:\.\d+)?)\s*["']/i;

export const ACP_OVERLAPPING_BRAND_IDS = [
  "codebuddy-code",
  "opencode-v2",
  "qwen-code",
  "gemini",
  "kiro",
  "cursor",
  "qoder",
];

export function validateSvgSource(source) {
  const errors = [];
  if (!/^\s*<svg\b/i.test(source)) {
    errors.push("root element must be svg");
  }
  const viewBoxMatch = source.match(VIEWBOX_PATTERN);
  if (
    !viewBoxMatch ||
    Number(viewBoxMatch[3]) <= 0 ||
    Number(viewBoxMatch[4]) <= 0
  ) {
    errors.push("viewBox must be valid positive dimensions");
  }
  if (DISALLOWED_SVG_TAG_PATTERN.test(source)) {
    errors.push("SVG contains disallowed active or external element");
  }
  if (DISALLOWED_SVG_ATTR_PATTERN.test(source)) {
    errors.push("SVG contains disallowed event handler or unsafe URI attribute");
  }
  if (!SAFE_GEOMETRIC_PRIMITIVE_PATTERN.test(source)) {
    errors.push("SVG must contain at least one geometric primitive");
  }
  return errors;
}

export function checkAcpMarketOverlapAlignment(registry, acpAgents) {
  const errors = [];
  const registeredKeys = new Set();
  for (const app of registry.apps) {
    registeredKeys.add(normalizeBrandKey(app.id));
    for (const alias of app.aliases ?? []) {
      registeredKeys.add(normalizeBrandKey(alias));
    }
  }

  const acpIds = new Set(
    (acpAgents ?? [])
      .map((entry) => (typeof entry?.id === "string" ? normalizeBrandKey(entry.id) : ""))
      .filter(Boolean),
  );

  for (const overlapId of ACP_OVERLAPPING_BRAND_IDS) {
    if (!acpIds.has(overlapId)) {
      errors.push(`offline ACP snapshot missing expected overlapping brand '${overlapId}'`);
      continue;
    }
    if (!registeredKeys.has(overlapId)) {
      errors.push(
        `offline ACP overlapping brand '${overlapId}' does not resolve to app-registry.json`,
      );
    }
  }

  return errors;
}

const PRIVATE_BRAND_COMPONENT_PATTERN =
  /\b(?:RuntimeBrandIcon|RuntimeMarketIcon|AgentCatalogIcon)\b/;
const EXTERNAL_BRAND_IMG_PATTERN =
  /<img\b[^>]*\bsrc\s*=\s*(?:["']https:\/\/cdn\.agentclientprotocol\.com|\{[^}]*iconUrl\b)/i;

export function checkNoBrandIconRegressions(frontendFiles) {
  const errors = [];
  for (const { file, content } of frontendFiles) {
    const normalizedPath = file.replace(/\\/g, "/");
    if (
      normalizedPath.includes("frontend/src/components/apps/") ||
      /\.test\.tsx?$/.test(normalizedPath) ||
      /\.spec\.tsx?$/.test(normalizedPath)
    ) {
      continue;
    }
    if (PRIVATE_BRAND_COMPONENT_PATTERN.test(content)) {
      errors.push(
        `${normalizedPath}: reintroduces legacy private brand icon component instead of AppBrandBadge`,
      );
    }
    if (EXTERNAL_BRAND_IMG_PATTERN.test(content)) {
      errors.push(
        `${normalizedPath}: renders external CDN/iconUrl <img> instead of AppBrandBadge unified vector`,
      );
    }
  }
  return errors;
}

function camelToSnakeCase(value) {
  return value.replace(/([a-z0-9])([A-Z])/g, "$1_$2").toLowerCase();
}

export function extractRustAppKinds(source) {
  const enumBody = source.match(/pub enum AppKind\s*\{([\s\S]*?)\n\s*\}/);
  if (!enumBody) {
    throw new Error("failed to locate the Rust AppKind enum");
  }
  const kinds = [];
  let pendingRename = null;
  for (const rawLine of enumBody[1].split("\n")) {
    const line = rawLine.trim();
    if (!line) continue;
    if (line.startsWith("#")) {
      const rename = line.match(/rename\s*=\s*"([^"]+)"/);
      if (rename) pendingRename = rename[1];
      continue;
    }
    const variant = line.match(/^([A-Za-z_][A-Za-z0-9_]*)\s*,?/);
    if (!variant) continue;
    kinds.push(pendingRename ?? camelToSnakeCase(variant[1]));
    pendingRename = null;
  }
  return kinds;
}

export function extractFrontendAppKinds(source) {
  const union = source.match(/export type AppKind\s*=([\s\S]*?);/);
  if (!union) {
    throw new Error("failed to locate the frontend AppKind union");
  }
  return [...union[1].matchAll(/"([^"]+)"/g)].map((match) => match[1]);
}

function filterCustom(kinds) {
  return kinds.filter((kind) => normalizeBrandKey(kind) !== "custom");
}

function sortedSet(values) {
  return [...new Set(values.map(normalizeBrandKey))].sort();
}

function describeSetDrift(actual, expected) {
  const missing = expected.filter((value) => !actual.includes(value));
  const extra = actual.filter((value) => !expected.includes(value));
  return { missing, extra };
}

export function checkCrossEndConsistency(registry, { rustAppKinds, frontendAppKinds, targetIds }) {
  if (!registry || !Array.isArray(registry.apps)) {
    return ["app registry must expose an apps array"];
  }
  const expected = sortedSet(
    registry.apps.filter((app) => app.default_profile === true).map((app) => app.id),
  );

  const errors = [];
  const layers = [
    ["Rust AppKind", rustAppKinds],
    ["frontend AppKind", frontendAppKinds],
    ["builtin target descriptors", targetIds],
  ];
  for (const [label, kinds] of layers) {
    const actual = sortedSet(filterCustom(kinds));
    const { missing, extra } = describeSetDrift(actual, expected);
    if (missing.length > 0 || extra.length > 0) {
      errors.push(
        `default_profile brands out of sync with ${label}: missing [${missing.join(", ")}], extra [${extra.join(", ")}]`,
      );
    }
  }
  return errors;
}

export function checkAdapterMappings(registry, records) {
  if (!registry || !Array.isArray(registry.apps)) {
    return ["app registry must expose an apps array"];
  }
  const brandKeys = new Set();
  for (const app of registry.apps) {
    brandKeys.add(normalizeBrandKey(app.id));
    for (const alias of app.aliases ?? []) {
      brandKeys.add(normalizeBrandKey(alias));
    }
  }

  const errors = [];
  for (const record of records) {
    if (record.appKind) {
      if (!brandKeys.has(normalizeBrandKey(record.appKind))) {
        errors.push(
          `${record.file}: declared app_kind '${record.appKind}' does not resolve to a brand registry entry`,
        );
      }
      continue;
    }
    if (!brandKeys.has(normalizeBrandKey(record.id))) {
      errors.push(
        `${record.file}: conversation adapter '${record.id}' does not resolve to a brand registry entry`,
      );
    }
  }
  return errors;
}

export async function checkBundledAppIcons() {
  for (const file of bundledIconFiles) {
    try {
      await access(path.join(bundledIconRoot, file));
    } catch (error) {
      if (error?.code === "ENOENT") {
        throw new Error(`Missing bundled app icon asset: ${file}`);
      }
      throw error;
    }
  }

  return bundledIconFiles.length;
}

async function readTargetIds() {
  const entries = await readdir(targetRoot);
  const ids = [];
  for (const entry of entries.filter((name) => name.endsWith(".json")).sort()) {
    const content = await readFile(path.join(targetRoot, entry), "utf8");
    const descriptor = JSON.parse(content);
    ids.push(descriptor.id);
  }
  return ids;
}

async function readAdapterRecords() {
  const driversRoot = path.join(adapterRoot, "drivers");
  const entries = await readdir(driversRoot, { withFileTypes: true });
  const records = [];
  for (const entry of entries.filter((item) => item.isDirectory()).sort((a, b) => a.name.localeCompare(b.name))) {
    const manifestPath = path.join(driversRoot, entry.name, "conversation-adapter.json");
    let content;
    try {
      content = await readFile(manifestPath, "utf8");
    } catch (error) {
      if (error?.code === "ENOENT") continue;
      throw error;
    }
    const manifest = JSON.parse(content);
    records.push({
      file: `adapters/drivers/${entry.name}/conversation-adapter.json`,
      id: manifest.id,
      appKind: manifest.app_kind ?? manifest.appKind ?? null,
    });
  }
  return records;
}

function formatFailure(title, errors) {
  return new Error([title, ...errors.map((error) => `- ${error}`)].join("\n"));
}

async function collectFrontendSourceFiles(rootDir) {
  const results = [];
  const entries = await readdir(rootDir, { withFileTypes: true });
  for (const entry of entries) {
    const fullPath = path.join(rootDir, entry.name);
    if (entry.isDirectory()) {
      results.push(...(await collectFrontendSourceFiles(fullPath)));
    } else if (entry.isFile() && /\.(?:ts|tsx)$/.test(entry.name)) {
      const relative = path.relative(repositoryRoot, fullPath);
      const content = await readFile(fullPath, "utf8");
      results.push({ file: relative, content });
    }
  }
  return results;
}

export async function checkAppRegistry() {
  const registry = parseRegistrySource(await readFile(registryPath, "utf8"));
  const registryErrors = validateRegistry(registry);
  if (!registry.apps.some((app) => app?.id === "workbuddy")) {
    registryErrors.push("workbuddy must remain an independent brand assertion");
  }
  if (registryErrors.length > 0) {
    throw formatFailure("App brand registry check failed:", registryErrors);
  }

  const rustAppKinds = extractRustAppKinds(await readFile(rustAppKindPath, "utf8"));
  const frontendAppKinds = extractFrontendAppKinds(
    await readFile(frontendAppKindPath, "utf8"),
  );
  const targetIds = await readTargetIds();
  const adapterRecords = await readAdapterRecords();
  const acpBuiltin = JSON.parse(await readFile(acpMarketBuiltinPath, "utf8"));
  const frontendFiles = [
    ...(await collectFrontendSourceFiles(frontendComponentsRoot)),
    ...(await collectFrontendSourceFiles(frontendPagesRoot)),
  ];

  const consistencyErrors = [
    ...checkCrossEndConsistency(registry, { rustAppKinds, frontendAppKinds, targetIds }),
    ...checkAdapterMappings(registry, adapterRecords),
    ...checkAcpMarketOverlapAlignment(registry, acpBuiltin.agents),
    ...checkNoBrandIconRegressions(frontendFiles),
  ];
  if (consistencyErrors.length > 0) {
    throw formatFailure("App brand registry consistency check failed:", consistencyErrors);
  }

  await checkBundledAppIcons();
  return registry.apps.length;
}

async function main() {
  const count = await checkAppRegistry();
  console.log(
    `Checked ${count} app brand registry entries and ${bundledIconFiles.length} bundled app icon files.`,
  );
}

if (path.resolve(process.argv[1] ?? "") === fileURLToPath(import.meta.url)) {
  await main();
}
