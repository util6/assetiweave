import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import {
  MAX_DELEGATES_PRODUCTION_LINES,
  checkAssetServiceDelegates,
} from "./check-asset-service-delegates.mjs";

const REPO_ROOT = path.resolve(import.meta.dirname, "..");

function withTempRepo(files, fn) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "aiw-delegates-guard-"));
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

test("real repository passes asset_service delegates guard under 350 lines", () => {
  const result = checkAssetServiceDelegates(REPO_ROOT);
  assert.deepEqual(result.violations, []);
  assert.equal(MAX_DELEGATES_PRODUCTION_LINES, 400);
  // #522 AC targets <= 350 production lines; guard ratchet enforces <= 400 lines.
  assert.ok(
    result.delegatesProductionLines <= 350,
    `expected delegates/ production lines <= 350, got ${result.delegatesProductionLines}`,
  );
  assert.ok(result.delegatesProductionLines <= MAX_DELEGATES_PRODUCTION_LINES);
});

test("rejects single-expression pass-through delegate injected into delegates/", () => {
  withTempRepo(
    {
      "backend/asset_service/src/delegates/accounts.rs": `
impl AppService {
    pub async fn list_accounts(&self, params: AccountListParams) -> AppResult<Vec<AccountView>> {
        self.accounts.list_accounts(params).await
    }
}
`,
    },
    (root) => {
      const result = checkAssetServiceDelegates(root);
      assert.equal(result.violations.length, 1);
      assert.equal(result.violations[0].rule, "no-passthrough-delegate");
      assert.equal(
        result.violations[0].file,
        "backend/asset_service/src/delegates/accounts.rs",
      );
      assert.equal(result.violations[0].method, "list_accounts");
    },
  );
});

test("rejects single-expression pass-throughs moved into service.rs or system.rs", () => {
  withTempRepo(
    {
      "backend/asset_service/src/service.rs": `
impl AppService {
    pub async fn foo(&self, a: i32) -> AppResult<()> {
        self.conversations.foo(a).await
    }
}
`,
      "backend/asset_service/src/system.rs": `
impl AppService {
    pub async fn bar(&self, a: i32) -> AppResult<()> {
        return self.conversations().bar(a).await;
    }
}
`,
    },
    (root) => {
      const result = checkAssetServiceDelegates(root);
      assert.equal(result.violations.length, 2);
      assert.deepEqual(
        result.violations.map((v) => [v.file, v.rule, v.method]),
        [
          ["backend/asset_service/src/service.rs", "no-passthrough-delegate", "foo"],
          ["backend/asset_service/src/system.rs", "no-passthrough-delegate", "bar"],
        ],
      );
    },
  );
});

test("rejects delegates/ production code exceeding 400 lines", () => {
  const filler = Array.from({ length: 405 }, (_, i) => `fn helper_${i}() {}`).join("\n");
  withTempRepo(
    {
      "backend/asset_service/src/delegates/big.rs": `${filler}\n`,
    },
    (root) => {
      const result = checkAssetServiceDelegates(root);
      assert.equal(result.violations.length, 1);
      assert.equal(result.violations[0].rule, "delegates-line-budget-exceeded");
      assert.ok(result.delegatesProductionLines > MAX_DELEGATES_PRODUCTION_LINES);
    },
  );
});

test("ignores cross-slice orchestration, field accessors, lifecycle wrappers, AppHost impls, and cfg(test)", () => {
  withTempRepo(
    {
      "backend/asset_service/src/delegates/ai_translation.rs": `
impl AppService {
    pub async fn translate_conversation_card(
        &self,
        params: ConversationTranslationRequest,
    ) -> AppResult<ConversationTranslationResult> {
        let binding = self.resolve_ai_binding(AiBusinessSlot::TranslationCard).await?;
        self.conversations
            .translate_conversation_card(params, (binding.instance_id, binding.model))
            .await
    }

    pub async fn chained(&self) -> AppResult<()> {
        self.memory.step_one().await?;
        self.conversations.step_two().await
    }
}
`,
      "backend/asset_service/src/service.rs": `
impl AppService {
    pub fn accounts(&self) -> &AccountsService {
        &self.accounts
    }

    pub fn start_session_memory_coordinator(&self) {
        crate::memory::start_session_memory_coordinator(self.memory.clone());
    }

    pub async fn start_local_web_bridge(&self) {
        crate::web_bridge::start_local_web_bridge(Arc::new(self.web_bridge.clone())).await;
    }

    #[cfg(test)]
    pub async fn test_only(&self) -> AppResult<()> {
        self.accounts.list_accounts().await
    }
}
`,
      "backend/asset_service/src/host.rs": `
impl AppHost {
    pub fn target_catalog(&self) -> TargetCatalog {
        self.skills.target_catalog()
    }
}
`,
    },
    (root) => {
      const result = checkAssetServiceDelegates(root);
      assert.deepEqual(result.violations, []);
    },
  );
});
