#!/usr/bin/env node

import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test, { after } from "node:test";
import { fileURLToPath } from "node:url";
import {
  TOMBSTONE_RULES,
  checkPortableStreamIds,
  scanForConversationSources,
  scanForTenants,
} from "./check-domain-invariants.mjs";

const scriptPath = fileURLToPath(
  new URL("./check-domain-invariants.mjs", import.meta.url),
);
const repoRoot = path.resolve(path.dirname(scriptPath), "..");

const fixtures = fs.mkdtempSync(
  path.join(os.tmpdir(), "assetiweave-domain-invariants-"),
);

function writeTempFile(root, relPath, content) {
  const full = path.join(root, relPath);
  fs.mkdirSync(path.dirname(full), { recursive: true });
  fs.writeFileSync(full, content, "utf8");
}

function withFixtureRepo(prefix, fn) {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), prefix));
  try {
    fn(root);
  } finally {
    fs.rmSync(root, { recursive: true, force: true });
  }
}

function formatHits(hits) {
  return hits.map((hit) => `${hit.file}:${hit.line}:${hit.column} ${hit.token}`).join("\n");
}

function makePrivateTaskFixture({ name, source, events }) {
  const root = path.join(fixtures, name);
  fs.mkdirSync(path.join(root, "desktop/src/adapters"), { recursive: true });
  fs.mkdirSync(path.join(root, "scripts"), { recursive: true });
  fs.writeFileSync(
    path.join(root, "desktop/src/adapters/tasks.rs"),
    source,
    "utf8",
  );
  const baselinePath = path.join(root, "scripts/baseline.json");
  fs.writeFileSync(
    baselinePath,
    `${JSON.stringify({ events }, null, 2)}\n`,
    "utf8",
  );
  return { root, baselinePath };
}

function runPrivateTaskGuard({ root, baselinePath, args = [] }) {
  const result = spawnSync(
    process.execPath,
    [scriptPath, "--only", "private-task-events", "--baseline", baselinePath, ...args, root],
    { encoding: "utf8" },
  );
  return {
    status: result.status,
    stdout: result.stdout ?? "",
    stderr: result.stderr ?? "",
  };
}

// ---------------------------------------------------------------------------
// Declarative tombstone table structure
// ---------------------------------------------------------------------------

test("TOMBSTONE_RULES exposes complete declarative metadata", () => {
  assert.ok(TOMBSTONE_RULES.length >= 6);
  for (const rule of TOMBSTONE_RULES) {
    assert.ok(typeof rule.id === "string" && rule.id.length > 0);
    assert.ok(Array.isArray(rule.patterns) && rule.patterns.length > 0);
    assert.ok(Array.isArray(rule.scopes) && rule.scopes.length > 0);
    assert.ok(Array.isArray(rule.allowlist));
    assert.ok(typeof rule.reason === "string" && rule.reason.length > 0);
  }
});

// ---------------------------------------------------------------------------
// no-tenants (ADR-0027 / #433 / #439)
// ---------------------------------------------------------------------------

test("real repository has no retired tenant symbols or surface parameters", () => {
  const { scannedFiles, hits } = scanForTenants(repoRoot);
  assert.equal(hits.length, 0, `expected zero tenant guard hits on real repo, got:\n${formatHits(hits)}`);
  assert.ok(scannedFiles > 0, "expected repository files to be scanned");
});

test("clean cockpit fixture passes tenant check", () => {
  withFixtureRepo("assetiweave-no-tenants-", (root) => {
    writeTempFile(
      root,
      "frontend/src/app/StateInvalidationBridge.tsx",
      "export function StateInvalidationBridge() { return null; }\n",
    );
    writeTempFile(
      root,
      "backend/cli/src/commands/system.rs",
      "pub fn run() -> &'static str { \"ok\" }\n",
    );
    const { hits } = scanForTenants(root);
    assert.equal(hits.length, 0, `expected clean fixture to pass:\n${formatHits(hits)}`);
  });
});

