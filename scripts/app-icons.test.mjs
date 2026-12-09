import assert from "node:assert/strict";
import test from "node:test";
import {
  ACP_OVERLAPPING_BRAND_IDS,
  checkAcpMarketOverlapAlignment,
  checkAdapterMappings,
  checkAppRegistry,
  checkBundledAppIcons,
  checkCrossEndConsistency,
  checkNoBrandIconRegressions,
  extractFrontendAppKinds,
  extractRustAppKinds,
  normalizeBrandKey,
  parseRegistrySource,
  validateRegistry,
  validateSvgSource,
} from "./app-icons.mjs";

const VALID_SVG =
  '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M0 0h24v24H0z"/></svg>';

function app(overrides = {}) {
  return {
    id: "alpha",
    display_name: "Alpha",
    aliases: [],
    accent_color: "#123abc",
    legacy_icon: "A",
    default_profile: true,
    default_shortcut_enabled: true,
    svg: VALID_SVG,
    ...overrides,
  };
}

function registry(apps) {
  return { schema_version: 1, apps };
}

test("the checked-in app brand registry is valid", async () => {
  assert.equal(await checkAppRegistry(), 15);
});

test("the bundled AssetIWeave app icon files are present", async () => {
  assert.equal(await checkBundledAppIcons(), 8);
});

test("registry validation reports malformed entries", () => {
  const errors = validateRegistry(
    registry([
      app({
        id: "Bad ID",
        display_name: "",
        legacy_icon: "",
        accent_color: "invalid",
        svg: '<svg viewBox="invalid"></svg>',
      }),
    ]),
  );

  assert.deepEqual(errors, [
    "Bad ID: invalid app id",
    "Bad ID: display_name must be a non-empty string",
    "Bad ID: legacy_icon must be a non-empty string",
    "Bad ID: accent_color must be a six-digit hex color",
    "Bad ID: viewBox must be valid positive dimensions",
    "Bad ID: SVG must contain at least one geometric primitive",
  ]);
});

test("registry validation rejects an unsupported schema version", () => {
  assert.deepEqual(validateRegistry({ schema_version: 2, apps: [app()] }), [
    "schema_version must be 1",
  ]);
});

test("registry validation rejects the generic custom fallback entry", () => {
  const errors = validateRegistry(registry([app({ id: "custom" })]));
  assert.ok(errors.includes("custom must not be a brand entry"));
});

test("registry validation keeps workbuddy as an independent brand", () => {
  const errors = validateRegistry(
    registry([app({ id: "codebuddy", aliases: ["workbuddy"] })]),
  );
  assert.ok(errors.includes("workbuddy must remain an independent brand assertion"));
});

test("registry validation rejects duplicate ids and normalized alias conflicts", () => {
  const errors = validateRegistry(
    registry([
      app({ id: "alpha" }),
      app({ id: "beta", aliases: ["shared-key"] }),
      app({ id: "gamma", aliases: ["Shared_Key"] }),
      app({ id: "alpha", aliases: [] }),
    ]),
  );

  assert.ok(
    errors.some((error) => error.includes("duplicate brand key 'shared-key'")),
    `expected alias conflict, got: ${errors.join(" | ")}`,
  );
  assert.ok(
    errors.some((error) => error.includes("duplicate brand key 'alpha'")),
    `expected duplicate id, got: ${errors.join(" | ")}`,
  );
});

test("registry validation rejects a web-only brand that enables default shortcuts", () => {
  const errors = validateRegistry(
    registry([app({ id: "chatgpt", default_profile: false, default_shortcut_enabled: true })]),
  );
  assert.ok(
    errors.includes("chatgpt: default_shortcut_enabled requires default_profile"),
  );
});

test("cross-end consistency reports brands that drifted from AppKind and targets", () => {
  const errors = checkCrossEndConsistency(registry([app(), app({ id: "beta" })]), {
    rustAppKinds: ["alpha", "beta", "custom"],
    frontendAppKinds: ["alpha", "beta", "custom"],
    targetIds: ["alpha", "gamma", "custom"],
  });

  assert.deepEqual(errors, [
    "default_profile brands out of sync with builtin target descriptors: missing [beta], extra [gamma]",
  ]);
});

test("cross-end consistency reports drift from the Rust AppKind enum", () => {
  const errors = checkCrossEndConsistency(registry([app({ default_profile: false })]), {
    rustAppKinds: ["alpha", "custom"],
    frontendAppKinds: ["custom"],
    targetIds: ["custom"],
  });

  assert.deepEqual(errors, [
    "default_profile brands out of sync with Rust AppKind: missing [], extra [alpha]",
  ]);
});

test("conversation adapters must resolve to a registered brand", () => {
  const errors = checkAdapterMappings(registry([app({ aliases: ["alpha-web"] })]), [
    { file: "adapters/alpha/conversation-adapter.json", id: "alpha", appKind: null },
    { file: "adapters/alpha-web/conversation-adapter.json", id: "alpha-web", appKind: null },
    { file: "adapters/mystery/conversation-adapter.json", id: "mystery-app", appKind: null },
    {
      file: "adapters/declared/conversation-adapter.json",
      id: "declared",
      appKind: "unknown-kind",
    },
  ]);

  assert.deepEqual(errors, [
    "adapters/mystery/conversation-adapter.json: conversation adapter 'mystery-app' does not resolve to a brand registry entry",
    "adapters/declared/conversation-adapter.json: declared app_kind 'unknown-kind' does not resolve to a brand registry entry",
  ]);
});

