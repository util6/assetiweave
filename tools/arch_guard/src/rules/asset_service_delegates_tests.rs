use std::fs;
use std::path::Path;

use super::{check_asset_service_delegates, MAX_DELEGATES_PRODUCTION_LINES};
use crate::workspace::WorkspaceSnapshot;

fn write_file(root: &Path, rel: &str, content: &str) {
    let full = root.join(rel);
    fs::create_dir_all(full.parent().expect("parent")).expect("mkdir");
    fs::write(full, content).expect("write");
}

#[test]
fn real_repository_passes_asset_service_delegates_guard_under_350_lines() {
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let snapshot = WorkspaceSnapshot::load(&repo_root);
    let report = check_asset_service_delegates(&snapshot);
    assert!(
        report.violations.is_empty(),
        "unexpected asset_service_delegates violations: {:?}",
        report.violations
    );
    assert_eq!(MAX_DELEGATES_PRODUCTION_LINES, 400);
    let detail = report.detail.as_deref().unwrap_or_default();
    let lines: usize = detail
        .strip_prefix("delegates/ production lines: ")
        .and_then(|rest| rest.split('/').next())
        .and_then(|num| num.parse().ok())
        .expect("delegates line count in detail");
    // #522 AC targets <= 350 production lines; guard ratchet enforces <= 400 lines.
    assert!(
        lines <= 350,
        "expected delegates/ production lines <= 350, got {lines}"
    );
    assert!(lines <= MAX_DELEGATES_PRODUCTION_LINES);
}

#[test]
fn rejects_single_expression_passthrough_delegate_in_delegates_dir() {
    let temp = tempfile::tempdir().expect("tempdir");
    write_file(
        temp.path(),
        "backend/asset_service/src/delegates/accounts.rs",
        r#"
impl AppService {
    pub async fn list_accounts(&self, params: AccountListParams) -> AppResult<Vec<AccountView>> {
        self.accounts.list_accounts(params).await
    }
}
"#,
    );
    let snapshot = WorkspaceSnapshot::load(temp.path());
    let report = check_asset_service_delegates(&snapshot);
    assert_eq!(
        report.violations.len(),
        1,
        "violations: {:?}",
        report.violations
    );
    assert_eq!(report.violations[0].rule, "no-passthrough-delegate");
    assert_eq!(
        report.violations[0].file,
        "backend/asset_service/src/delegates/accounts.rs"
    );
    assert!(report.violations[0].message.contains("list_accounts"));
}

#[test]
fn rejects_single_expression_passthroughs_in_service_rs_and_system_rs() {
    let temp = tempfile::tempdir().expect("tempdir");
    write_file(
        temp.path(),
        "backend/asset_service/src/service.rs",
        r#"
impl AppService {
    pub async fn foo(&self, a: i32) -> AppResult<()> {
        self.conversations.foo(a).await
    }
}
"#,
    );
    write_file(
        temp.path(),
        "backend/asset_service/src/system.rs",
        r#"
impl AppService {
    pub async fn bar(&self, a: i32) -> AppResult<()> {
        return self.conversations().bar(a).await;
    }
}
"#,
    );
    let snapshot = WorkspaceSnapshot::load(temp.path());
    let report = check_asset_service_delegates(&snapshot);
    assert_eq!(
        report.violations.len(),
        2,
        "violations: {:?}",
        report.violations
    );
    let summary: Vec<(&str, &str)> = report
        .violations
        .iter()
        .map(|v| (v.file.as_str(), v.rule))
        .collect();
    assert_eq!(
        summary,
        vec![
            (
                "backend/asset_service/src/service.rs",
                "no-passthrough-delegate"
            ),
            (
                "backend/asset_service/src/system.rs",
                "no-passthrough-delegate"
            ),
        ]
    );
    assert!(report.violations[0].message.contains("foo"));
    assert!(report.violations[1].message.contains("bar"));
}

#[test]
fn rejects_delegates_production_code_exceeding_400_lines() {
    let temp = tempfile::tempdir().expect("tempdir");
    let filler = (0..405)
        .map(|i| format!("fn helper_{i}() {{}}"))
        .collect::<Vec<_>>()
        .join("\n");
    write_file(
        temp.path(),
        "backend/asset_service/src/delegates/big.rs",
        &format!("{filler}\n"),
    );
    let snapshot = WorkspaceSnapshot::load(temp.path());
    let report = check_asset_service_delegates(&snapshot);
    assert_eq!(
        report.violations.len(),
        1,
        "violations: {:?}",
        report.violations
    );
    assert_eq!(report.violations[0].rule, "delegates-line-budget-exceeded");
}

#[test]
fn excludes_cfg_test_lines_from_delegates_line_budget() {
    let temp = tempfile::tempdir().expect("tempdir");
    let prod = (0..10)
        .map(|i| format!("fn prod_{i}() {{}}"))
        .collect::<Vec<_>>()
        .join("\n");
    let test_filler = (0..410)
        .map(|i| format!("    #[test] fn test_{i}() {{}}"))
        .collect::<Vec<_>>()
        .join("\n");
    write_file(
        temp.path(),
        "backend/asset_service/src/delegates/mixed.rs",
        &format!("{prod}\n#[cfg(test)]\nmod tests {{\n{test_filler}\n}}\n"),
    );
    let snapshot = WorkspaceSnapshot::load(temp.path());
    let report = check_asset_service_delegates(&snapshot);
    assert!(
        report.violations.is_empty(),
        "violations: {:?}",
        report.violations
    );
}

#[test]
fn ignores_cross_slice_orchestration_accessors_lifecycle_wrappers_apphost_and_cfg_test() {
    let temp = tempfile::tempdir().expect("tempdir");
    write_file(
        temp.path(),
        "backend/asset_service/src/delegates/ai_translation.rs",
        r#"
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
"#,
    );
    write_file(
        temp.path(),
        "backend/asset_service/src/service.rs",
        r#"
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
"#,
    );
    write_file(
        temp.path(),
        "backend/asset_service/src/host.rs",
        r#"
impl AppHost {
    pub fn target_catalog(&self) -> TargetCatalog {
        self.skills.target_catalog()
    }
}
"#,
    );
    let snapshot = WorkspaceSnapshot::load(temp.path());
    let report = check_asset_service_delegates(&snapshot);
    assert!(
        report.violations.is_empty(),
        "violations: {:?}",
        report.violations
    );
}
