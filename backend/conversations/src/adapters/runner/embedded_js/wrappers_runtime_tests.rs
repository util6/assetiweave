use super::*;
use uuid::Uuid;

#[test]
fn materialize_releases_bundled_wrappers_without_overwriting_existing_edits() {
    let root = std::env::temp_dir().join(format!("aiw-wrappers-rt-{}", Uuid::new_v4()));
    let _ = fs::remove_dir_all(&root);

    materialize_wrappers_runtime_scripts_at(&root).expect("materialize wrappers");
    assert!(root.join("t3code/wrapper.mjs").is_file());
    assert!(root.join("aionui/wrapper.mjs").is_file());
    assert!(root.join("web/wrapper.mjs").is_file());

    let custom_marker = "// hot-updated wrapper\n";
    fs::write(root.join("t3code/wrapper.mjs"), custom_marker).expect("write override");
    fs::remove_file(root.join("web/wrapper.mjs")).expect("remove web wrapper");

    materialize_wrappers_runtime_scripts_at(&root).expect("re-materialize wrappers");
    assert_eq!(
        fs::read_to_string(root.join("t3code/wrapper.mjs")).unwrap(),
        custom_marker
    );
    assert!(root.join("web/wrapper.mjs").is_file());

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn discover_in_dirs_prefers_earlier_override_and_filters_by_wraps() {
    let root = std::env::temp_dir().join(format!("aiw-wrappers-disc-{}", Uuid::new_v4()));
    let override_dir = root.join("override");
    let fallback_dir = root.join("fallback");
    fs::create_dir_all(override_dir.join("t3code")).unwrap();
    fs::create_dir_all(fallback_dir.join("t3code")).unwrap();
    fs::create_dir_all(fallback_dir.join("aionui")).unwrap();

    let t3_manifest = r#"{
        "schema_version": 1,
        "id": "t3code",
        "name": "T3",
        "version": "0.1.0",
        "protocol_version": 1,
        "kind": "wrapper",
        "wraps": ["codex", "antigravity"],
        "runtime": { "type": "embedded_js", "entry": "wrapper.mjs" },
        "capabilities": ["probe", "list_sessions", "read_session"],
        "input_kinds": ["sqlite"]
    }"#;
    let aionui_manifest = r#"{
        "schema_version": 1,
        "id": "aionui",
        "name": "AionUI",
        "version": "0.1.0",
        "protocol_version": 1,
        "kind": "wrapper",
        "wraps": ["antigravity"],
        "runtime": { "type": "embedded_js", "entry": "wrapper.mjs" },
        "capabilities": ["probe", "list_sessions", "read_session"],
        "input_kinds": ["live"]
    }"#;

    fs::write(
        override_dir.join("t3code/conversation-adapter.json"),
        t3_manifest,
    )
    .unwrap();
    fs::write(
        override_dir.join("t3code/wrapper.mjs"),
        "export function probe() { return {}; }",
    )
    .unwrap();
    fs::write(
        fallback_dir.join("t3code/conversation-adapter.json"),
        t3_manifest,
    )
    .unwrap();
    fs::write(
        fallback_dir.join("t3code/wrapper.mjs"),
        "export function probe() { return {}; }",
    )
    .unwrap();
    fs::write(
        fallback_dir.join("aionui/conversation-adapter.json"),
        aionui_manifest,
    )
    .unwrap();
    fs::write(
        fallback_dir.join("aionui/wrapper.mjs"),
        "export function probe() { return {}; }",
    )
    .unwrap();

    let codex_wrappers = discover_active_wrappers_for_driver_in_dirs(
        "codex",
        &[override_dir.clone(), fallback_dir.clone()],
    )
    .unwrap();
    assert_eq!(codex_wrappers.len(), 1);
    assert_eq!(codex_wrappers[0].manifest.id, "t3code");
    assert_eq!(
        codex_wrappers[0].manifest_dir,
        fs::canonicalize(override_dir.join("t3code")).unwrap()
    );

    let anti_wrappers =
        discover_active_wrappers_for_driver_in_dirs("antigravity", &[override_dir, fallback_dir])
            .unwrap();
    assert_eq!(
        anti_wrappers
            .iter()
            .map(|w| w.manifest.id.as_str())
            .collect::<Vec<_>>(),
        vec!["aionui", "t3code"]
    );

    let _ = fs::remove_dir_all(&root);
}
