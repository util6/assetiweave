#!/usr/bin/env node

import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { scanForConversationSources } from "./check-no-conversation-sources.mjs";

function writeTempFile(root, relPath, content) {
  const full = path.join(root, relPath);
  fs.mkdirSync(path.dirname(full), { recursive: true });
  fs.writeFileSync(full, content, "utf8");
}

function withFixtureRepo(fn) {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "assetiweave-conv-sources-"));
  try {
    fn(root);
  } finally {
    fs.rmSync(root, { recursive: true, force: true });
  }
}

function formatHits(hits) {
  return hits.map((hit) => `${hit.file}:${hit.line}:${hit.column} ${hit.token}`).join("\n");
}

test("real repository has no conversation_sources / ConversationSource residue", () => {
  const repoRoot = path.resolve(import.meta.dirname, "..");
  const { scannedFiles, hits } = scanForConversationSources(repoRoot);
  assert.equal(hits.length, 0, `expected zero guard hits on real repo, got:\n${formatHits(hits)}`);
  assert.ok(scannedFiles > 0, "expected business files to be scanned");
});

test("a clean fixture passes", () => {
  withFixtureRepo((root) => {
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
  withFixtureRepo((root) => {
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
  withFixtureRepo((root) => {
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
  withFixtureRepo((root) => {
    // The frozen pre-#351 schema-replay fixture is allowed to name the old table.
    writeTempFile(
      root,
      "backend/asset_core/src/store/conversations/conversation_repo/sync_cursors_tests.rs",
      'const SQL: &str = "CREATE TABLE conversation_sources";\n',
    );
    // A sibling production file with the same token must still be flagged, proving
    // the allowlist is path-specific rather than a blanket downgrade.
    writeTempFile(
      root,
      "backend/asset_core/src/store/conversations/conversation_repo/real.rs",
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
      "backend/asset_core/src/store/conversations/conversation_repo/real.rs",
    );
  });
});
