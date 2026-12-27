import assert from "node:assert/strict";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { spawnSync } from "node:child_process";
import test from "node:test";

const repositoryRoot = path.resolve(import.meta.dirname, "..");

for (const adapterId of ["chatgpt-web", "gemini-web", "qwen-web"]) {
  test(`${adapterId} emits file changes as independent Diff cards`, () => {
    const fixtureRoot = mkdtempSync(path.join(tmpdir(), `assetiweave-${adapterId}-file-change-`));
    try {
      writeFileSync(path.join(fixtureRoot, "sessions.json"), JSON.stringify({
        sessions: [{
          external_id: "session-1",
          title: "File change fixture",
          turns: [{
            external_id: "turn-1",
            turn_index: 0,
            user_text: "修改入口文件",
            parts: [
              {
                role: "tool",
                kind: "file_change",
                text: [
                  "diff --git a/src/main.ts b/src/main.ts",
                  "--- a/src/main.ts",
                  "+++ b/src/main.ts",
                  "@@ -1 +1 @@",
                  "-old",
                  "+new",
                  "diff --git a/src/other.ts b/src/other.ts",
                  "--- a/src/other.ts",
                  "+++ b/src/other.ts",
                  "@@ -1 +1 @@",
                  "-before",
                  "+after",
                ].join("\n"),
                source_execution_id: "call-1",
                metadata_json: JSON.stringify({
                  content_card: { type: "result", format: "plain" },
                }),
              },
              {
                role: "tool",
                kind: "tool",
                text: "{\"ok\":true}",
                content_card: {
                  schema_version: 1,
                  kind: `${adapterId}.result`,
                  renderer: "json",
                },
              },
            ],
          }],
        }],
      }));

      const adapterPath = path.join(
        repositoryRoot,
        "builtin-assets",
        "adapters",
        adapterId,
        "adapter.js",
      );
      const result = spawnSync(process.execPath, [adapterPath], {
        encoding: "utf8",
        input: JSON.stringify({
          method: "read_session",
          source: { location: fixtureRoot },
          params: { session_id: "session-1" },
        }),
      });
      assert.equal(result.status, 0, result.stderr);
      const messages = result.stdout.trim().split("\n").map((line) => JSON.parse(line));
      const session = messages.find((message) => message.type === "item")?.item?.session;
      assert.ok(session);
      assert.equal(session.turns[0].parts.length, 3);
      assert.deepEqual(session.turns[0].parts[0].content_card, {
        schema_version: 1,
        kind: `${adapterId}.file-change`,
        renderer: "diff",
      });
      assert.equal(session.turns[0].parts[0].source_execution_id, "call-1");
      assert.match(session.turns[0].parts[0].body ?? session.turns[0].parts[0].text, /src\/main\.ts/);
      assert.equal(session.turns[0].parts[1].content_card.kind, `${adapterId}.file-change`);
      assert.match(session.turns[0].parts[1].text, /src\/other\.ts/);
      assert.deepEqual(session.turns[0].parts[2].content_card, {
        schema_version: 1,
        kind: `${adapterId}.result`,
        renderer: "json",
      });
    } finally {
      rmSync(fixtureRoot, { force: true, recursive: true });
    }
  });

  test(`${adapterId} streams single-session reads, attaches pp17 fingerprints, extracts skill_mentions, and applies text budgets`, () => {
    const fixtureRoot = mkdtempSync(path.join(tmpdir(), `assetiweave-${adapterId}-stage3-`));
    try {
      const noisyLog = [
        ...Array.from({ length: 900 }, (_, i) => `info line ${i}: normal output ok`),
        "fatal: panic exploded in test",
        ...Array.from({ length: 900 }, (_, i) => `tail line ${i}: normal output ok`),
      ].join("\n");
      const hugeDiff = `diff --git a/a.ts b/a.ts\n--- a/a.ts\n+++ b/a.ts\n@@ -1 +1 @@\n+${"d".repeat(32 * 1024)}`;

      writeFileSync(path.join(fixtureRoot, "sessions.json"), JSON.stringify({
        meta: { nested: { sessions: "not-root-array", brace: "{escaped \"quotes\"}" } },
        sessions: [
          {
            external_id: "session-other",
            updated_at: "2026-12-20T00:00:00Z",
            turns: [{
              external_id: "t0",
              user_text: "包含 {大括号} 和 \"sessions\" 的文本",
              parts: [{ role: "assistant", kind: "text", text: "ok" }],
            }],
          },
          {
            external_id: "session-target",
            updated_at: "2026-12-27T00:00:00Z",
            source_fingerprint: "raw-fp-1",
            turns: [{
              external_id: "t1",
              user_text: "请用 $my-skill 检查日志",
              parts: [
                { role: "tool", kind: "tool", text: noisyLog },
                { role: "tool", kind: "file_change", text: hugeDiff },
              ],
            }],
          },
        ],
      }));

      const adapterPath = path.join(repositoryRoot, "builtin-assets", "adapters", adapterId, "adapter.js");
      const listRes = spawnSync(process.execPath, [adapterPath], {
        encoding: "utf8",
        input: JSON.stringify({ method: "list_sessions", source: { location: fixtureRoot }, params: {} }),
      });
      assert.equal(listRes.status, 0, listRes.stderr);
      const listMsgs = listRes.stdout.trim().split("\n").map((line) => JSON.parse(line));
      const desc = listMsgs.find((m) => m.type === "item" && m.item?.external_id === "session-target")?.item;
      assert.ok(desc);
      assert.match(desc.version_token, /\|pp17:[0-9a-f]{12}$/);

      const readRes = spawnSync(process.execPath, [adapterPath], {
        encoding: "utf8",
        input: JSON.stringify({
          method: "read_session",
          source: { location: fixtureRoot },
          params: { session_id: "session-target" },
        }),
      });
      assert.equal(readRes.status, 0, readRes.stderr);
      const readMsgs = readRes.stdout.trim().split("\n").map((line) => JSON.parse(line));
      const session = readMsgs.find((m) => m.type === "item")?.item?.session;
      assert.ok(session);
      assert.equal(session.external_id, "session-target");
      assert.equal(session.source_fingerprint, desc.version_token);
      assert.equal(session.turns[0].skill_mentions?.[0]?.slug, "my-skill");
      assert.equal(JSON.parse(session.turns[0].parts[0].metadata_json).compacted_for_browsing, true);
      assert.match(session.turns[0].parts[0].text, /fatal: panic exploded in test/);
      assert.equal(session.turns[0].parts[1].text.length, hugeDiff.length);
    } finally {
      rmSync(fixtureRoot, { force: true, recursive: true });
    }
  });
}
