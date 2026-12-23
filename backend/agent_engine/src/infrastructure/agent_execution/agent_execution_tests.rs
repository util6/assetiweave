use super::*;

#[test]
fn create_workspace_for_purpose_routes_to_category_subfolder() {
    let temp_root = std::env::temp_dir().join(format!("agent-runs-test-{}", uuid::Uuid::new_v4()));

    let translation_ws = backends::acp_prompt::create_workspace_for_purpose(
        &temp_root,
        Some(AiExecutionPurpose::Translation),
    )
    .expect("create translation workspace");
    assert!(translation_ws.exists());
    assert!(translation_ws.to_string_lossy().contains("translations"));

    let memory_ws = backends::acp_prompt::create_workspace_for_purpose(
        &temp_root,
        Some(AiExecutionPurpose::SessionMemory),
    )
    .expect("create memory workspace");
    assert!(memory_ws.exists());
    assert!(memory_ws.to_string_lossy().contains("memory"));

    let general_ws = backends::acp_prompt::create_workspace_for_purpose(
        &temp_root,
        Some(AiExecutionPurpose::PromptOptimization),
    )
    .expect("create general workspace");
    assert!(general_ws.exists());
    assert!(general_ws.to_string_lossy().contains("general"));

    let _ = std::fs::remove_dir_all(&temp_root);
}