test("retired tenant commands and frontend symbols fail with exact locations", () => {
  withFixtureRepo("assetiweave-no-tenants-", (root) => {
    writeTempFile(
      root,
      "frontend/src/bad.tsx",
      "import { useQueryScope } from './scope';\nconst x = invoke('switch_tenant');\n",
    );
    writeTempFile(
      root,
      "backend/cli/src/bad.rs",
      "pub const CMD: &str = \"aiwc tenant list\";\n",
    );
    writeTempFile(
      root,
      "desktop/src/bad.rs",
      "pub fn create_tenant() {}\n",
    );
    const { hits } = scanForTenants(root);
    assert.equal(hits.length, 4, `expected 4 hits, got:\n${formatHits(hits)}`);
    assert.deepEqual(
      hits.map((h) => h.token).sort(),
      ["aiwc tenant", "create_tenant", "switch_tenant", "useQueryScope"],
    );
  });
});

test("frontend and CLI reject tenantId / tenant_id outside allowlisted compat files", () => {
  withFixtureRepo("assetiweave-no-tenants-", (root) => {
    writeTempFile(
      root,
      "frontend/src/types/stateInvalidation.ts",
      "export interface Payload { tenantId?: string; domains: string[]; }\n",
    );
    writeTempFile(
      root,
      "frontend/src/pages/BadPage.tsx",
      "export const q = (tenantId: string) => tenantId;\n",
    );
    writeTempFile(
      root,
      "backend/cli/src/args/bad.rs",
      "pub struct Bad { pub tenant_id: String }\n",
    );
    const { hits } = scanForTenants(root);
    assert.equal(hits.length, 3, `expected 3 surface hits, got:\n${formatHits(hits)}`);
    assert.equal(hits[0].file, "backend/cli/src/args/bad.rs");
    assert.equal(hits[1].file, "frontend/src/pages/BadPage.tsx");
    assert.equal(hits[2].file, "frontend/src/pages/BadPage.tsx");
  });
});

test("agent_engine and cli contract snapshot reject retired tenant symbols and params", () => {
  withFixtureRepo("assetiweave-no-tenants-", (root) => {
    writeTempFile(
      root,
      "backend/agent_engine/src/bad.rs",
      "pub fn switch_tenant() {}\n",
    );
    writeTempFile(
      root,
      "backend/cli/schema/contract.json",
      JSON.stringify({
        methods: ["list_public_tasks"],
        properties: { tenant_id: {}, all_tenants: {} },
      }),
    );
    const { hits } = scanForTenants(root);
    assert.equal(hits.length, 3, `expected 3 hits, got:\n${formatHits(hits)}`);
    assert.deepEqual(
      hits.map((h) => [h.file, h.token]),
      [
        ["backend/agent_engine/src/bad.rs", "switch_tenant"],
        ["backend/cli/schema/contract.json", "tenant_id"],
        ["backend/cli/schema/contract.json", "all_tenants"],
      ],
    );
  });
});

test("rejects pre-fix backend task *_for_tenant / with_tenant_id helpers while ignoring cfg(test)", () => {
  withFixtureRepo("assetiweave-no-tenants-", (root) => {
    writeTempFile(
      root,
      "backend/ai_orchestration/src/service.rs",
      `
pub fn lookup(rt: &TaskRuntime, id: &str) {
    let _ = rt.get_for_tenant("default", id);
    let _ = TaskSpec::new(TaskKind::Memory, None).with_tenant_id("default");
}

#[cfg(test)]
mod tests {
    fn ok_in_tests(rt: &TaskRuntime) {
        let _ = rt.get_for_tenant("tenant-a", "t1");
    }
}
`,
    );
    const { hits } = scanForTenants(root);
    assert.deepEqual(
      hits.map((h) => [h.file, h.token]).sort(),
      [
        ["backend/ai_orchestration/src/service.rs", "get_for_tenant"],
        ["backend/ai_orchestration/src/service.rs", "with_tenant_id"],
      ],
    );
  });
});

// ---------------------------------------------------------------------------
// no-conversation-sources (#351)
// ---------------------------------------------------------------------------

