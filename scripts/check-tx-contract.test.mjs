#!/usr/bin/env node

import assert from "node:assert/strict";
import path from "node:path";
import test from "node:test";
import { checkTxContract, scanTxContractInSource } from "./check-tx-contract.mjs";

test("real repository satisfies *_tx contract", () => {
  const repoRoot = path.resolve(import.meta.dirname, "..");
  const { scannedFiles, violations } = checkTxContract(repoRoot);
  assert.ok(scannedFiles > 0, "expected backend/desktop Rust files to be scanned");
  assert.deepEqual(
    violations,
    [],
    `unexpected *_tx contract violations:\n${violations.map((v) => v.message).join("\n")}`,
  );
});

test("rejects *_tx helpers taking Transaction<...> (reproduces #496 H4/A4)", () => {
  const sample = `
    pub async fn purge_stream_history_tx(
        tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
        stream_id: &str,
    ) -> StoreResult<()> {
        Ok(())
    }
  `;
  const violations = scanTxContractInSource(sample, "backend/conversations/src/service/service.rs");
  assert.equal(violations.length, 1);
  assert.equal(violations[0].rule, "tx-fn-takes-transaction");
  assert.match(violations[0].message, /SqliteConnection/);
});

test("rejects *_tx helpers calling bump_state_revision_sqlx (reproduces #496 H4)", () => {
  const sample = `
    pub async fn set_asset_mount_tx(
        conn: &mut sqlx::SqliteConnection,
    ) -> StoreResult<()> {
        crate::store::bump_state_revision_sqlx(conn, StateDomain::Skills).await?;
        Ok(())
    }
  `;
  const violations = scanTxContractInSource(sample, "backend/skills/src/store/mounting/mount_repo.rs");
  assert.equal(violations.length, 1);
  assert.equal(violations[0].rule, "tx-fn-bumps-revision");
  assert.match(violations[0].message, /begin_immediate/);
});

test("allows clean *_tx helpers taking SqliteConnection and ignores #[cfg(test)] blocks", () => {
  const sample = `
    pub async fn upsert_row_tx(conn: &mut sqlx::SqliteConnection) -> StoreResult<()> {
        sqlx::query("SELECT 1").execute(&mut *conn).await?;
        Ok(())
    }

    #[cfg(test)]
    async fn fake_tx(tx: &mut Transaction<'_, Sqlite>) {
        bump_state_revision_sqlx(tx, StateDomain::Skills).await.unwrap();
    }
  `;
  const violations = scanTxContractInSource(sample, "backend/skills/src/store/clean.rs");
  assert.deepEqual(violations, []);
});
