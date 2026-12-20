use super::*;
use crate::backend::domain::memory::{MemoryTreeNode, NodeStatus, ProjectMemoryState, TopicTree};
use crate::backend::domain::stable_id;
use chrono::{Duration, Utc};
use uuid::Uuid;

const SOURCE_A: &str = "source-a";
const SOURCE_B: &str = "source-b";
const CLAIMED_NATIVE_ID: &str = "11111111-1111-1111-1111-111111111111";

struct Fixture {
    service: AppService,
    db_path: PathBuf,
    root: PathBuf,
    tenant_id: String,
    ids: FixtureIds,
}

#[derive(Default)]
struct FixtureIds {
    normal: String,
    zombie: String,
    migrated: String,
    noise_hi: String,
    noise_with_tool: String,
    noise_with_subagent: String,
    memory_noise: String,
    longer_prompt: String,
    other_source_noise: String,
}

impl Fixture {
    async fn open() -> Self {
        let root =
            std::env::temp_dir().join(format!("assetiweave-cleanup-candidates-{}", Uuid::new_v4()));
        let db_path = root.join("db").join("app.db");
        std::fs::create_dir_all(db_path.parent().unwrap()).unwrap();
        let service = AppService::open_with_db_path(db_path.clone())
            .await
            .expect("open app service");
        let tenant_id = "default".to_string();
        let mut fixture = Self {
            service,
            db_path,
            root,
            tenant_id,
            ids: FixtureIds::default(),
        };
        fixture.seed().await;
        fixture
    }

    fn pool(&self) -> &sqlx::SqlitePool {
        self.service.pool()
    }