test("real repository has no conversation_sources / ConversationSource residue", () => {
  const { scannedFiles, hits } = scanForConversationSources(repoRoot);
  assert.equal(hits.length, 0, `expected zero guard hits on real repo, got:\n${formatHits(hits)}`);
  assert.ok(scannedFiles > 0, "expected business files to be scanned");
});

test("a clean fixture passes conversation_sources check", () => {
  withFixtureRepo("assetiweave-conv-sources-", (root) => {
    writeTempFile(
      root,
      "backend/asset_core/src/clean.rs",
      "pub fn ok() { let _ = ConversationSourceKind::Directory; }\n",
    );
    const { hits } = scanForConversationSources(root);
    assert.equal(hits.length, 0, `expected a clean fixture to pass:\n${formatHits(hits)}`);
  });
});

test("a fixture containing conversation_sources fails with its location", () => {
  withFixtureRepo("assetiweave-conv-sources-", (root) => {
    writeTempFile(
      root,
      "backend/asset_core/src/store/bad.rs",
      'const SQL: &str = "SELECT * FROM conversation_sources";\n',
    );
    const { hits } = scanForConversationSources(root);
    assert.equal(hits.length, 1, `expected the table reference to fail:\n${formatHits(hits)}`);
    assert.equal(hits[0].token, "conversation_sources");
    assert.equal(hits[0].file, "backend/asset_core/src/store/bad.rs");
    assert.equal(hits[0].line, 1);
  });
});

test("a fixture containing the ConversationSource type fails while ConversationSourceKind passes", () => {
  withFixtureRepo("assetiweave-conv-sources-", (root) => {
    writeTempFile(
      root,
      "backend/asset_core/src/types.rs",
      "pub struct ConversationSource {}\npub struct ConversationSourceKind;\n",
    );
    const { hits } = scanForConversationSources(root);
    assert.equal(
      hits.length,
      1,
      `only the bare ConversationSource type may fail:\n${formatHits(hits)}`,
    );
    assert.equal(hits[0].token, "ConversationSource");
    assert.equal(hits[0].line, 1);
  });
});

test("migration-history fixtures are allowlisted while sibling production files are not", () => {
  withFixtureRepo("assetiweave-conv-sources-", (root) => {
    writeTempFile(
      root,
      "backend/conversations/src/storage/conversation_repo/sync_cursors_tests.rs",
      'const SQL: &str = "CREATE TABLE conversation_sources";\n',
    );
    writeTempFile(
      root,
      "backend/conversations/src/storage/conversation_repo/real.rs",
      'const SQL: &str = "CREATE TABLE conversation_sources";\n',
    );
    const { hits } = scanForConversationSources(root);
    assert.equal(
      hits.length,
      1,
      `allowlist must be path-specific:\n${formatHits(hits)}`,
    );
    assert.equal(
      hits[0].file,
      "backend/conversations/src/storage/conversation_repo/real.rs",
    );
  });
});

// ---------------------------------------------------------------------------
// portable-stream-ids (#492)
// ---------------------------------------------------------------------------

const VALID_STREAMS = `
pub async fn upsert_conversation_stream_sqlx(pool: &SqlitePool, stream: &ConversationStream) -> StoreResult<()> {
    validate_portable_stream_id(&stream.id)?;
    Ok(())
}
pub async fn upsert_conversation_stream_tx(conn: &mut sqlx::SqliteConnection, stream: &ConversationStream, os_usernames: &[&str]) -> StoreResult<()> {
    validate_portable_stream_id(&stream.id)?;
    Ok(())
}
`;

test("passes for clean codebase and validated streams.rs", () => {
  withFixtureRepo("aiw-stream-guard-", (root) => {
    writeTempFile(
      root,
      "backend/conversations/src/storage/conversation_repo/streams.rs",
      VALID_STREAMS,
    );
    writeTempFile(
      root,
      "backend/asset_core/src/example.rs",
      'let source_id = "chatgpt-web-export";\n',
    );
    assert.deepEqual(checkPortableStreamIds(root), []);
  });
});

