import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { scanForRawPoolBegin } from "./check-no-raw-pool-begin.mjs";

function withTempRepo(files, fn) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "aiw-raw-begin-guard-"));
  try {
    for (const [rel, content] of Object.entries(files)) {
      const full = path.join(dir, rel);
      fs.mkdirSync(path.dirname(full), { recursive: true });
      fs.writeFileSync(full, content, "utf8");
    }
    fn(dir);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
}

test("catches single-line and multiline pool .begin() calls in production code", () => {
  withTempRepo(
    {
      "backend/asset_core/src/repo.rs": `
        async fn bad1(pool: &SqlitePool) {
          let tx = pool.begin().await;
        }
        async fn bad2(&self) {
          let tx = self
            .pool()
            .begin()
            .await;
        }
      `,
    },
    (root) => {
      const { hits } = scanForRawPoolBegin(root);
      assert.equal(hits.length, 2);
      assert.equal(hits[0].file, "backend/asset_core/src/repo.rs");
      assert.equal(hits[0].line, 3);
      assert.equal(hits[1].line, 8);
    },
  );
});

test("ignores non-SQLite shutdown.begin(), tests, comments, and strings", () => {
  withTempRepo(
    {
      "backend/asset_core/src/shutdown.rs": `
        fn stop(&self) { self.shutdown.begin(); }
        // pool.begin()
        const S: &str = "pool.begin()";
        #[cfg(test)]
        mod tests {
          async fn ok(pool: &SqlitePool) { let _ = pool.begin().await; }
        }
      `,
      "backend/asset_core/src/repo_tests.rs": `
        async fn ok(pool: &SqlitePool) { let _ = pool.begin().await; }
      `,
      "backend/asset_core/src/tests/helper.rs": `
        async fn ok(pool: &SqlitePool) { let _ = pool.begin().await; }
      `,
    },
    (root) => {
      const { hits } = scanForRawPoolBegin(root);
      assert.equal(hits.length, 0);
    },
  );
});

test("allowlists sqlx::Transaction::begin only with BEGIN IMMEDIATE (or DEFERRED in database_pool.rs)", () => {
  withTempRepo(
    {
      "backend/asset_core/src/store/database_pool.rs": `
        async fn ok_imm(conn: Conn) {
          sqlx::Transaction::begin(conn, Some("BEGIN IMMEDIATE".into())).await;
        }
        async fn ok_def(conn: Conn) {
          sqlx::Transaction::begin(conn, Some("BEGIN DEFERRED".into())).await;
        }
        async fn bad_none(conn: Conn) {
          sqlx::Transaction::begin(conn, None).await;
        }
      `,
      "backend/agent_providers/src/db.rs": `
        async fn ok(conn: Conn) {
          sqlx::Transaction::begin(conn, Some("BEGIN IMMEDIATE".into())).await;
        }
        async fn bad_deferred(conn: Conn) {
          sqlx::Transaction::begin(conn, Some("BEGIN DEFERRED".into())).await;
        }
      `,
      "backend/asset_core/src/store/other.rs": `
        async fn bad(conn: Conn) {
          sqlx::Transaction::begin(conn, None).await;
        }
        async fn bad_begin_with(pool: &SqlitePool) {
          pool.begin_with("BEGIN").await;
        }
      `,
    },
    (root) => {
      const { hits } = scanForRawPoolBegin(root);
      assert.equal(hits.length, 4);
      assert.deepEqual(
        hits.map((h) => [h.file, h.line]),
        [
          ["backend/agent_providers/src/db.rs", 6],
          ["backend/asset_core/src/store/database_pool.rs", 9],
          ["backend/asset_core/src/store/other.rs", 3],
          ["backend/asset_core/src/store/other.rs", 6],
        ],
      );
    },
  );
});
