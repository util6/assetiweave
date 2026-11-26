use serde_json::json;

use super::*;

#[test]
fn classic_batch_and_single_launch_shapes_are_parsed() {
    let batch = subagent_batch(&json!({
        "Subagents": [
            { "Role": "Researcher", "Prompt": "Find the API docs" },
            { "Role": "Writer", "Prompt": "Draft the summary" }
        ]
    }))
    .expect("batch");
    assert_eq!(batch.launches.len(), 2);
    assert_eq!(batch.title, "Researcher, Writer");
    assert!(batch.prompt.contains("Researcher\nFind the API docs"));
    assert!(batch.prompt.contains("Writer\nDraft the summary"));

    let single =
        subagent_batch(&json!({ "Role": "Reviewer", "Prompt": "Review it" })).expect("single");
    assert_eq!(single.title, "Reviewer");
    assert_eq!(single.prompt, "Review it");
}

#[test]
fn swarm_add_expands_workers_from_tasks_and_n() {
    let batch = subagent_batch(&json!({
        "action": "add",
        "name": "@scout",
        "role": "researcher",
        "brief": "Read the repo",
        "n": 3,
        "tasks": ["map modules", "find tests"]
    }))
    .expect("swarm");
    assert_eq!(batch.launches.len(), 3);
    assert_eq!(batch.launches[0].role, "@scout-1 (researcher)");
    assert_eq!(batch.launches[1].role, "@scout-2 (researcher)");
    assert_eq!(batch.launches[2].role, "@scout-3 (researcher)");
    assert_eq!(batch.launches[0].prompt, "Read the repo\n\nmap modules");
    assert_eq!(batch.launches[2].prompt, "Read the repo");
}

#[test]
fn swarm_add_clamps_untrusted_worker_counts() {
    let tasks = (0..200)
        .map(|index| format!("task {index}"))
        .collect::<Vec<_>>();
    let batch = subagent_batch(&json!({ "action": "add", "tasks": tasks })).expect("swarm");
    assert_eq!(batch.launches.len(), MAX_SWARM_ADD_LAUNCHES);
    assert_eq!(batch.launches[0].role, "Swarm worker 1");
    let huge = subagent_batch(&json!({ "action": "add", "n": 10_000 })).expect("swarm");
    assert_eq!(huge.launches.len(), MAX_SWARM_ADD_LAUNCHES);

    let single = subagent_batch(&json!({ "action": "add", "brief": "solo" })).expect("swarm");
    assert_eq!(single.launches.len(), 1);
    assert_eq!(single.title, "Swarm worker");
    assert_eq!(single.prompt, "solo");
}

#[test]
fn non_launching_shapes_yield_no_batch() {
    assert!(subagent_batch(&json!({ "Subagents": [] })).is_none());
    assert!(subagent_batch(&json!({ "action": "kill", "name": "scout" })).is_none());
    assert!(subagent_batch(&json!({ "Role": 1, "Prompt": "bad" })).is_none());
    assert!(subagent_batch(&json!({})).is_none());
}

#[test]
fn classification_respects_titles_and_mcp_meta() {
    let input = json!({ "Role": "Worker", "Prompt": "Do it" });
    for title in [
        "Running start_subagent",
        "Run invoke_subagent?",
        "Run invoke_subagent",
    ] {
        assert!(
            classify_subagent_tool_call(title, &input, false).is_some(),
            "{title}"
        );
    }
    assert!(classify_subagent_tool_call("Run ls", &input, false).is_none());
    assert!(classify_subagent_tool_call("Run invoke_subagent", &input, true).is_none());

    let swarm_add = json!({ "action": "add", "brief": "solo" });
    assert!(classify_subagent_tool_call("Run swarm", &swarm_add, false).is_some());

    assert!(
        classify_subagent_tool_call("Run swarm", &json!({ "action": "status" }), false).is_none()
    );
}

#[test]
fn identifiers_stay_contract_safe_for_long_tool_call_ids() {
    let short = subagent_identifier("call-1", 0);
    assert_eq!(short, "antigravity-call-1-0");
    let long = subagent_identifier(&"x".repeat(500), 2);
    assert!(long.len() <= 200);
    assert!(long.starts_with("antigravity-"));
    assert!(long.ends_with("-2"));
}

#[test]
fn prompt_summaries_are_single_line_and_bounded() {
    assert_eq!(
        prompt_summary("  first line \nsecond"),
        Some("first line".to_string())
    );
    assert_eq!(prompt_summary("\n\n"), None);
    let long = "y".repeat(300);
    let summary = prompt_summary(&long).expect("summary");
    assert!(summary.ends_with("..."));
    assert_eq!(summary.trim_end_matches('.').chars().count(), 200);
}
