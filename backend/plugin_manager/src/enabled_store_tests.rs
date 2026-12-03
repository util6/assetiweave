use std::sync::Mutex;

use chrono::Utc;
use tempfile::TempDir;

use crate::error::PluginErrorKind;

use super::*;

const LEGACY_ID: &str = "io.github.util6.antigravity-session";
const BRAND_ID: &str = "com.assetiweave.antigravity-session";

fn temp_store() -> (TempDir, EnabledPluginsStore) {
    let home = TempDir::new().expect("temp home");
    let store = EnabledPluginsStore::new(home.path());
    (home, store)
}

fn write_raw(store: &EnabledPluginsStore, raw: &str) {
    std::fs::write(store.path(), raw).expect("write fixture");
}

#[test]
fn path_is_plugins_json_under_the_home() {
    let (home, store) = temp_store();

    assert_eq!(store.path(), home.path().join("plugins.json"));
    assert_eq!(PLUGINS_FILE_NAME, "plugins.json");
}

#[test]
fn a_fresh_state_is_empty_and_versioned() {
    let plugins = EnabledPlugins::default();

    assert_eq!(plugins.schema_version(), ENABLED_PLUGINS_SCHEMA_VERSION);
    assert_eq!(ENABLED_PLUGINS_SCHEMA_VERSION, 1);
    assert!(plugins.ids().is_empty());
    assert!(!plugins.is_enabled(BRAND_ID));
}

#[tokio::test]
async fn a_missing_file_is_an_empty_state_not_an_error() {
    let (_home, store) = temp_store();

    let plugins = store.load().await.expect("absent file is not an error");

    assert_eq!(plugins, EnabledPlugins::default());
}

#[tokio::test]
async fn an_empty_file_is_an_empty_state() {
    let (_home, store) = temp_store();
    write_raw(&store, "  \n");

    assert_eq!(
        store.load().await.expect("blank file"),
        EnabledPlugins::default()
    );
}

#[tokio::test]
async fn a_missing_plugins_key_is_an_empty_state() {
    let (_home, store) = temp_store();
    write_raw(&store, r#"{"schemaVersion":1}"#);

    let plugins = store.load().await.expect("no enabledPlugins key");
    assert!(plugins.ids().is_empty());
}

#[tokio::test]
async fn save_and_load_round_trip_the_documented_contract() {
    let (_home, store) = temp_store();
    let mut plugins = EnabledPlugins::default();
    plugins.enable(BRAND_ID).expect("valid id");

    store.save(&plugins).await.expect("save");
    let raw = std::fs::read_to_string(store.path()).expect("read back");
    let value: serde_json::Value = serde_json::from_str(&raw).expect("valid json");

    assert_eq!(value["schemaVersion"], 1);
    assert_eq!(value["enabledPlugins"], serde_json::json!([BRAND_ID]));
    assert_eq!(store.load().await.expect("load"), plugins);
}

#[tokio::test]
async fn repeated_saves_are_byte_identical() {
    let (_home, store) = temp_store();
    let mut plugins = EnabledPlugins::default();
    plugins.enable(BRAND_ID).expect("valid id");
    plugins.enable("com.assetiweave.other").expect("valid id");

    store.save(&plugins).await.expect("first save");
    let first = std::fs::read(store.path()).expect("read");
    store.save(&plugins).await.expect("second save");
    let second = std::fs::read(store.path()).expect("read");

    assert_eq!(first, second, "writing the same state twice must converge");
}

#[tokio::test]
async fn load_dedupes_and_normalises_legacy_ids() {
    let (_home, store) = temp_store();
    write_raw(
        &store,
        r#"{"schemaVersion":1,"enabledPlugins":[
            "io.github.util6.antigravity-session",
            "com.assetiweave.antigravity-session",
            "  com.assetiweave.other  ",
            ""
        ]}"#,
    );

    let plugins = store.load().await.expect("load fixture");

    assert_eq!(
        plugins.ids(),
        [BRAND_ID.to_string(), "com.assetiweave.other".to_string()]
    );
}

#[test]
fn enabling_twice_adds_one_entry() {
    let mut plugins = EnabledPlugins::default();

    plugins.enable(BRAND_ID).expect("first");
    plugins.enable(BRAND_ID).expect("second");
    plugins
        .enable(LEGACY_ID)
        .expect("legacy alias of the same plugin");

    assert_eq!(plugins.ids(), [BRAND_ID.to_string()]);
    assert!(plugins.is_enabled(LEGACY_ID));
}

#[test]
fn disabling_twice_is_a_no_op() {
    let mut plugins = EnabledPlugins::default();
    plugins.enable(BRAND_ID).expect("enable");

    assert!(plugins.disable(LEGACY_ID));
    assert!(!plugins.disable(BRAND_ID));
    assert!(plugins.ids().is_empty());
}

#[tokio::test]
async fn ids_with_path_separators_are_rejected() {
    let mut plugins = EnabledPlugins::default();

    for hostile in ["../escape", "a/b", "a\\b", "..", "line\nbreak"] {
        let error = plugins.enable(hostile).expect_err("hostile id");
        assert_eq!(error.kind(), PluginErrorKind::InvalidInput, "`{hostile}`");
        assert!(plugins.ids().is_empty());
    }
}

