import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { checkPortableStreamIds } from "./check-portable-stream-ids.mjs";

function makeFixture(files) {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), "aiw-stream-guard-"));
  for (const [rel, content] of Object.entries(files)) {
    const full = path.join(root, rel);
    fs.mkdirSync(path.dirname(full), { recursive: true });
    fs.writeFileSync(full, content, "utf8");
  }
  return root;
}

const VALID_STREAMS = `
pub async fn upsert_conversation_stream_sqlx(pool: &SqlitePool, stream: &ConversationStream) -> StoreResult<()> {
    validate_portable_stream_id(&stream.id)?;
    Ok(())
}
pub async fn upsert_conversation_stream_sqlx_tx(tx: &mut Transaction<'_, Sqlite>, stream: &ConversationStream) -> StoreResult<()> {
    validate_portable_stream_id(&stream.id)?;
    Ok(())
}
`;

test("passes for clean codebase and validated streams.rs", () => {
  const root = makeFixture({
    "backend/asset_core/src/store/conversations/conversation_repo/streams.rs":
      VALID_STREAMS,
    "backend/asset_core/src/example.rs":
      'let source_id = "chatgpt-web-export";\n',
  });
  try {
    assert.deepEqual(checkPortableStreamIds(root), []);
  } finally {
    fs.rmSync(root, { recursive: true, force: true });
  }
});

test("rejects polluted chatgpt-web-users- literal and host-path interpolation", () => {
  const root = makeFixture({
    "backend/asset_core/src/store/conversations/conversation_repo/streams.rs":
      VALID_STREAMS,
    "backend/asset_core/src/bad_a.rs":
      'const S: &str = "chatgpt-web-users-util6-foo";\n',
    "builtin-assets/adapters/bad_b.mjs":
      "const source_id = `export-${homedir()}`;\n",
    "backend/asset_core/src/domain/conversations/stream_id.rs":
      'const ALLOW: &str = "chatgpt-web-users-legacy";\n',
  });
  try {
    const violations = checkPortableStreamIds(root);
    assert.equal(violations.length, 2);
    assert.equal(violations[0].rule, "polluted_chatgpt_web_users_prefix");
    assert.equal(violations[1].rule, "host_user_path_in_stream_or_source_id");
  } finally {
    fs.rmSync(root, { recursive: true, force: true });
  }
});

test("rejects missing validate_portable_stream_id in streams.rs", () => {
  const root = makeFixture({
    "backend/asset_core/src/store/conversations/conversation_repo/streams.rs": `
pub async fn upsert_conversation_stream_sqlx() { validate_portable_stream_id(&x); }
pub async fn upsert_conversation_stream_sqlx_tx() { /* missing */ }
`,
  });
  try {
    const violations = checkPortableStreamIds(root);
    assert.equal(violations.length, 1);
    assert.equal(violations[0].rule, "missing_validate_portable_stream_id");
  } finally {
    fs.rmSync(root, { recursive: true, force: true });
  }
});
