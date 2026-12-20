use super::*;
use crate::backend::domain::conversations::conversation_id_fragment;
use crate::backend::domain::memory::{MemoryTreeNode, NodeStatus, ProjectMemoryState, TopicTree};
use crate::backend::domain::{
    stable_id, ConversationSourceKind, ConversationStream, ConversationSyncMode,
    NormalizedConversationSession, NormalizedConversationTurn,
};
use crate::backend::store::import_conversation_sessions_advanced_sqlx;
use chrono::{Duration, Utc};
use std::collections::BTreeSet;
use uuid::Uuid;

const SOURCE_A: &str = "source-a";
const CLAIMED_NATIVE_ID: &str = "11111111-1111-1111-1111-111111111111";

struct Fixture {
    service: AppService,
    db_path: PathBuf,
    root: PathBuf,
    tenant_id: String,
    source: ConversationStream,
    ids: FixtureIds,
}

#[derive(Default)]
struct FixtureIds {
    parent: String,
    child: String,
    noise: String,
    memory: String,
    zombie: String,
    migrated: String,
}

impl Fixture {
    async fn open() -> Self {
        let root = std::env::temp_dir().join(format!("assetiweave-cleanup-{}", Uuid::new_v4()));
        let db_path = root.join("db").join("app.db");
        std::fs::create_dir_all(db_path.parent().unwrap()).unwrap();
        let service = AppService::open_with_db_path(db_path.clone())
            .await
            .expect("open app service");
        let tenant_id = "default".to_string();
        let source = build_source();
        let mut fixture = Self {
            service,
            db_path,
            root,
            tenant_id,
            source,
            ids: FixtureIds::default(),
        };
        fixture.seed().await;
        fixture
    }

    fn pool(&self) -> &sqlx::SqlitePool {
        self.service.pool()
    }

    async fn seed_source(&self) {
        crate::backend::store::upsert_conversation_stream_sqlx(self.pool(), &self.source)
            .await
            .expect("seed source");
    }

    async fn seed(&mut self) {
        self.seed_source().await;
        let now = Utc::now();
        let recent = now.to_rfc3339();
        let stale = (now - Duration::seconds(30 * 86_400)).to_rfc3339();

        self.ids.parent = session_id(SOURCE_A, "parent");
        self.ids.child = session_id(SOURCE_A, "parent:subagent:child");
        self.ids.noise = session_id(SOURCE_A, "noise-hi");
        self.ids.memory = session_id(SOURCE_A, "memory-noise");
        self.ids.zombie = session_id(SOURCE_A, "zombie");
        self.ids.migrated = session_id(SOURCE_A, CLAIMED_NATIVE_ID);

        self.insert_session("parent", "parent session", false, &recent, "user", None)
            .await;
        self.insert_session(
            "parent:subagent:child",
            "child subagent",
            false,
            &recent,
            "subagent",
            Some(json!({ "parent_session_id": self.ids.parent })),
        )
        .await;
        self.insert_session("noise-hi", "noise hi", false, &recent, "user", None)
            .await;
        self.insert_session("memory-noise", "memory noise", false, &recent, "user", None)
            .await;
        self.insert_session("zombie", "stale missing", true, &stale, "user", None)
            .await;
        self.insert_session(CLAIMED_NATIVE_ID, "migrated", true, &recent, "user", None)
            .await;

        self.insert_turn(&self.ids.parent, 0, "refactor the parser module")
            .await;
        self.insert_turn(&self.ids.parent, 1, "now add more tests")
            .await;
        self.insert_turn(&self.ids.child, 0, "child work").await;
        self.insert_turn(&self.ids.noise, 0, "hi").await;
        self.insert_turn(&self.ids.memory, 0, "ping").await;
        self.insert_turn(&self.ids.zombie, 0, "old question").await;
        self.insert_turn(&self.ids.migrated, 0, "old native question")
            .await;

        self.insert_part(&self.ids.parent, 0, "tool").await;
        self.insert_part(&self.ids.child, 0, "tool").await;

        let mut state = ProjectMemoryState::new("demo-project");
        let mut tree = TopicTree::new("topic-1", "Demo topic");
        tree.insert_node(
            MemoryTreeNode {
                id: format!("{}#T0", conversation_id_fragment(&self.ids.memory)),
                parent_id: None,
                topic_id: "topic-1".to_string(),
                summary: "remembered ping".to_string(),
                status: NodeStatus::Completed,
                source_session_id: self.ids.memory.clone(),
                turn_index: 0,
                turn_started_at: None,
                created_at: recent.clone(),
                updated_at: recent,
            },
            true,
        );
        state.topic_trees.insert("topic-1".to_string(), tree);
        self.service
            .memory_storage()
            .write_project_state_atomic("demo-project", &state)
            .expect("write memory state");
    }