test("the Rust AppKind enum is parsed without serde aliases", () => {
  const kinds = extractRustAppKinds(`pub enum AppKind {
    Codex,
    #[serde(rename = "opencode", alias = "open_code")]
    OpenCode,
    Custom,
  }`);

  assert.deepEqual(kinds, ["codex", "opencode", "custom"]);
});

test("the frontend AppKind union is parsed from the shared types module", () => {
  const kinds = extractFrontendAppKinds(`export type AppKind =
  | "codex"
  | "open_code"
  | "custom";`);

  assert.deepEqual(kinds, ["codex", "open_code", "custom"]);
});

test("brand keys normalize underscores, case, and surrounding whitespace", () => {
  assert.equal(normalizeBrandKey("  Claude_Code "), "claude-code");
  assert.equal(normalizeBrandKey("Gemini-Web"), "gemini-web");
});

test("the registry reader accepts plain JSON without evaluating source code", () => {
  const parsed = parseRegistrySource(
    JSON.stringify({ schema_version: 1, apps: [app()] }),
  );
  assert.equal(parsed.apps[0].id, "alpha");
});

test("validateSvgSource rejects a non-SVG root", () => {
  assert.deepEqual(validateSvgSource('<div viewBox="0 0 24 24"></div>'), [
    "root element must be svg",
    "SVG must contain at least one geometric primitive",
  ]);
});

test("validateSvgSource accepts float viewBox with safe multi-primitive geometry and blocks unsafe SVG constructs", () => {
  assert.deepEqual(
    validateSvgSource(
      '<svg viewBox="0 0 24.5 24.5"><rect x="2" y="2" width="20" height="20" stroke="currentColor"/><circle cx="12" cy="12" r="4"/></svg>',
    ),
    [],
  );

  const scriptErrors = validateSvgSource(
    '<svg viewBox="0 0 24 24" onload="alert(1)"><script>alert(1)</script><path d="M0 0h24v24H0z"/></svg>',
  );
  assert.equal(
    scriptErrors.includes("SVG contains disallowed active or external element"),
    true,
  );
  assert.equal(
    scriptErrors.includes("SVG contains disallowed event handler or unsafe URI attribute"),
    true,
  );

  const foreignErrors = validateSvgSource(
    '<svg viewBox="0 0 24 24"><foreignObject><div>x</div></foreignObject></svg>',
  );
  assert.equal(
    foreignErrors.includes("SVG contains disallowed active or external element"),
    true,
  );
});

test("checkAcpMarketOverlapAlignment detects offline overlapping brand drift", () => {
  const fullAgents = ACP_OVERLAPPING_BRAND_IDS.map((id) => ({ id }));
  const fullRegistry = registry([
    app({ id: "codebuddy", aliases: ["codebuddy-code"] }),
    app({ id: "opencode", aliases: ["opencode-v2"] }),
    app({ id: "qwen", aliases: ["qwen-code"] }),
    app({ id: "gemini" }),
    app({ id: "kiro" }),
    app({ id: "cursor" }),
    app({ id: "qoder" }),
  ]);
  assert.deepEqual(checkAcpMarketOverlapAlignment(fullRegistry, fullAgents), []);

  const driftedRegistry = registry([
    app({ id: "codebuddy", aliases: [] }),
    app({ id: "opencode", aliases: ["opencode-v2"] }),
    app({ id: "qwen", aliases: ["qwen-code"] }),
    app({ id: "gemini" }),
    app({ id: "kiro" }),
    app({ id: "cursor" }),
    app({ id: "qoder" }),
  ]);
  assert.deepEqual(checkAcpMarketOverlapAlignment(driftedRegistry, fullAgents), [
    "offline ACP overlapping brand 'codebuddy-code' does not resolve to app-registry.json",
  ]);
});

test("checkNoBrandIconRegressions blocks private brand SVG wrappers and external CDN <img> rendering", () => {
  assert.deepEqual(
    checkNoBrandIconRegressions([
      {
        file: "frontend/src/components/apps/AppBrandBadge.tsx",
        content: "<img src={iconUrl} />",
      },
      {
        file: "frontend/src/components/runtime/market/RuntimeMarketRow.tsx",
        content: '<AppBrandBadge appKind={entry.id} />',
      },
    ]),
    [],
  );

  const violations = checkNoBrandIconRegressions([
    {
      file: "frontend/src/components/runtime/BadRow.tsx",
      content: 'import { RuntimeBrandIcon } from "./RuntimeBrandIcon";',
    },
    {
      file: "frontend/src/pages/runtime/BadMarket.tsx",
      content: '<img src="https://cdn.agentclientprotocol.com/registry/v1/latest/kiro.svg" />',
    },
  ]);
  assert.equal(violations.length, 2);
});