#[tokio::test]
async fn a_hostile_id_in_the_file_is_rejected_rather_than_loaded() {
    let (_home, store) = temp_store();
    write_raw(
        &store,
        r#"{"schemaVersion":1,"enabledPlugins":["../../escape"]}"#,
    );

    let error = store.load().await.expect_err("hostile id on disk");

    assert_eq!(error.kind(), PluginErrorKind::InvalidInput);
}

#[tokio::test]
async fn a_newer_schema_version_is_refused_and_left_untouched() {
    let (_home, store) = temp_store();
    write_raw(&store, r#"{"schemaVersion":2,"enabledPlugins":["x"]}"#);

    let error = store.load().await.expect_err("future schema");

    assert_eq!(error.kind(), PluginErrorKind::UnsupportedSchema);
    assert_eq!(
        std::fs::read_to_string(store.path()).expect("still there"),
        r#"{"schemaVersion":2,"enabledPlugins":["x"]}"#,
        "loading must never rewrite a file it does not understand"
    );
}

#[tokio::test]
async fn malformed_json_names_the_file() {
    let (_home, store) = temp_store();
    write_raw(&store, "{not json");

    let error = store.load().await.expect_err("corrupt file");

    assert_eq!(error.kind(), PluginErrorKind::CorruptState);
    assert!(error.to_string().contains("plugins.json"), "{error}");
}

#[tokio::test]
async fn saving_creates_the_home_and_leaves_no_temp_files() {
    let home = TempDir::new().expect("temp");
    let nested = home.path().join("deep").join("home");
    let store = EnabledPluginsStore::new(&nested);
    let mut plugins = EnabledPlugins::default();
    plugins.enable(BRAND_ID).expect("enable");

    store
        .save(&plugins)
        .await
        .expect("save into a missing home");

    let names: Vec<String> = std::fs::read_dir(&nested)
        .expect("read dir")
        .map(|entry| {
            entry
                .expect("entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    assert_eq!(names, ["plugins.json".to_string()]);
}

#[tokio::test]
async fn an_overwrite_never_exposes_a_partial_file() {
    let (_home, store) = temp_store();
    let mut seed = EnabledPlugins::default();
    seed.enable("com.assetiweave.seed").expect("enable");
    store.save(&seed).await.expect("seed");

    let writer = {
        let store = store.clone();
        async move {
            for index in 0..40 {
                let mut plugins = EnabledPlugins::default();
                plugins
                    .enable(&format!("com.assetiweave.plugin-{index}"))
                    .expect("enable");
                store.save(&plugins).await.expect("save");
            }
        }
    };
    let reader = {
        let store = store.clone();
        async move {
            for _ in 0..40 {
                let plugins = store
                    .load()
                    .await
                    .expect("a reader must never see a half file");
                assert_eq!(plugins.schema_version(), ENABLED_PLUGINS_SCHEMA_VERSION);
                tokio::task::yield_now().await;
            }
        }
    };

    tokio::join!(writer, reader);
}

#[tokio::test]
async fn set_enabled_is_a_read_modify_write() {
    let (_home, store) = temp_store();

    let enabled = store.set_enabled(BRAND_ID, true).await.expect("enable");
    assert!(enabled.is_enabled(BRAND_ID));

    let alias = store
        .set_enabled(LEGACY_ID, true)
        .await
        .expect("alias enable");
    assert_eq!(alias.ids(), [BRAND_ID.to_string()], "alias is idempotent");

    let disabled = store.set_enabled(BRAND_ID, false).await.expect("disable");
    assert!(disabled.ids().is_empty());
    assert_eq!(store.load().await.expect("persisted").ids(), disabled.ids());
}

#[tokio::test]
async fn from_env_roots_the_store_at_assetiweave_home() {
    static ENV_LOCK: Mutex<()> = Mutex::new(());
    let _guard = ENV_LOCK.lock().unwrap_or_else(|poison| poison.into_inner());
    let home = TempDir::new().expect("temp home");
    let previous = std::env::var_os("ASSETIWEAVE_HOME");
    std::env::set_var("ASSETIWEAVE_HOME", home.path());

    let store = EnabledPluginsStore::from_env().expect("from env");
    let path = store.path();

    match previous {
        Some(value) => std::env::set_var("ASSETIWEAVE_HOME", value),
        None => std::env::remove_var("ASSETIWEAVE_HOME"),
    }

    assert_eq!(
        path,
        home.path().join("plugins.json"),
        "tests must never touch the real ~/.assetiweave"
    );
}

#[tokio::test]
async fn offline_update_status_interoperates_with_the_store() {
    // Guards the shape #339 needs: a store plus a status, no shared mutable state.
    let (_home, store) = temp_store();
    store
        .set_enabled("com.assetiweave.antigravity-session", true)
        .await
        .expect("enable");
    let plugins = store.load().await.expect("load");

    assert!(plugins.is_enabled(BRAND_ID));
    assert_eq!(
        crate::UpdateStatus::offline(Utc::now()).title_key(),
        "plugin_status_offline"
    );
}
