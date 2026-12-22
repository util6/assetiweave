use super::*;

#[tokio::test(flavor = "multi_thread")]
async fn brand_icon_service_is_wired_through_app_service() {
    let root = std::env::temp_dir().join(format!(
        "assetiweave-service-brand-icons-{}",
        uuid::Uuid::new_v4()
    ));
    std::fs::create_dir_all(&root).expect("create temp dir");
    let service = AppService::open_with_db_path(root.join("app.db"))
        .await
        .expect("open service");
    let view = service.list_brand_icons().await.expect("list brand icons");
    assert!(view.icons.iter().any(|entry| entry.brand_key == "opencode"));
    drop(service);
    let _ = std::fs::remove_dir_all(root);
}
