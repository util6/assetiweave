import assert from "node:assert/strict";
import { cpSync, mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import {
  CONTROLLED_CARD_ICON_HINTS,
  assertCardKindNamingConsistency,
  assertGuardedAdapterArchitecture,
  buildReleaseArtifactUrl,
  cardKindDeclarations,
} from "./conversation-adapter-packages.mjs";

const repositoryRoot = path.resolve(import.meta.dirname, "..");

test("Package guard: real antigravity driver passes line limits and self-containment", () => {
  const warnings = [];
  const result = assertGuardedAdapterArchitecture(
    "antigravity",
    path.join(repositoryRoot, "builtin-assets/adapters/drivers/antigravity"),
    { warn: (msg) => warnings.push(msg), layer: "driver" },
  );
  assert.equal(result.guarded, true);
  assert.ok(result.checkedFiles >= 10);
  assert.ok(warnings.length <= 3, `unexpected warnings for antigravity: ${warnings.join("; ")}`);
});

for (const { adapterId, minCheckedFiles, maxWarnings = 3 } of [
  { adapterId: "codex", minCheckedFiles: 10 },
  { adapterId: "claude-code", minCheckedFiles: 5 },
  { adapterId: "codebuddy", minCheckedFiles: 5 },
  { adapterId: "opencode", minCheckedFiles: 5 },
  { adapterId: "zcode", minCheckedFiles: 4 },
  { adapterId: "chatgpt-web", minCheckedFiles: 1 },
  { adapterId: "gemini-web", minCheckedFiles: 1 },
  { adapterId: "qwen-web", minCheckedFiles: 1 },
]) {
  test(`Package guard: real ${adapterId} driver is guarded by default and passes hard limits and self-containment`, () => {
    const warnings = [];
    const result = assertGuardedAdapterArchitecture(
      adapterId,
      path.join(repositoryRoot, "builtin-assets/adapters/drivers", adapterId),
      { warn: (msg) => warnings.push(msg), layer: "driver" },
    );
    assert.equal(result.guarded, true);
    assert.ok(result.checkedFiles >= minCheckedFiles);
    assert.ok(warnings.length <= maxWarnings, `unexpected warnings for ${adapterId}: ${warnings.join("; ")}`);
  });
}

test("Package guard: enforces mandatory guard for any new adapter id without allowlist", () => {
  const fixture = mkdtempSync(path.join(tmpdir(), "ag-guard-new-adapter-"));
  try {
    const adapterDir = path.join(fixture, "adapters", "brand-new-adapter");
    mkdirSync(adapterDir, { recursive: true });
    writeFileSync(path.join(adapterDir, "adapter.mjs"), "import { x } from '../../shared/x.mjs';\n");
    assert.throws(
      () => assertGuardedAdapterArchitecture("brand-new-adapter", adapterDir, { warn: () => {} }),
      /imports outside package boundary/,
    );
  } finally {
    rmSync(fixture, { force: true, recursive: true });
  }
});

test("Package guard: removes 500-line warning, enforces 1000-line hard cap, explicit exemptions injection, and blocks external relative imports", () => {
  const fixture = mkdtempSync(path.join(tmpdir(), "ag-guard-fixture-"));
  try {
    const adapterDir = path.join(fixture, "adapters", "antigravity");
    mkdirSync(path.join(adapterDir, "src"), { recursive: true });

    writeFileSync(path.join(adapterDir, "adapter.mjs"), 'import { ok } from "./src/helper.mjs";\nexport { ok };\n');
    writeFileSync(path.join(adapterDir, "src", "helper.mjs"), `${"const x = 1;\n".repeat(520)}export const ok = x;\n`);
    writeFileSync(path.join(adapterDir, "payload-policy.mjs"), "const big = 1;\n".repeat(1200));

    // Without explicit exemptions, >1000-line payload-policy.mjs fails hard
    assert.throws(
      () => assertGuardedAdapterArchitecture("antigravity", adapterDir, { warn: () => {} }),
      /payload-policy\.mjs has 1200 lines, exceeding hard limit \(1000\)/,
    );

    // 521-line helper produces NO warning under ADR-0030 (hard cap 1000 replaces 500-line warning)
    const warnings = [];
    const warnResult = assertGuardedAdapterArchitecture("antigravity", adapterDir, {
      warn: (msg) => warnings.push(msg),
      exemptions: new Set(["payload-policy.mjs"]),
    });
    assert.equal(warnResult.warnings.length, 0);
    assert.equal(warnings.length, 0);

    // Exceeding 1,000 lines fails hard
    writeFileSync(path.join(adapterDir, "src", "helper.mjs"), "const x = 1;\n".repeat(1001));
    assert.throws(
      () => assertGuardedAdapterArchitecture("antigravity", adapterDir, {
        warn: () => {},
        exemptions: new Set(["payload-policy.mjs"]),
      }),
      /exceeding hard limit \(1000\)/,
    );

    // Pass-through non-entry barrel file fails hard
    writeFileSync(path.join(adapterDir, "src", "helper.mjs"), 'export { shared } from "./other.mjs";\n');
    assert.throws(
      () => assertGuardedAdapterArchitecture("antigravity", adapterDir, {
        warn: () => {},
        exemptions: new Set(["payload-policy.mjs"]),
      }),
      /pass-through barrel file/,
    );

    // Relative import escaping package boundary fails hard
    writeFileSync(path.join(adapterDir, "src", "helper.mjs"), 'import { shared } from "../../../common/payload-policy.mjs";\n');
    assert.throws(
      () => assertGuardedAdapterArchitecture("antigravity", adapterDir, {
        warn: () => {},
        exemptions: new Set(["payload-policy.mjs"]),
      }),
      /imports outside package boundary/,
    );
  } finally {
    rmSync(fixture, { force: true, recursive: true });
  }
});

test("Package guard: rejects external SDK lookups via process.env require", () => {
  const fixture = mkdtempSync(path.join(tmpdir(), "ag-guard-envsdk-"));
  try {
    const adapterDir = path.join(fixture, "adapters", "chatgpt-web");
    mkdirSync(adapterDir, { recursive: true });

    // Literal env lookup inside require(): the classic out-of-package SDK escape.
    writeFileSync(path.join(adapterDir, "web-plugin.cjs"),
      'const sdk = require(process.env.ASSETIWEAVE_WEB_PLUGIN_SDK);\nmodule.exports = sdk;\n'
    );
    assert.throws(
      () => assertGuardedAdapterArchitecture("chatgpt-web", adapterDir, { warn: () => {} }),
      /process\.env/,
    );

    // Variable-indirection form: const p = process.env.X; require(p)
    writeFileSync(path.join(adapterDir, "web-plugin.cjs"),
      'const sdkPath = process.env.ASSETIWEAVE_WEB_PLUGIN_SDK;\nconst sdk = require(sdkPath);\nmodule.exports = sdk;\n'
    );
    assert.throws(
      () => assertGuardedAdapterArchitecture("chatgpt-web", adapterDir, { warn: () => {} }),
      /process\.env/,
    );

    // Any non-literal require cannot be verified as in-package and must fail closed.
    writeFileSync(path.join(adapterDir, "web-plugin.cjs"),
      'const specifier = "./lib/helper.cjs";\nconst sdk = require(specifier);\n'
    );
    assert.throws(
      () => assertGuardedAdapterArchitecture("chatgpt-web", adapterDir, { warn: () => {} }),
      /dynamically/,
    );

    // The bundled literal copy is accepted.
    writeFileSync(path.join(adapterDir, "web-plugin.cjs"),
      'const sdk = require("./web-plugin-sdk.cjs");\nmodule.exports = sdk;\n'
    );
    assert.doesNotThrow(
      () => assertGuardedAdapterArchitecture("chatgpt-web", adapterDir, { warn: () => {} }),
    );
  } finally {
    rmSync(fixture, { force: true, recursive: true });
  }
});

test("Package guard: rejects createRequire call-expression indirection used by the web adapters", () => {
  const fixture = mkdtempSync(path.join(tmpdir(), "ag-guard-createrequire-"));
  try {
    const adapterDir = path.join(fixture, "adapters", "chatgpt-web");
    mkdirSync(adapterDir, { recursive: true });

    // The exact shape the web adapters used: createRequire(__filename)(variable)
    writeFileSync(path.join(adapterDir, "web-plugin.cjs"),
      'const legacy = process.env.ASSETIWEAVE_WEB_PLUGIN_SDK;\n'
      + 'const sdk = createRequire(__filename)(legacy.trim());\n'
      + "module.exports = sdk;\n"
    );
    assert.throws(
      () => assertGuardedAdapterArchitecture("chatgpt-web", adapterDir, { warn: () => {} }),
      (error) => /createRequire/.test(error.message)
        && /web-plugin\.cjs/.test(error.message)
        && error.message.includes("createRequire(__filename)(legacy.trim())"),
    );

    // Member-access form: module.createRequire(...)(...)
    writeFileSync(path.join(adapterDir, "web-plugin.cjs"),
      'const sdkPath = "./sdk.cjs";\n'
      + 'const sdk = m.createRequire(__filename)(sdkPath);\n'
      + "module.exports = sdk;\n"
    );
    assert.throws(
      () => assertGuardedAdapterArchitecture("chatgpt-web", adapterDir, { warn: () => {} }),
      (error) => /createRequire/.test(error.message) && /web-plugin\.cjs/.test(error.message),
    );
  } finally {
    rmSync(fixture, { force: true, recursive: true });
  }
});

test("Package guard: rejects aliased createRequire loaders even when the specifier is a literal", () => {
  const fixture = mkdtempSync(path.join(tmpdir(), "ag-guard-createrequire-alias-"));
  try {
    const adapterDir = path.join(fixture, "adapters", "gemini-web");
    mkdirSync(adapterDir, { recursive: true });

    // Renamed binding, so a detector keyed on the call name alone would miss it.
    writeFileSync(path.join(adapterDir, "web-plugin.cjs"),
      'const { createRequire: makeLoader } = moduleRef;\n'
      + "const loader = makeLoader(__filename);\n"
      + 'module.exports = loader("./web-plugin-sdk.cjs");\n'
    );
    assert.throws(
      () => assertGuardedAdapterArchitecture("gemini-web", adapterDir, { warn: () => {} }),
      (error) => /createRequire/.test(error.message) && /web-plugin\.cjs/.test(error.message),
    );

    // Literal in-package require stays allowed once createRequire is gone.
    writeFileSync(path.join(adapterDir, "web-plugin.cjs"),
      'const sdk = require("./web-plugin-sdk.cjs");\nmodule.exports = sdk;\n'
    );
    assert.doesNotThrow(
      () => assertGuardedAdapterArchitecture("gemini-web", adapterDir, { warn: () => {} }),
    );
  } finally {
    rmSync(fixture, { force: true, recursive: true });
  }
});

test("Package guard: blocks package-boundary escape inside payload-policy/ subdirectory", () => {
  const fixture = mkdtempSync(path.join(tmpdir(), "ag-guard-policydir-"));
  try {
    const adapterDir = path.join(fixture, "adapters", "antigravity");
    mkdirSync(path.join(adapterDir, "payload-policy"), { recursive: true });

    writeFileSync(path.join(adapterDir, "adapter.mjs"), 'import { ok } from "./payload-policy/bad.mjs";\nexport function run() { return ok; }\n');
    writeFileSync(
      path.join(adapterDir, "payload-policy", "bad.mjs"),
      'import { PAYLOAD_POLICY_VERSION } from "../../../common/payload-policy/diff-and-meta.mjs";\nexport { PAYLOAD_POLICY_VERSION };\n',
    );

    assert.throws(
      () => assertGuardedAdapterArchitecture("antigravity", adapterDir, { warn: () => {} }),
      /payload-policy\/bad\.mjs imports outside package boundary/,
    );
  } finally {
    rmSync(fixture, { force: true, recursive: true });
  }
});

test("Brand: shipped adapter catalogs and manifests use only the com.assetiweave.* namespace", () => {
  const catalogRoot = path.join(repositoryRoot, "builtin-assets");
  const readJson = (file) => JSON.parse(readFileSync(file, "utf8"));
  const brandPattern = /^com\.assetiweave\.[a-z0-9]+(?:-[a-z0-9]+)*$/;

  const index = readJson(path.join(catalogRoot, "index.json"));
  const legacyCatalog = readJson(path.join(catalogRoot, "catalog.json"));
  assert.equal(index.packages.length, 9, "expected exactly nine packaged adapters");

  const indexIds = new Set(index.packages.map((entry) => entry.package_id));
  for (const entry of index.packages) {
    assert.match(entry.package_id, brandPattern, `legacy or malformed package id: ${entry.package_id}`);
    assert.equal(entry.history_url, `history/${entry.package_id}.json`, `history_url must mirror package id: ${entry.package_id}`);
    const historyPath = path.join(catalogRoot, entry.history_url);
    const history = readJson(historyPath);
    assert.equal(history.package_id, entry.package_id, `history package id mismatch for ${entry.package_id}`);
    const serializedHistory = JSON.stringify(history);
    assert.ok(!serializedHistory.includes("io.github.util6."), `legacy package id remains inside ${entry.history_url}`);
  }

  const catalogIds = new Set(legacyCatalog.items.map((item) => item.id));
  for (const id of catalogIds) {
    assert.match(id, brandPattern, `legacy or malformed legacy-catalog id: ${id}`);
  }
  assert.deepEqual([...catalogIds].sort(), [...indexIds].sort(), "legacy catalog ids must match the v2 index");

  const adapterDirs = ["antigravity", "chatgpt-web", "claude-code", "codebuddy", "codex", "gemini-web", "opencode", "qwen-web", "zcode"];
  for (const adapterId of adapterDirs) {
    const manifest = readJson(path.join(catalogRoot, "adapters", "drivers", adapterId, "conversation-adapter-package.json"));
    assert.match(manifest.package_id, brandPattern, `manifest package id not rebranded: ${adapterId}`);
    assert.ok(!JSON.stringify(manifest).includes("io.github.util6."), `legacy package id remains in ${adapterId} manifest`);
  }
});

test("buildReleaseArtifactUrl formats util6/assetiweave-plugins release download URLs", () => {
  assert.equal(
    buildReleaseArtifactUrl("com.assetiweave.codex-session", "1.9.4", {
      repo: "util6/assetiweave-plugins",
      tag: "v1.0.0",
    }),
    "https://github.com/util6/assetiweave-plugins/releases/download/v1.0.0/com.assetiweave.codex-session-1.9.4-universal.zip",
  );
});

// #369 / #371：卡片声明契约 —— 卡片声明是唯一真相源。
// 约束：`*.answer` 属轮次固定骨架，不得由适配器声明；每张过程卡片必须带
// `labels.zh` 与 `labels.en`；`icon_hint` 必须是受控图标池内的键；同语义角色
// 跨宿主必须同名同图标。

const BUILTIN_ADAPTER_IDS = [
  "antigravity", "chatgpt-web", "claude-code", "codebuddy", "codex",
  "gemini-web", "opencode", "qwen-web", "zcode",
];

// 逐宿主比对的卡片清单（去掉适配器前缀的叶子键），是本票改动的验收快照。
const EXPECTED_CARD_KIND_LEAVES = {
  antigravity: ["ambient", "command", "file-change", "plan", "reasoning", "result", "skill-content", "subagent", "tool"],
  "chatgpt-web": ["command", "file-change", "result", "tool"],
  "claude-code": ["ambient", "command", "file-change", "reasoning", "result", "subagent", "tool"],
  codebuddy: ["ambient", "command", "file-change", "reasoning", "result", "subagent", "tool"],
  codex: ["ambient", "command", "file-change", "plan", "result", "subagent", "tool"],
  "gemini-web": ["command", "file-change", "reasoning", "result", "tool"],
  opencode: ["ambient", "command", "file-change", "result", "subagent", "tool"],
  "qwen-web": ["command", "file-change", "result", "tool"],
  zcode: ["ambient", "command", "file-change", "result", "tool"],
};

// 每张卡片在 9 个宿主里的规范化命名（叶子键 → 中文名 / 英文名 / 图标键）。
// `skill-content` 与 `skill` 共享 `semantic_role: "skill"`，但保留更细的中文名，
// 这正是「同语义角色、不同 default_renderer」双卡片形态的验收样本。
const CANONICAL_CARD_LABELS = {
  ambient: { zh: "环境探查", en: "Ambient", icon: "eye" },
  command: { zh: "命令", en: "Command", icon: "command" },
  "file-change": { zh: "文件更改", en: "File change", icon: "diff" },
  plan: { zh: "任务列表", en: "Plan", icon: "accordion" },
  reasoning: { zh: "思考过程", en: "Reasoning", icon: "brain" },
  result: { zh: "结果", en: "Result", icon: "result" },
  skill: { zh: "Skill", en: "Skill", icon: "book-open" },
  // 聚合控制项统一叫「Skill」：`skill-content` 与 `skill` 同属一个 `skill` 语义键，
  // 分组后的展示名取视图标签众数，卡片自身仍用 `label`（"Skill content"）区分形态。
  "skill-content": { zh: "Skill", en: "Skill", icon: "book-open" },
  subagent: { zh: "子代理", en: "Subagent", icon: "subagent" },
  tool: { zh: "工具", en: "Tool", icon: "tool" },
};

function readInventory(adapterId) {
  return JSON.parse(readFileSync(
    path.join(repositoryRoot, "builtin-assets/adapters/drivers", adapterId, "conversation-adapter.json"),
    "utf8",
  ));
}

function cardKind(overrides = {}) {
  return {
    id: "fixture.tool",
    semantic_role: "tool",
    label: "Tool",
    labels: { zh: "工具", en: "Tool" },
    default_renderer: "plain",
    allowed_renderers: ["plain"],
    icon_hint: "tool",
    ...overrides,
  };
}

test("Card declarations: rejects a declared answer skeleton card", () => {
  assert.throws(
    () => cardKindDeclarations("fixture", [
      cardKind({ id: "fixture.answer", semantic_role: "answer", default_renderer: "markdown", allowed_renderers: ["markdown"] }),
    ]),
    /must not declare the answer skeleton/,
  );
  assert.throws(
    () => cardKindDeclarations("fixture", [cardKind({ id: "fixture.answer", semantic_role: "tool" })]),
    /must not declare the answer skeleton/,
  );
});

test("Card declarations: requires a non-empty label plus zh/en labels", () => {
  assert.throws(
    () => cardKindDeclarations("fixture", [cardKind({ labels: undefined })]),
    /must declare zh\/en labels/,
  );
  assert.throws(
    () => cardKindDeclarations("fixture", [cardKind({ labels: { zh: "工具" } })]),
    /must declare zh\/en labels/,
  );
  assert.throws(
    () => cardKindDeclarations("fixture", [cardKind({ labels: { zh: "  ", en: "Tool" } })]),
    /must declare zh\/en labels/,
  );
  assert.throws(
    () => cardKindDeclarations("fixture", [cardKind({ label: " " })]),
    /must declare a printable label/,
  );
});

test("Card declarations: requires an icon_hint inside the controlled icon pool", () => {
  assert.throws(
    () => cardKindDeclarations("fixture", [cardKind({ icon_hint: undefined })]),
    /must declare a controlled icon_hint/,
  );
  assert.throws(
    () => cardKindDeclarations("fixture", [cardKind({ icon_hint: "sparkles" })]),
    /must declare a controlled icon_hint/,
  );
  assert.ok(CONTROLLED_CARD_ICON_HINTS.has("brain"));
  assert.ok(CONTROLLED_CARD_ICON_HINTS.has("book-open"));
});

test("Card declarations: enforces the adapter namespace and rejects duplicate ids", () => {
  assert.throws(
    () => cardKindDeclarations("fixture", [cardKind({ id: "other.tool" })]),
    /must use namespace "fixture\."/,
  );
  assert.throws(
    () => cardKindDeclarations("fixture", [cardKind(), cardKind()]),
    /duplicate card kind/,
  );
});

test("Card declarations: cross-adapter naming consistency rejects divergent zh/en/icon", () => {
  const consistent = [
    ...cardKindDeclarations("alpha", [cardKind({ id: "alpha.tool" })]),
    ...cardKindDeclarations("beta", [cardKind({ id: "beta.tool" })]),
  ];
  assert.doesNotThrow(() => assertCardKindNamingConsistency(consistent));

  const zhDrift = [
    ...cardKindDeclarations("alpha", [cardKind({ id: "alpha.tool" })]),
    ...cardKindDeclarations("beta", [cardKind({ id: "beta.tool", labels: { zh: "工具集", en: "Tool" } })]),
  ];
  assert.throws(() => assertCardKindNamingConsistency(zhDrift), /中文名不一致/);

  const iconDrift = [
    ...cardKindDeclarations("alpha", [cardKind({ id: "alpha.tool" })]),
    ...cardKindDeclarations("beta", [cardKind({ id: "beta.tool", icon_hint: "terminal" })]),
  ];
  assert.throws(() => assertCardKindNamingConsistency(iconDrift), /图标不一致/);
});

test("Card declarations: every builtin adapter ships an answer-free, fully localised card inventory", () => {
  const entries = [];
  for (const adapterId of BUILTIN_ADAPTER_IDS) {
    const manifest = readInventory(adapterId);
    const cardKinds = manifest.card_kinds ?? [];
    assert.deepEqual(
      [...cardKinds].map((kind) => kind.id.slice(`${adapterId}.`.length)).sort(),
      EXPECTED_CARD_KIND_LEAVES[adapterId],
      `${adapterId} card kinds drifted from the aggregation contract`,
    );
    assert.ok(!cardKinds.some((kind) => kind.id.endsWith(".answer")), `${adapterId} still declares an answer card`);
    assert.ok(!cardKinds.some((kind) => kind.semantic_role === "answer"), `${adapterId} still declares the answer role`);
    for (const kind of cardKinds) {
      const leaf = kind.id.slice(`${adapterId}.`.length);
      const canonical = CANONICAL_CARD_LABELS[leaf];
      assert.ok(canonical, `${adapterId} ${kind.id} has no canonical naming entry`);
      assert.deepEqual(
        { zh: kind.labels?.zh?.trim(), en: kind.labels?.en?.trim(), icon: kind.icon_hint },
        canonical,
        `${adapterId} ${kind.id} must follow the shared zh/en label and icon naming`,
      );
    }
    entries.push(...cardKindDeclarations(adapterId, cardKinds));
  }
  assert.doesNotThrow(() => assertCardKindNamingConsistency(entries));
});

test("Card declarations: codex retires legacy skill cards in favor of shared skill_mentions", () => {
  const codexCards = readInventory("codex").card_kinds.filter((kind) => kind.semantic_role === "skill");
  assert.deepEqual(codexCards.map((kind) => kind.id), []);
});
