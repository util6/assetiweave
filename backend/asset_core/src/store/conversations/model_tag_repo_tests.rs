use super::*;
use crate::backend::domain::conversations::model_tags::ModelTagTone;
use crate::backend::store::conversations::local_pricing_repo::{
    get_local_model_pricing_sqlx, upsert_local_model_tag_ids_sqlx,
};
use crate::backend::store::test_support::create_test_pool;

fn tag(id: &str, name: &str, color_tone: ModelTagTone) -> ModelTagDefinitionDto {
    ModelTagDefinitionDto {
        id: id.to_string(),
        name: name.to_string(),
        color_tone,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn save_load_and_transactional_delete_clears_dangling_refs() {
    let pool = create_test_pool().await;
    let _tenant = "tag-repo-t1";

    assert!(load_model_tags_sqlx(&pool)
        .await
        .expect("empty load")
        .is_empty());

    let catalog = vec![
        tag("tag_plan", "规划", ModelTagTone::Primary),
        tag("tag_exec", "执行", ModelTagTone::Neutral),
    ];
    save_model_tags_sqlx(&pool, &catalog)
        .await
        .expect("save catalog");
    assert_eq!(load_model_tags_sqlx(&pool).await.expect("reload"), catalog);

    upsert_local_model_tag_ids_sqlx(
        &pool,
        "claude-opus-4-6",
        &["tag_plan".to_string(), "tag_exec".to_string()],
    )
    .await
    .expect("tag opus");
    upsert_local_model_tag_ids_sqlx(&pool, "gpt-4o-mini", &["tag_plan".to_string()])
        .await
        .expect("tag mini");

    let remaining = delete_model_tag_sqlx(&pool, "tag_plan")
        .await
        .expect("delete tag_plan");
    assert_eq!(
        remaining,
        vec![tag("tag_exec", "执行", ModelTagTone::Neutral)]
    );

    let opus = get_local_model_pricing_sqlx(&pool, "claude-opus-4-6")
        .await
        .expect("load opus")
        .expect("opus row");
    assert_eq!(opus.tag_ids, vec!["tag_exec"]);

    let mini = get_local_model_pricing_sqlx(&pool, "gpt-4o-mini")
        .await
        .expect("load mini")
        .expect("mini row");
    assert!(mini.tag_ids.is_empty());

    let raw_mini_json: Option<String> =
        sqlx::query_scalar("SELECT tag_ids_json FROM local_model_pricing WHERE base_model_id = ?")
            .bind("gpt-4o-mini")
            .fetch_one(&pool)
            .await
            .expect("fetch raw json");
    assert_eq!(
        raw_mini_json, None,
        "all tags removed must persist SQL NULL"
    );

    let err = delete_model_tag_sqlx(&pool, "tag_missing")
        .await
        .expect_err("missing tag must return NotFound");
    assert!(matches!(err, StoreError::NotFound(_)));
}