    async fn insert_session(
        &self,
        external_id: &str,
        title: &str,
        missing: bool,
        imported_at: &str,
        execution_origin: &str,
        execution_purpose: Option<serde_json::Value>,
    ) {
        let sid_hint = session_id(SOURCE_A, external_id);
        let user_visible = i64::from(execution_origin != "subagent");
        let parent_session_id = execution_purpose
            .as_ref()
            .and_then(|v| v.get("parent_session_id")?.as_str())
            .and_then(crate::backend::domain::conversations::id::parse_canonical_session_id_parts)
            .map(|(head, _)| head);
        let purpose_str = execution_purpose.map(|value| value.to_string());
        crate::backend::store::test_support::seed_three_tier_session_sqlx(
            self.pool(),
            &crate::backend::store::test_support::SeedSessionRow {
                kind: crate::backend::domain::ConversationRecordKind::Session,
                id_hint: &sid_hint,
                source_id: SOURCE_A,
                adapter_id: "codex",
                external_id,
                title,
                missing: i64::from(missing),
                created_at: imported_at,
                imported_at,
                updated_at: Some(imported_at),
                started_at: Some(imported_at),
                execution_origin,
                execution_purpose: purpose_str.as_deref(),
                user_visible,
                parent_session_id,
                ..Default::default()
            },
        )
        .await
        .expect("insert session");
    }

    async fn insert_turn(&self, session_id: &str, turn_index: i64, prompt: &str) {
        let (head, _) =
            crate::backend::domain::conversations::id::parse_canonical_session_id_parts(session_id)
                .expect("canonical session id");
        let now = Utc::now().to_rfc3339();
        crate::backend::store::test_support::seed_three_tier_turn_sqlx(
            self.pool(),
            &crate::backend::store::test_support::SeedTurnRow {
                kind: crate::backend::domain::ConversationRecordKind::Session,
                session_id: head,
                canonical_session_id: session_id,
                turn_index,
                prompt,
                started_at: &now,
                imported_at: &now,
                ..Default::default()
            },
        )
        .await
        .expect("insert turn");
    }

    async fn insert_part(&self, session_id: &str, turn_index: i64, kind: &str) {
        let (head, _) =
            crate::backend::domain::conversations::id::parse_canonical_session_id_parts(session_id)
                .expect("canonical session id");
        let qa_row = sqlx::query(
            "SELECT codec, qa_blob FROM conversation_turn_qa WHERE session_id = ?1 AND turn_index = ?2",
        )
        .bind(head.as_slice())
        .bind(turn_index)
        .fetch_one(self.pool())
        .await
        .expect("load turn qa for part");
        let qa = crate::backend::store::conversations::three_tier::decode_turn_qa_row(&qa_row)
            .expect("decode turn qa");
        let mut tx = crate::backend::store::begin_immediate(self.pool())
            .await
            .expect("begin tx");
        sqlx::query("DELETE FROM conversation_turns WHERE session_id = ?1 AND turn_index = ?2")
            .bind(head.as_slice())
            .bind(turn_index)
            .execute(&mut *tx)
            .await
            .expect("delete old turn");
        tx.commit().await.expect("commit delete");
        let now = Utc::now().to_rfc3339();
        crate::backend::store::test_support::seed_three_tier_turn_sqlx(
            self.pool(),
            &crate::backend::store::test_support::SeedTurnRow {
                kind: crate::backend::domain::ConversationRecordKind::Session,
                session_id: head,
                canonical_session_id: session_id,
                turn_index,
                prompt: &qa.p,
                response: qa.r.as_deref(),
                started_at: &now,
                imported_at: &now,
                parts: vec![crate::backend::domain::conversations::triad::TriadPart {
                    part_index: 0,
                    kind: kind.to_string(),
                    content: Some("tool output".to_string()),
                    attrs_json: None,
                    translated_text: None,
                }],
                ..Default::default()
            },
        )
        .await
        .expect("insert turn with part");
    }