    async fn seed(&mut self) {
        let now = Utc::now();
        let recent = now.to_rfc3339();
        let stale = (now - Duration::seconds(30 * 86_400)).to_rfc3339();

        self.ids.normal = session_id(SOURCE_A, "normal");
        self.ids.zombie = session_id(SOURCE_A, "zombie");
        self.ids.migrated = session_id(SOURCE_A, CLAIMED_NATIVE_ID);
        self.ids.noise_hi = session_id(SOURCE_A, "noise-hi");
        self.ids.noise_with_tool = session_id(SOURCE_A, "noise-with-tool");
        self.ids.noise_with_subagent = session_id(SOURCE_A, "noise-with-subagent");
        self.ids.memory_noise = session_id(SOURCE_A, "memory-noise");
        self.ids.longer_prompt = session_id(SOURCE_A, "longer-prompt");
        self.ids.other_source_noise = session_id(SOURCE_B, "other-source-noise");

        self.insert_session(
            SOURCE_A,
            "normal",
            "normal session",
            false,
            &recent,
            &recent,
            "user",
            None,
        )
        .await;
        self.insert_session(
            SOURCE_A,
            "zombie",
            "stale missing session",
            true,
            &stale,
            &stale,
            "user",
            None,
        )
        .await;
        self.insert_session(
            SOURCE_A,
            CLAIMED_NATIVE_ID,
            "old native uuid",
            true,
            &recent,
            &recent,
            "user",
            None,
        )
        .await;
        self.insert_session(
            SOURCE_A, "noise-hi", "noise hi", false, &recent, &recent, "user", None,
        )
        .await;
        self.insert_session(
            SOURCE_A,
            "noise-with-tool",
            "noise with tool",
            false,
            &recent,
            &recent,
            "user",
            None,
        )
        .await;
        self.insert_session(
            SOURCE_A,
            "noise-with-subagent",
            "noise with subagent",
            false,
            &recent,
            &recent,
            "user",
            None,
        )
        .await;
        self.insert_session(
            SOURCE_A,
            "memory-noise",
            "memory referenced noise",
            false,
            &recent,
            &recent,
            "user",
            None,
        )
        .await;
        self.insert_session(
            SOURCE_A,
            "longer-prompt",
            "longer prompt",
            false,
            &recent,
            &recent,
            "user",
            None,
        )
        .await;
        self.insert_session(
            SOURCE_B,
            "other-source-noise",
            "other source noise",
            false,
            &recent,
            &recent,
            "user",
            None,
        )
        .await;

        // 子代理会话：它自身 hidden，但存在即说明父会话有实质派生。
        self.insert_session(
            SOURCE_A,
            "noise-with-subagent:subagent:child",
            "child subagent",
            false,
            &recent,
            &recent,
            "subagent",
            Some(serde_json::json!({ "parent_session_id": self.ids.noise_with_subagent })),
        )
        .await;

        self.insert_turn(&self.ids.normal, 0, "refactor the parser module")
            .await;
        self.insert_turn(&self.ids.normal, 1, "add more tests")
            .await;
        self.insert_turn(&self.ids.zombie, 0, "old question").await;
        self.insert_turn(&self.ids.migrated, 0, "old native question")
            .await;
        self.insert_turn(&self.ids.noise_hi, 0, "hi").await;
        self.insert_turn(&self.ids.noise_with_tool, 0, "hi").await;
        self.insert_turn(&self.ids.noise_with_subagent, 0, "hi")
            .await;
        self.insert_turn(&self.ids.memory_noise, 0, "ping").await;
        self.insert_turn(
            &self.ids.longer_prompt,
            0,
            "Please carefully review the entire parser implementation.",
        )
        .await;
        self.insert_turn(&self.ids.other_source_noise, 0, "hello")
            .await;

        self.insert_part(&self.ids.noise_with_tool, 0, "tool").await;

        // 记忆锚点：只引用 memory-noise，验证「仍入列但被保护」。
        let mut state = ProjectMemoryState::new("demo-project");
        let mut tree = TopicTree::new("topic-1", "Demo topic");
        tree.insert_node(
            MemoryTreeNode {
                id: format!("{}#T0", self.service_short_id(&self.ids.memory_noise)),
                parent_id: None,
                topic_id: "topic-1".to_string(),
                summary: "remembered ping".to_string(),
                status: NodeStatus::Completed,
                source_session_id: self.ids.memory_noise.clone(),
                turn_index: 0,
                turn_started_at: None,
                created_at: recent.clone(),
                updated_at: recent.clone(),
            },
            true,
        );
        state.topic_trees.insert("topic-1".to_string(), tree);
        self.service
            .memory_storage()
            .write_project_state_atomic("demo-project", &state)
            .expect("write memory state");
    }

    fn service_short_id(&self, session_id: &str) -> String {
        crate::backend::domain::conversations::conversation_id_fragment(session_id)
    }

    #[allow(clippy::too_many_arguments)]
    async fn insert_session(
        &self,
        source_id: &str,
        external_id: &str,
        title: &str,
        missing: bool,
        updated_at: &str,
        imported_at: &str,
        execution_origin: &str,
        execution_purpose: Option<serde_json::Value>,
    ) {
        let sid_hint = session_id(source_id, external_id);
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
                source_id,
                adapter_id: "codex",
                external_id,
                title,
                missing: i64::from(missing),
                created_at: imported_at,
                imported_at,
                updated_at: Some(updated_at),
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

    /// 插入带正文回答的单轮，用于验证「短问候 + 长产出」不被误判为噪声。
    async fn insert_turn_with_response(
        &self,
        session_id: &str,
        turn_index: i64,
        prompt: &str,
        response: &str,
    ) {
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
                response: Some(response),
                started_at: &now,
                imported_at: &now,
                ..Default::default()
            },
        )
        .await
        .expect("insert turn with response");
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

    async fn candidates(
        &self,
        params: ConversationCleanupCandidateParams,
    ) -> ConversationCleanupCandidateReport {
        self.service
            .list_conversation_cleanup_candidates(params)
            .await
            .expect("list cleanup candidates")
    }