test("rejects polluted chatgpt-web-users- literal and host-path interpolation", () => {
  withFixtureRepo("aiw-stream-guard-", (root) => {
    writeTempFile(
      root,
      "backend/conversations/src/storage/conversation_repo/streams.rs",
      VALID_STREAMS,
    );
    writeTempFile(
      root,
      "backend/asset_core/src/bad_a.rs",
      'const S: &str = "chatgpt-web-users-util6-foo";\n',
    );
    writeTempFile(
      root,
      "builtin-assets/adapters/bad_b.mjs",
      "const source_id = `export-${homedir()}`;\n",
    );
    writeTempFile(
      root,
      "backend/conversations/src/model/stream_id.rs",
      'const ALLOW: &str = "chatgpt-web-users-legacy";\n',
    );
    const violations = checkPortableStreamIds(root);
    assert.equal(violations.length, 2);
    assert.equal(violations[0].rule, "polluted_chatgpt_web_users_prefix");
    assert.equal(violations[1].rule, "host_user_path_in_stream_or_source_id");
  });
});

test("rejects missing validate_portable_stream_id in streams.rs", () => {
  withFixtureRepo("aiw-stream-guard-", (root) => {
    writeTempFile(
      root,
      "backend/conversations/src/storage/conversation_repo/streams.rs",
      `
pub async fn upsert_conversation_stream_sqlx() { validate_portable_stream_id(&x); }
pub async fn upsert_conversation_stream_tx() { /* missing */ }
`,
    );
    const violations = checkPortableStreamIds(root);
    assert.equal(violations.length, 1);
    assert.equal(violations[0].rule, "missing_validate_portable_stream_id");
  });
});

// ---------------------------------------------------------------------------
// private-task-events (ADR-0017)
// ---------------------------------------------------------------------------

test("新增第 13 个白名单外事件名时失败，并输出事件名与命中位置", () => {
  const fixture = makePrivateTaskFixture({
    name: "unknown-name",
    source: [
      'pub(crate) const A: &str = "alpha-task-updated";',
      "pub fn emit(app: &AppHandle) {",
      '    let _ = app.emit("beta-task-updated", ());',
      "}",
      "",
    ].join("\n"),
    events: { "alpha-task-updated": 1 },
  });

  const { status, stderr } = runPrivateTaskGuard(fixture);
  assert.equal(status, 1);
  assert.match(stderr, /beta-task-updated/);
  assert.match(stderr, /desktop\/src\/adapters\/tasks\.rs:3:/);
  assert.doesNotMatch(stderr, /alpha-task-updated/);
});

test("存量事件名出现次数高于基线时失败", () => {
  const fixture = makePrivateTaskFixture({
    name: "count-growth",
    source: [
      "pub fn emit(app: &AppHandle) {",
      '    let _ = app.emit("alpha-task-updated", ());',
      '    let _ = app.emit("alpha-task-updated", ());',
      "}",
      "",
    ].join("\n"),
    events: { "alpha-task-updated": 1 },
  });

  const { status, stderr } = runPrivateTaskGuard(fixture);
  assert.equal(status, 1);
  assert.match(stderr, /alpha-task-updated/);
  assert.match(stderr, /实际 2 处 > 基线上限 1 处/);
  assert.match(stderr, /desktop\/src\/adapters\/tasks\.rs:2:/);
});

test("基线收紧后仍可通过，并打印受管通道数", () => {
  const fixture = makePrivateTaskFixture({
    name: "tightened-baseline",
    source: [
      "pub fn emit(app: &AppHandle) {",
      '    let _ = app.emit("alpha-task-updated", ());',
      "}",
      "",
    ].join("\n"),
    events: { "alpha-task-updated": 1, "legacy-gone-task-updated": 0 },
  });

  const { status, stdout } = runPrivateTaskGuard(fixture);
  assert.equal(status, 0);
  assert.match(stdout, /受管通道 1 个/);
});