    async fn cleanup(&self, params: ConversationCleanupParams) -> ConversationCleanupReport {
        self.service
            .cleanup_conversations(params)
            .await
            .expect("cleanup conversations")
    }

    async fn session_exists(&self, session_id: &str) -> bool {
        let Some((head, _)) =
            crate::backend::domain::conversations::id::parse_canonical_session_id_parts(session_id)
        else {
            return false;
        };
        sqlx::query_scalar::<_, i64>(
            "SELECT EXISTS(SELECT 1 FROM conversation_sessions WHERE session_id = ?1)",
        )
        .bind(head.as_slice())
        .fetch_one(self.pool())
        .await
        .expect("session exists")
            == 1
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
        let _ = std::fs::remove_file(self.db_path.with_extension("sqlite-wal"));
        let _ = std::fs::remove_file(self.db_path.with_extension("sqlite-shm"));
    }
}

fn session_id(source_id: &str, external_id: &str) -> String {
    stable_id("conversation-session", &[source_id, external_id])
}

fn build_source() -> ConversationStream {
    let now = Utc::now().to_rfc3339();
    ConversationStream {
        id: SOURCE_A.to_string(),
        adapter_id: "codex".to_string(),
        name: "cleanup source".to_string(),
        kind: ConversationSourceKind::Directory,
        location: "/tmp/cleanup-sessions".to_string(),
        config_json: None,
        created_at: now.clone(),
        updated_at: now,
    }
}

#[tokio::test]
async fn dry_run_is_zero_write_and_lists_targets() {
    let fixture = Fixture::open().await;
    let before = database_fingerprint(fixture.pool(), &fixture.tenant_id).await;

    let report = fixture
        .cleanup(ConversationCleanupParams {
            session_ids: vec![fixture.ids.noise.clone()],
            dry_run: false,
            confirm: false,
            ..Default::default()
        })
        .await;

    assert!(report.dry_run);
    assert!(!report.confirm);
    assert_eq!(report.resolved_count, 1);
    assert_eq!(report.targets.len(), 1);
    assert_eq!(report.targets[0].session_id, fixture.ids.noise);
    assert_eq!(report.deleted, ConversationCleanupDeleted::default());
    assert_eq!(report.tombstoned_count, 0);
    assert_eq!(report.index_status, "dry_run");
    assert!(report.post_check.is_none());

    // 显式 --dry-run 语义即使带 confirm 也零写入。
    let report = fixture
        .cleanup(ConversationCleanupParams {
            session_ids: vec![fixture.ids.noise.clone()],
            dry_run: true,
            confirm: true,
            ..Default::default()
        })
        .await;
    assert!(report.dry_run);

    let after = database_fingerprint(fixture.pool(), &fixture.tenant_id).await;
    assert_eq!(
        before, after,
        "dry-run must not change sessions, turns, parts, tombstones or search revision"
    );
    assert!(fixture.session_exists(&fixture.ids.noise).await);
}

#[tokio::test]
async fn confirmed_cleanup_cascades_and_reports_counts() {
    let fixture = Fixture::open().await;
    let before_revision = read_revision(fixture.pool(), &fixture.tenant_id).await;

    let report = fixture
        .cleanup(ConversationCleanupParams {
            session_ids: vec![fixture.ids.parent.clone()],
            confirm: true,
            ..Default::default()
        })
        .await;

    assert!(!report.dry_run);
    assert_eq!(report.resolved_count, 1);
    assert_eq!(report.deleted.sessions, 2);
    assert_eq!(report.deleted.subagent_sessions, 1);
    assert_eq!(report.deleted.turns, 3);
    assert_eq!(report.deleted.parts, 2);
    assert_eq!(report.tombstoned_count, 1);
    assert!(report.not_found.is_empty());

    let post_check = report.post_check.expect("post check runs on confirm");
    assert_eq!(post_check.orphan_turns, 0);
    assert_eq!(post_check.orphan_parts, 0);

    assert!(!fixture.session_exists(&fixture.ids.parent).await);
    assert!(
        !fixture.session_exists(&fixture.ids.child).await,
        "subagent child must be cascade deleted"
    );

    let after_revision = read_revision(fixture.pool(), &fixture.tenant_id).await;
    assert_eq!(after_revision, before_revision + 1);
    assert_eq!(report.search_revision, Some(after_revision));
    assert!(matches!(
        report.index_status.as_str(),
        "stale_scheduled" | "ready"
    ));

    let tombstones: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM conversation_cleanup_tombstones")
            .fetch_one(fixture.pool())
            .await
            .expect("count tombstones");
    assert_eq!(tombstones, 1);
}

