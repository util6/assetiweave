#!/usr/bin/env node

import assert from "node:assert/strict";
import test from "node:test";
import {
  scanForAsyncBlockingFs,
  scanSourceForAsyncBlockingFs,
} from "./check-no-async-blocking-fs.mjs";

test("rejects pre-fix inline resolve_real_path_lossy inside async load_tracked_skill_catalog_snapshot", () => {
  const oldPortsRs = `
impl SkillsService {
    pub(crate) async fn load_tracked_skill_catalog_snapshot(&self) -> AppResult<()> {
        for row in skill_rows {
            let stored_path: String = row.try_get("stored_path")?;
            let resolved_real_path = resolve_real_path_lossy(&stored_path).canonical_path;
            let _ = resolved_real_path;
        }
        Ok(())
    }
}
`;
  const hits = scanSourceForAsyncBlockingFs(oldPortsRs, "backend/skills/src/ports.rs");
  assert.equal(hits.length, 1);
  assert.match(hits[0].snippet, /resolve_real_path_lossy/);
});

test("rejects inline resolve_skill_invocation, std::fs::canonicalize, and fs::canonicalize in async fn or async move blocks", () => {
  const badQueryRs = `
pub async fn prepare_plan() {
    let attribution = index.resolve_skill_invocation(&fact);
    let _ = std::fs::canonicalize("/tmp/skill");
    let _ = attribution;
}

pub fn make_future() -> impl Future<Output = ()> {
    async move {
        let _ = fs::canonicalize("/tmp/other");
    }
}
`;
  const hits = scanSourceForAsyncBlockingFs(
    badQueryRs,
    "backend/conversations/src/records/skill_invocations_query.rs",
  );
  assert.equal(hits.length, 3);
});

test("allows spawn_blocking wrapped resolution, sync helpers, and cfg(test) blocks", () => {
  const goodRs = `
impl TrackedSkillCatalogIndex {
    pub fn resolve_skill_invocation(&self, fact: &SkillInvocationFact) -> () {
        let _ = resolve_real_path_lossy("x");
    }
}

pub async fn load_snapshot() {
    let _async_ok = tokio::fs::canonicalize("/tmp/async-ok").await;
    let _resolved = tokio::task::spawn_blocking(move || {
        let _a = resolve_real_path_lossy("/tmp/a");
        std::fs::canonicalize("/tmp/b").ok()
    }).await;
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn helper_test() {
        let _ = resolve_real_path_lossy("/tmp/test");
    }
}
`;
  const hits = scanSourceForAsyncBlockingFs(goodRs, "backend/skills/src/ports.rs");
  assert.deepEqual(hits, []);
});

test("passes on current repository target files", () => {
  const { scannedFiles, hits } = scanForAsyncBlockingFs();
  assert.ok(scannedFiles > 0, "expected target files to be scanned");
  assert.deepEqual(hits, []);
});
