use super::*;

#[test]
fn conversation_search_result_cache_caps_at_four_and_refreshes_recency() {
    use crate::domain::ConversationSearchResult;

    let make_result = |query: &str| ConversationSearchResult {
        query: query.to_string(),
        record_kind: "session".to_string(),
        scope: crate::domain::ConversationSearchScope {
            record_kind: "session".to_string(),
            adapter_id: None,
            source_id: None,
            project_path: None,
            query: query.to_string(),
            content_types: Vec::new(),
            card_kinds: Vec::new(),
            semantic_roles: Vec::new(),
            include_prompts: true,
            include_cards: true,
            include_answers: true,
            since: None,
            until: None,
            timeline: false,
            limit: 20,
            offset: 0,
        },
        total_count: 0,
        hits: Vec::new(),
        backend: "tantivy".to_string(),
        incremental: None,
        content_type_counts: None,
        semantic_role_counts: None,
    };

    assert_eq!(CONVERSATION_SEARCH_CACHE_LIMIT, 4);
    let mut cache = ConversationSearchResultCache::default();
    for idx in 0..6 {
        cache.insert(format!("t{idx}"), make_result(&format!("q{idx}")));
    }
    assert_eq!(cache.entries.len(), 4);
    assert!(cache.get("t0").is_none());
    assert!(cache.get("t1").is_none());
    assert_eq!(cache.get("t2").unwrap().query, "q2");
    assert_eq!(cache.get("t5").unwrap().query, "q5");

    // Updating an existing task_id moves it to most-recent and keeps capacity at 4.
    cache.insert("t2".to_string(), make_result("q2-updated"));
    cache.insert("t6".to_string(), make_result("q6"));
    assert_eq!(cache.entries.len(), 4);
    assert!(cache.get("t3").is_none());
    assert_eq!(cache.get("t2").unwrap().query, "q2-updated");
    assert_eq!(cache.get("t6").unwrap().query, "q6");
}