#[tokio::test]
async fn memory_anchored_sessions_are_protected_unless_forced() {
    let fixture = Fixture::open().await;

    let report = fixture
        .cleanup(ConversationCleanupParams {
            session_ids: vec![fixture.ids.memory.clone()],
            confirm: true,
            ..Default::default()
        })
        .await;
    assert_eq!(report.resolved_count, 0);
    assert_eq!(report.skipped_protected.len(), 1);
    assert_eq!(report.skipped_protected[0].session_id, fixture.ids.memory);
    assert_eq!(
        report.skipped_protected[0].reason,
        "referenced by a project memory topic-tree anchor"
    );
    assert!(fixture.session_exists(&fixture.ids.memory).await);

    let report = fixture
        .cleanup(ConversationCleanupParams {
            session_ids: vec![fixture.ids.memory.clone()],
            confirm: true,
            force_referenced: true,
            ..Default::default()
        })
        .await;
    assert_eq!(report.resolved_count, 1);
    assert!(report.skipped_protected.is_empty());
    assert!(report.targets[0].memory_referenced);
    assert!(!fixture.session_exists(&fixture.ids.memory).await);
}

#[tokio::test]
async fn category_path_reuses_classification_and_skips_protected() {
    let fixture = Fixture::open().await;

    let report = fixture
        .cleanup(ConversationCleanupParams {
            categories: vec!["low_value_noise".to_string()],
            confirm: false,
            ..Default::default()
        })
        .await;
    assert!(report.dry_run);
    // 噪声命中 noise-hi；memory-noise 虽命中但被记忆锚点保护。
    assert_eq!(report.resolved_count, 1);
    assert_eq!(report.targets[0].session_id, fixture.ids.noise);
    assert_eq!(report.skipped_protected.len(), 1);
    assert_eq!(report.skipped_protected[0].session_id, fixture.ids.memory);
    assert_eq!(
        report.targets[0].category.as_deref(),
        Some("low_value_noise")
    );
}

#[tokio::test]
async fn not_found_identifiers_do_not_fail_the_command() {
    let fixture = Fixture::open().await;

    let report = fixture
        .cleanup(ConversationCleanupParams {
            session_ids: vec![
                "conversation-session-0000000000000000".to_string(),
                "deadbeef".to_string(),
            ],
            confirm: true,
            ..Default::default()
        })
        .await;
    assert_eq!(report.resolved_count, 0);
    assert_eq!(report.not_found.len(), 2);
    assert_eq!(report.index_status, "noop");
    assert_eq!(report.tombstoned_count, 0);
}

#[tokio::test]
async fn short_id_resolves_to_full_session() {
    let fixture = Fixture::open().await;
    let short = conversation_id_fragment(&fixture.ids.noise);

    let report = fixture
        .cleanup(ConversationCleanupParams {
            session_ids: vec![short],
            confirm: false,
            ..Default::default()
        })
        .await;
    assert_eq!(report.resolved_count, 1);
    assert_eq!(report.targets[0].session_id, fixture.ids.noise);
}

#[tokio::test]
async fn empty_or_conflicting_selection_is_rejected() {
    let fixture = Fixture::open().await;

    let empty = fixture
        .service
        .cleanup_conversations(ConversationCleanupParams::default())
        .await
        .expect_err("empty selection must be rejected");
    assert!(matches!(empty, AppError::Validation(_)), "{empty:?}");

    let both = fixture
        .service
        .cleanup_conversations(ConversationCleanupParams {
            session_ids: vec![fixture.ids.noise.clone()],
            categories: vec!["low_value_noise".to_string()],
            ..Default::default()
        })
        .await
        .expect_err("session + category must be rejected");
    assert!(matches!(both, AppError::Validation(_)), "{both:?}");

    let no_match = fixture
        .service
        .cleanup_conversations(ConversationCleanupParams {
            categories: vec!["missing_stale".to_string()],
            noise: ConversationNoisePolicyParams {
                stale_grace_days: Some(0),
                ..Default::default()
            },
            confirm: false,
            session_ids: vec![],
            ..Default::default()
        })
        .await
        .expect("cleanup missing_stale");
    // 宽限 0 时 zombie 与 migrated 都会命中 missing_stale，属于非空选择。
    assert_eq!(no_match.resolved_count, 2);

    let unknown = fixture
        .service
        .cleanup_conversations(ConversationCleanupParams {
            categories: vec!["not_a_category".to_string()],
            ..Default::default()
        })
        .await
        .expect_err("unknown category must be rejected");
    assert!(matches!(unknown, AppError::Validation(_)), "{unknown:?}");
}