    fn default_params(&self) -> ConversationCleanupCandidateParams {
        ConversationCleanupCandidateParams {
            noise: ConversationNoisePolicyParams {
                claimed_native_ids: vec![CLAIMED_NATIVE_ID.to_string()],
                ..Default::default()
            },
            ..Default::default()
        }
    }

    fn category_of(
        &self,
        report: &ConversationCleanupCandidateReport,
        session_id: &str,
    ) -> Option<ConversationCleanupCandidateCategory> {
        report
            .items
            .iter()
            .find(|item| item.session_id == session_id)
            .map(|item| item.category)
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

#[tokio::test]
async fn classifies_three_categories_and_protects_memory_anchors() {
    let fixture = Fixture::open().await;
    let report = fixture.candidates(fixture.default_params()).await;

    assert_eq!(
        fixture.category_of(&report, &fixture.ids.migrated),
        Some(ConversationCleanupCandidateCategory::MissingMigrated)
    );
    assert_eq!(
        fixture.category_of(&report, &fixture.ids.zombie),
        Some(ConversationCleanupCandidateCategory::MissingStale)
    );
    assert_eq!(
        fixture.category_of(&report, &fixture.ids.noise_hi),
        Some(ConversationCleanupCandidateCategory::LowValueNoise)
    );
    assert_eq!(
        fixture.category_of(&report, &fixture.ids.memory_noise),
        Some(ConversationCleanupCandidateCategory::LowValueNoise)
    );

    // 正常会话、带工具执行的单轮、派生过子代理的单轮、长首轮都不入列。
    for excluded in [
        &fixture.ids.normal,
        &fixture.ids.noise_with_tool,
        &fixture.ids.noise_with_subagent,
        &fixture.ids.longer_prompt,
    ] {
        assert!(
            fixture.category_of(&report, excluded).is_none(),
            "session {excluded} must not be a candidate"
        );
    }

    assert_eq!(report.summary.category_counts.missing_migrated, 1);
    assert_eq!(report.summary.category_counts.missing_stale, 1);
    assert_eq!(report.summary.category_counts.low_value_noise, 3);
    assert_eq!(report.total_count, 5);
    assert_eq!(report.returned_count, 5);
    assert_eq!(report.summary.protected_count, 1);

    let memory_candidate = report
        .items
        .iter()
        .find(|item| item.session_id == fixture.ids.memory_noise)
        .expect("memory referenced candidate must stay listed");
    assert!(memory_candidate.memory_referenced);
    assert!(memory_candidate.protected);
    assert_eq!(memory_candidate.first_prompt.as_deref(), Some("ping"));

    let noise_candidate = report
        .items
        .iter()
        .find(|item| item.session_id == fixture.ids.noise_hi)
        .expect("plain noise must be listed");
    assert!(!noise_candidate.memory_referenced);
    assert!(!noise_candidate.protected);

    // 可回收体积排除被保护候选。
    let protected_bytes = memory_candidate.estimated_bytes;
    assert_eq!(
        report.summary.estimated_bytes,
        report.summary.reclaimable_bytes + protected_bytes
    );

    // 未传认领集合：missing_migrated 必须为空，而不是把旧 UUID 误判为僵尸。
    let without_claims = fixture
        .candidates(ConversationCleanupCandidateParams::default())
        .await;
    assert_eq!(without_claims.summary.category_counts.missing_migrated, 0);
    assert!(without_claims
        .items
        .iter()
        .all(|item| item.category != ConversationCleanupCandidateCategory::MissingMigrated));
    assert_eq!(
        fixture.category_of(&without_claims, &fixture.ids.migrated),
        None,
        "a recently-missing claimable session must not fall back to missing_stale"
    );

    // 按分类筛选只保留目标分类。
    let only_noise = fixture
        .candidates(ConversationCleanupCandidateParams {
            categories: vec!["low_value_noise".to_string()],
            ..fixture.default_params()
        })
        .await;
    assert_eq!(only_noise.total_count, 3);
    assert!(only_noise
        .items
        .iter()
        .all(|item| item.category == ConversationCleanupCandidateCategory::LowValueNoise));

    // 按来源筛选排除其它来源的同形噪声。
    let only_source_a = fixture
        .candidates(ConversationCleanupCandidateParams {
            source_id: Some(SOURCE_A.to_string()),
            ..fixture.default_params()
        })
        .await;
    assert!(only_source_a
        .items
        .iter()
        .all(|item| item.source_id == SOURCE_A));
    assert_eq!(only_source_a.total_count, 4);

    // 分页不改变总计，只截断返回页。
    let paged = fixture
        .candidates(ConversationCleanupCandidateParams {
            limit: Some(1),
            offset: Some(1),
            ..fixture.default_params()
        })
        .await;
    assert_eq!(paged.total_count, 5);
    assert_eq!(paged.returned_count, 1);
    assert_eq!(paged.limit, Some(1));
    assert_eq!(paged.offset, 1);

    // 宽限期为 0 时所有 missing 都可判为僵尸语义（用于脚本显式放开）。
    let immediate_stale = fixture
        .candidates(ConversationCleanupCandidateParams {
            noise: ConversationNoisePolicyParams {
                stale_grace_days: Some(0),
                ..Default::default()
            },
            ..ConversationCleanupCandidateParams::default()
        })
        .await;
    assert_eq!(immediate_stale.summary.category_counts.missing_stale, 2);

    // 阈值可配置：调大字符阈值后，长首轮也会命中低价值规则。
    let relaxed = fixture
        .candidates(ConversationCleanupCandidateParams {
            noise: ConversationNoisePolicyParams {
                low_value_max_chars: Some(80),
                ..Default::default()
            },
            ..fixture.default_params()
        })
        .await;
    assert_eq!(
        fixture.category_of(&relaxed, &fixture.ids.longer_prompt),
        Some(ConversationCleanupCandidateCategory::LowValueNoise)
    );

    // 词表可覆盖：把 hi 从词表移除且字符阈值收紧后，hi 不再命中。
    let overridden = fixture
        .candidates(ConversationCleanupCandidateParams {
            noise: ConversationNoisePolicyParams {
                low_value_keywords: vec!["ping".to_string()],
                low_value_max_chars: Some(1),
                ..Default::default()
            },
            ..fixture.default_params()
        })
        .await;
    assert_eq!(
        fixture.category_of(&overridden, &fixture.ids.noise_hi),
        None
    );
    assert_eq!(
        fixture.category_of(&overridden, &fixture.ids.memory_noise),
        Some(ConversationCleanupCandidateCategory::LowValueNoise)
    );
}

#[tokio::test]
async fn candidate_scan_is_read_only_and_keeps_search_revision() {
    let fixture = Fixture::open().await;
    let before = database_fingerprint(fixture.pool(), &fixture.tenant_id).await;

    let report = fixture.candidates(fixture.default_params()).await;
    assert_eq!(report.total_count, 5);
    // 再跑一次，确保重复预览也不会产生任何写入。
    let _ = fixture
        .candidates(ConversationCleanupCandidateParams {
            categories: vec!["missing_stale".to_string()],
            ..fixture.default_params()
        })
        .await;

    let after = database_fingerprint(fixture.pool(), &fixture.tenant_id).await;
    assert_eq!(
        before, after,
        "candidate scan must not change conversation rows, tombstones or search revision"
    );
}

/// F1 回归：清理候选盘点绝不能物理改写/删除记忆与 Markdown 文件。
///
/// 预置一个只有历史未折叠 slug、没有规范 slug 文件的记忆状态；跑候选盘点后
/// 该文件及其 Markdown 投影必须原样保留（内容与 mtime 均不变），规范 slug 文件
/// 绝不能凭空创建；但历史文件里的锚点仍必须被识别为受保护。
#[tokio::test]
async fn candidate_scan_never_touches_legacy_memory_files() {
    let fixture = Fixture::open().await;
    let storage = fixture.service.memory_storage();

    let prefix = crate::backend::application::memory::legacy_project_slug_prefix()
        .expect("host home prefix must resolve for this test");
    let canonical = "isolated-legacy-project";
    let legacy_slug = format!("{prefix}-{canonical}");

    let now = Utc::now().to_rfc3339();
    let mut legacy_state = ProjectMemoryState::new(&legacy_slug);
    let mut tree = TopicTree::new("legacy-topic", "Legacy topic");
    tree.insert_node(
        MemoryTreeNode {
            id: format!("{}#T0", fixture.service_short_id(&fixture.ids.noise_hi)),
            parent_id: None,
            topic_id: "legacy-topic".to_string(),
            summary: "legacy anchored hi".to_string(),
            status: NodeStatus::Completed,
            source_session_id: fixture.ids.noise_hi.clone(),
            turn_index: 0,
            turn_started_at: None,
            created_at: now.clone(),
            updated_at: now.clone(),
        },
        true,
    );
    legacy_state
        .topic_trees
        .insert("legacy-topic".to_string(), tree);

    let legacy_json = storage.state_project_file(&legacy_slug);
    let legacy_md = storage.projects_dir().join(format!("{legacy_slug}.md"));
    storage
        .write_project_state_atomic(&legacy_slug, &legacy_state)
        .expect("write legacy state");
    storage
        .write_markdown_atomic(
            format!("projects/{legacy_slug}.md"),
            "# legacy markdown projection\n",
        )
        .expect("write legacy markdown");

    assert!(!storage.state_project_file(canonical).exists());

    let json_before = std::fs::read(&legacy_json).expect("read legacy json");
    let md_before = std::fs::read(&legacy_md).expect("read legacy markdown");
    let json_mtime_before = std::fs::metadata(&legacy_json).unwrap().modified().unwrap();
    let md_mtime_before = std::fs::metadata(&legacy_md).unwrap().modified().unwrap();

    // 跑候选盘点（内部会装载记忆引用索引）。
    let report = fixture.candidates(fixture.default_params()).await;

    // 合并视图生效：仅存在于历史文件里的锚点仍被识别为受保护。
    let noise_hi = report
        .items
        .iter()
        .find(|item| item.session_id == fixture.ids.noise_hi)
        .expect("noise-hi remains a low-value candidate");
    assert!(
        noise_hi.memory_referenced,
        "legacy memory anchor must still be seen without writing files"
    );
    assert!(noise_hi.protected);

    // 历史文件仍在、内容与 mtime 均未变。
    assert!(legacy_json.exists());
    assert!(legacy_md.exists());
    assert_eq!(std::fs::read(&legacy_json).unwrap(), json_before);
    assert_eq!(std::fs::read(&legacy_md).unwrap(), md_before);
    assert_eq!(
        std::fs::metadata(&legacy_json).unwrap().modified().unwrap(),
        json_mtime_before
    );
    assert_eq!(
        std::fs::metadata(&legacy_md).unwrap().modified().unwrap(),
        md_mtime_before
    );

    // 规范 slug 文件绝不能被创建。
    assert!(
        !storage.state_project_file(canonical).exists(),
        "read-only candidate scan must not materialize the canonical memory file"
    );
}

/// L1 回归：短问候但产出体积达到阈值时不得判为 `low_value_noise`。
#[tokio::test]
async fn short_prompt_with_large_output_is_not_low_value_noise() {
    let fixture = Fixture::open().await;
    let recent = Utc::now().to_rfc3339();
    let big_id = session_id(SOURCE_A, "short-prompt-long-output");
    fixture
        .insert_session(
            SOURCE_A,
            "short-prompt-long-output",
            "short prompt long output",
            false,
            &recent,
            &recent,
            "user",
            None,
        )
        .await;
    fixture
        .insert_turn_with_response(&big_id, 0, "hi", &"x".repeat(5000))
        .await;

    // 默认 4096 字节护栏：产出 5000 字节，单轮 `hi` 也不判噪声。
    let default_report = fixture.candidates(fixture.default_params()).await;
    assert_eq!(
        fixture.category_of(&default_report, &big_id),
        None,
        "a short greeting with large output must not be low-value noise"
    );
    // 小体量的普通噪声仍应被识别，证明护栏不是一刀切关闭。
    assert_eq!(
        fixture.category_of(&default_report, &fixture.ids.noise_hi),
        Some(ConversationCleanupCandidateCategory::LowValueNoise)
    );

    // 把体积上限抬高到产出之上后，才会重新落入噪声。
    let relaxed = fixture
        .candidates(ConversationCleanupCandidateParams {
            noise: ConversationNoisePolicyParams {
                low_value_max_bytes: Some(100_000),
                ..Default::default()
            },
            ..fixture.default_params()
        })
        .await;
    assert_eq!(
        fixture.category_of(&relaxed, &big_id),
        Some(ConversationCleanupCandidateCategory::LowValueNoise)
    );
}

#[tokio::test]
async fn rejects_unknown_category() {
    let fixture = Fixture::open().await;
    let error = fixture
        .service
        .list_conversation_cleanup_candidates(ConversationCleanupCandidateParams {
            categories: vec!["not_a_category".to_string()],
            ..Default::default()
        })
        .await
        .expect_err("unknown category must be rejected");
    assert!(
        matches!(error, AppError::Validation(_)),
        "expected validation error, got {error:?}"
    );
}

/// 共享噪声参数用 `#[serde(flatten)]` 嵌入，反序列化形状必须仍是扁平字段
/// （camelCase alias 也要照旧生效），否则会改变 #309 固化的契约。
#[test]
fn noise_policy_params_keep_flat_json_shape() {
    let parsed: ConversationCleanupCandidateParams = serde_json::from_value(serde_json::json!({
        "sourceId": "source-a",
        "categories": ["low_value_noise"],
        "claimedNativeIds": ["native-1"],
        "staleGraceDays": 3,
        "lowValueMaxTurns": 2,
        "lowValueMaxChars": 9,
        "lowValueMaxBytes": 1024,
        "lowValueKeywords": ["ping"],
        "limit": 10,
        "offset": 2
    }))
    .expect("flat JSON must deserialize into the nested noise policy");

    assert_eq!(parsed.source_id.as_deref(), Some("source-a"));
    assert_eq!(parsed.categories, vec!["low_value_noise".to_string()]);
    assert_eq!(parsed.limit, Some(10));
    assert_eq!(parsed.offset, Some(2));
    assert_eq!(
        parsed.noise.claimed_native_ids,
        vec!["native-1".to_string()]
    );
    assert_eq!(parsed.noise.stale_grace_days, Some(3));
    assert_eq!(parsed.noise.low_value_max_turns, Some(2));
    assert_eq!(parsed.noise.low_value_max_chars, Some(9));
    assert_eq!(parsed.noise.low_value_max_bytes, Some(1024));
    assert_eq!(parsed.noise.low_value_keywords, vec!["ping".to_string()]);
}

async fn database_fingerprint(pool: &sqlx::SqlitePool, _tenant_id: &str) -> String {
    let sessions: Vec<(Vec<u8>, i64, String, Option<String>)> = sqlx::query_as(
        r#"
        SELECT session_id, missing, imported_at, updated_at
        FROM conversation_sessions
        ORDER BY session_id
        "#,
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
            .expect("snapshot search revision");

    format!("{sessions:?}|{turns:?}|{qa:?}|{docs:?}|{parts:?}|{tombstones}|{revision:?}")
}