test("常量定义形态的私有通道与内联 emit 字面量同等命中", () => {
  const fixture = makePrivateTaskFixture({
    name: "const-and-inline",
    source: [
      'pub(crate) const AI_EVENT: &str = "ai-execution://task-updated";',
      "pub fn emit(app: &AppHandle) {",
      "    let _ = app.emit(AI_EVENT, ());",
      '    let _ = app.emit("ai-execution://task-updated", ());',
      '    // 注释里的 "commented-task-updated" 不算命中。',
      '    let _ = app.emit("task-updated", ());',
      "}",
      "",
    ].join("\n"),
    events: { "ai-execution://task-updated": 2 },
  });

  const { status, stdout, stderr } = runPrivateTaskGuard(fixture);
  assert.equal(status, 0, stderr);
  assert.match(stdout, /受管通道 1 个/);
  assert.match(stdout, /2 处/);

  const raised = makePrivateTaskFixture({
    name: "const-count-growth",
    source: [
      'pub(crate) const AI_EVENT: &str = "ai-execution://task-updated";',
      "pub fn emit(app: &AppHandle) {",
      "    let _ = app.emit(AI_EVENT, ());",
      "}",
      "",
    ].join("\n"),
    events: { "ai-execution://task-updated": 0 },
  });

  const failure = runPrivateTaskGuard(raised);
  assert.equal(failure.status, 1);
  assert.match(failure.stderr, /ai-execution:\/\/task-updated/);
});

test("--update 只准收紧基线，拒绝把次数抬高", () => {
  const fixture = makePrivateTaskFixture({
    name: "update-tighten",
    source: [
      "pub fn emit(app: &AppHandle) {",
      '    let _ = app.emit("alpha-task-updated", ());',
      "}",
      "",
    ].join("\n"),
    events: { "alpha-task-updated": 3 },
  });

  const tightened = runPrivateTaskGuard({ ...fixture, args: ["--update"] });
  assert.equal(tightened.status, 0, tightened.stderr);
  const afterTighten = JSON.parse(fs.readFileSync(fixture.baselinePath, "utf8"));
  assert.equal(afterTighten.events["alpha-task-updated"], 1);

  const grown = makePrivateTaskFixture({
    name: "update-reject-growth",
    source: [
      "pub fn emit(app: &AppHandle) {",
      '    let _ = app.emit("alpha-task-updated", ());',
      '    let _ = app.emit("alpha-task-updated", ());',
      "}",
      "",
    ].join("\n"),
    events: { "alpha-task-updated": 1 },
  });

  const rejected = runPrivateTaskGuard({ ...grown, args: ["--update"] });
  assert.equal(rejected.status, 1);
  assert.match(rejected.stderr, /只准收紧/);
  const unchanged = JSON.parse(fs.readFileSync(grown.baselinePath, "utf8"));
  assert.equal(unchanged.events["alpha-task-updated"], 1);
});

test("真实仓库存量 9 个私有通道全部处于受管范围", () => {
  const result = spawnSync(
    process.execPath,
    [scriptPath, "--only", "private-task-events", repoRoot],
    { encoding: "utf8" },
  );
  assert.equal(result.status, 0, result.stderr);
  assert.match(result.stdout, /受管通道 9 个/);

  const baseline = JSON.parse(
    fs.readFileSync(
      path.join(repoRoot, "scripts/private-task-events-baseline.json"),
      "utf8",
    ),
  );
  const names = Object.keys(baseline.events);
  assert.equal(names.length, 9);
  assert.ok(!names.includes("ai-execution://task-updated"));
});

test("CLI runs all 4 invariant groups in one pass on real repository", () => {
  const result = spawnSync(process.execPath, [scriptPath, repoRoot], {
    encoding: "utf8",
  });
  assert.equal(result.status, 0, `${result.stdout}\n${result.stderr}`);
  assert.match(result.stdout, /#433 零租户守卫通过/);
  assert.match(result.stdout, /#351 守卫通过/);
  assert.match(result.stdout, /portable stream id guard passed/);
  assert.match(result.stdout, /私有任务事件棘轮通过/);
});

after(() => {
  fs.rmSync(fixtures, { recursive: true, force: true });
});