#[tokio::test]
async fn cleanup_prevents_resurrection_on_full_sync() {
    let fixture = Fixture::open().await;

    fixture
        .cleanup(ConversationCleanupParams {
            session_ids: vec![fixture.ids.noise.clone()],
            confirm: true,
            ..Default::default()
        })
        .await;
    assert!(!fixture.session_exists(&fixture.ids.noise).await);

    let normalized = NormalizedConversationSession {
        external_id: "noise-hi".to_string(),
        title: Some("noise hi".to_string()),
        turns: vec![NormalizedConversationTurn {
            turn_index: 0,
            prompt: "hi".to_string(),
            ..Default::default()
        }],
        ..Default::default()
    };
    let discovered: BTreeSet<String> = ["noise-hi".to_string()].into_iter().collect();
    let source = fixture.source.clone();

    import_conversation_sessions_advanced_sqlx(
        fixture.pool(),
        &source,
        &[normalized],
        Some(&discovered),
        Vec::new(),
        Vec::new(),
        None,
        None,
        0,
        None,
        ConversationSyncMode::Full,
        false,
        None,
        &mut |_, _| {},
    )
    .await
    .expect("full sync import");

    assert!(
        !fixture.session_exists(&fixture.ids.noise).await,
        "tombstoned session must not be resurrected by a full sync"
    );
}

async fn read_revision(pool: &sqlx::SqlitePool, _tenant_id: &str) -> i64 {
    sqlx::query_scalar::<_, i64>("SELECT source_revision FROM conversation_search_index_state")
        .fetch_optional(pool)
        .await
        .expect("read revision")
        .unwrap_or(0)
}

async fn database_fingerprint(pool: &sqlx::SqlitePool, _tenant_id: &str) -> String {
    let sessions: Vec<(Vec<u8>, i64, String, Option<String>)> = sqlx::query_as(
        "SELECT session_id, missing, imported_at, updated_at FROM conversation_sessions ORDER BY session_id",
    )
    .fetch_all(pool)
    .await
    .expect("snapshot sessions");
    let turns: Vec<(Vec<u8>, i64, Vec<u8>)> = sqlx::query_as(
        "SELECT session_id, turn_index, content_hash FROM conversation_turns ORDER BY session_id, turn_index",
    )
    .fetch_all(pool)
    .await
    .expect("snapshot turns");
    let qa: Vec<(Vec<u8>, i64, Vec<u8>)> = sqlx::query_as(
        "SELECT session_id, turn_index, qa_blob FROM conversation_turn_qa ORDER BY session_id, turn_index",
    )
    .fetch_all(pool)
    .await
    .expect("snapshot turn qa");
    let docs: Vec<(Vec<u8>, i64, Vec<u8>)> = sqlx::query_as(
        "SELECT session_id, turn_index, doc_blob FROM conversation_turn_docs ORDER BY session_id, turn_index",
    )
    .fetch_all(pool)
    .await
    .expect("snapshot turn docs");
    let parts: Vec<(Vec<u8>, Vec<u8>, i64, i64)> = sqlx::query_as(
        "SELECT id_key, session_id, turn_index, part_index FROM conversation_part_index ORDER BY id_key, session_id, turn_index, part_index",
    )
    .fetch_all(pool)
    .await
    .expect("snapshot parts");
    let tombstones: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM conversation_cleanup_tombstones")
            .fetch_one(pool)
            .await
            .expect("snapshot tombstones");
    let revision: Option<i64> =
        sqlx::query_scalar("SELECT source_revision FROM conversation_search_index_state")
            .fetch_optional(pool)
            .await
            .expect("snapshot revision");
    format!("{sessions:?}|{turns:?}|{qa:?}|{docs:?}|{parts:?}|{tombstones}|{revision:?}")
}
