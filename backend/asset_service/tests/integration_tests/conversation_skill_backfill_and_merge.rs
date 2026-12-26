//! #536 [T06]: Integration tests verifying:
//! 1. ADR-0017 2-stage historical Skill backfill pipeline on both `missing = 1` normal sessions
//!    (leaving `prompt` and 32-byte `content_hash` bit-for-bit untouched) and `missing = 1` legacy
//!    Codex sessions (rescuing `codex.skill` as `legacy_card` and deleting the legacy part),
//!    emitting both stage IDs and bumping `StateDomain::Conversations`.
//! 2. `#483` cross-PC `ATTACH DATABASE` merge: commutativity, idempotency, older peer DB without
//!    `conversation_skill_invocations`, and leaving `skill_local_path_remappings` untouched.

use std::ffi::OsString;
use std::fs;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};

use asset_core::contracts::StateDomain;
use asset_core::db::load_state_revisions_sqlx;
use asset_core::tasks::stages;
use asset_service::conversations::{
    import_conversation_sessions_sqlx, stable_id, ConversationContentCardDescriptor,
    ConversationDatabaseMergeParams, ConversationPartKind, ConversationPartRole,
    ConversationSourceKind, ConversationStream, ConversationTurnListParams,
    NormalizedConversationPart, NormalizedConversationSession, NormalizedConversationTurn,
};
use asset_service::{AppService, RuntimeRole};
use uuid::Uuid;

static HOME_LOCK: Mutex<()> = Mutex::new(());

struct TempHome {
    root: PathBuf,
    prev_home: Option<OsString>,
    prev_db: Option<OsString>,
    _guard: MutexGuard<'static, ()>,
}

impl TempHome {
    fn new(prefix: &str) -> Self {
        let guard = HOME_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let root = std::env::temp_dir().join(format!("{prefix}-{}", Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        let prev_home = std::env::var_os("ASSETIWEAVE_HOME");
        let prev_db = std::env::var_os("ASSETIWEAVE_DB_PATH");
        std::env::set_var("ASSETIWEAVE_HOME", &root);
        std::env::set_var("ASSETIWEAVE_DB_PATH", root.join("test.sqlite"));
        Self {
            root,
            prev_home,
            prev_db,
            _guard: guard,
        }
    }
}

impl Drop for TempHome {
    fn drop(&mut self) {
        match &self.prev_home {
            Some(v) => std::env::set_var("ASSETIWEAVE_HOME", v),
            None => std::env::remove_var("ASSETIWEAVE_HOME"),
        }
        match &self.prev_db {
            Some(v) => std::env::set_var("ASSETIWEAVE_DB_PATH", v),
            None => std::env::remove_var("ASSETIWEAVE_DB_PATH"),
        }
        let _ = fs::remove_dir_all(&self.root);
    }
}

async fn seed_stream_and_session(
    service: &AppService,
    source_id: &str,
    adapter_id: &str,
    external_id: &str,
    missing: bool,
    turns: Vec<NormalizedConversationTurn>,
) {
    let pool = service.runtime.kernel().pool();
    let stream = ConversationStream {
        id: source_id.to_string(),
        adapter_id: adapter_id.to_string(),
        name: format!("Stream {source_id}"),
        kind: ConversationSourceKind::Directory,
        location: format!("/tmp/{source_id}"),
        config_json: None,
        created_at: "2026-12-26T00:00:00Z".to_string(),
        updated_at: "2026-12-26T00:00:00Z".to_string(),
    };
    service
        .conversations()
        .save_conversation_stream(&stream)
        .await
        .unwrap();
    let normalized = NormalizedConversationSession {
        external_id: external_id.to_string(),
        title: Some(format!("Session {external_id}")),
        project_path: Some("/repo/demo".to_string()),
        started_at: Some("2026-12-26T01:00:00Z".to_string()),
        updated_at: Some("2026-12-26T02:00:00Z".to_string()),
        source_locator: Some(format!("/tmp/{source_id}/{external_id}.jsonl")),
        source_fingerprint: Some(format!("fp-{external_id}")),
        execution_origin: None,
        execution_purpose: None,
        user_visible: Some(true),
        turns,
    };
    import_conversation_sessions_sqlx(pool, &stream, &[normalized], false)
        .await
        .unwrap();
    if missing {
        sqlx::query("UPDATE conversation_sessions SET missing = 1 WHERE external_id = ?1")
            .bind(external_id)
            .execute(pool)
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn skill_backfill_pipeline_rescues_missing_codex_cards_and_keeps_hashes_stable() {
    let temp = TempHome::new("aiw-536-backfill");
    let db_path = temp.root.join("test.sqlite");
    let host = AppService::bootstrap_runtime(db_path, RuntimeRole::Cli)
        .await
        .unwrap();
    let service = AppService::from_runtime(&host);
    let pool = host.kernel().pool();

    // 1. Missing normal session with inline $to-spec (docs unchanged -> content_hash MUST stay identical).
    seed_stream_and_session(
        &service,
        "opencode-missing",
        "opencode",
        "missing-inline-1",
        true,
        vec![NormalizedConversationTurn {
            external_id: Some("t0".to_string()),
            turn_index: 0,
            prompt: "Use $to-spec to plan".to_string(),
            title: None,
            started_at: Some("2026-12-26T01:00:00Z".to_string()),
            ended_at: Some("2026-12-26T01:01:00Z".to_string()),
            model: None,
            prompt_kind: None,
            prompt_tag: None,
            turn_kind: None,
            agent_role: None,
            parent_external_id: None,
            usage: None,
            parts: vec![NormalizedConversationPart {
                role: ConversationPartRole::Assistant,
                kind: ConversationPartKind::Text,
                text: Some("ok".to_string()),
                language: None,
                command: None,
                cwd: None,
                status: None,
                exit_code: None,
                command_label: None,
                source_execution_id: None,
                content_card: None,
                metadata_json: None,
            }],
            skill_mentions: Vec::new(),
        }],
    )
    .await;

    // 2. Missing legacy Codex session with a legacy codex.skill card and no inline mention.
    seed_stream_and_session(
        &service,
        "codex-missing",
        "codex",
        "missing-codex-legacy",
        true,
        vec![NormalizedConversationTurn {
            external_id: Some("t0".to_string()),
            turn_index: 0,
            prompt: "Review this patch".to_string(),
            title: None,
            started_at: Some("2026-12-26T01:00:00Z".to_string()),
            ended_at: Some("2026-12-26T01:01:00Z".to_string()),
            model: None,
            prompt_kind: None,
            prompt_tag: None,
            turn_kind: None,
            agent_role: None,
            parent_external_id: None,
            usage: None,
            parts: vec![
                NormalizedConversationPart {
                    role: ConversationPartRole::System,
                    kind: ConversationPartKind::Metadata,
                    text: Some("/other-pc/skills/legacy-review/SKILL.md".to_string()),
                    language: None,
                    command: None,
                    cwd: None,
                    status: None,
                    exit_code: None,
                    command_label: None,
                    source_execution_id: None,
                    content_card: Some(ConversationContentCardDescriptor {
                        schema_version: 1,
                        kind: "codex.skill".to_string(),
                        semantic_role: Some("skill".to_string()),
                        renderer: Some("path".to_string()),
                    }),
                    metadata_json: Some(
                        serde_json::json!({
                            "type": "skill",
                            "format": "path",
                            "skill_name": "legacy-review",
                            "skill_path": "/other-pc/skills/legacy-review/SKILL.md"
                        })
                        .to_string(),
                    ),
                },
                NormalizedConversationPart {
                    role: ConversationPartRole::Assistant,
                    kind: ConversationPartKind::Text,
                    text: Some("done".to_string()),
                    language: None,
                    command: None,
                    cwd: None,
                    status: None,
                    exit_code: None,
                    command_label: None,
                    source_execution_id: None,
                    content_card: None,
                    metadata_json: None,
                },
            ],
            skill_mentions: Vec::new(),
        }],
    )
    .await;

    // 3. Hidden subagent session (user_visible = 0) with inline $secret-skill must NEVER be backfilled.
    seed_stream_and_session(
        &service,
        "opencode-hidden",
        "opencode",
        "hidden-subagent-1",
        true,
        vec![NormalizedConversationTurn {
            external_id: Some("t0".to_string()),
            turn_index: 0,
            prompt: "Use $secret-skill internally".to_string(),
            title: None,
            started_at: Some("2026-12-26T01:00:00Z".to_string()),
            ended_at: Some("2026-12-26T01:01:00Z".to_string()),
            model: None,
            prompt_kind: None,
            prompt_tag: None,
            turn_kind: None,
            agent_role: None,
            parent_external_id: None,
            usage: None,
            parts: Vec::new(),
            skill_mentions: Vec::new(),
        }],
    )
    .await;
    sqlx::query(
        "UPDATE conversation_sessions SET user_visible = 0 WHERE external_id = 'hidden-subagent-1'",
    )
    .execute(pool)
    .await
    .unwrap();

    // Clear invocations to simulate pre-#535 historical rows.
    sqlx::query("DELETE FROM conversation_skill_invocations")
        .execute(pool)
        .await
        .unwrap();

    let codex_hash_before: Vec<u8> = sqlx::query_scalar(
        "SELECT t.content_hash FROM conversation_turns t \
         JOIN conversation_sessions s ON s.session_id = t.session_id \
         WHERE s.external_id = 'missing-codex-legacy' AND t.turn_index = 0",
    )
    .fetch_one(pool)
    .await
    .unwrap();

    let hash_before: Vec<u8> = sqlx::query_scalar(
        "SELECT t.content_hash FROM conversation_turns t \
         JOIN conversation_sessions s ON s.session_id = t.session_id \
         WHERE s.external_id = 'missing-inline-1' AND t.turn_index = 0",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    let conv_rev_before = load_state_revisions_sqlx(pool)
        .await
        .unwrap()
        .revision(StateDomain::Conversations);

    let handle = service
        .conversations()
        .start_conversation_skill_backfill_task()
        .unwrap();
    let summary = service
        .conversations()
        .wait_conversation_skill_backfill_task(&handle)
        .await
        .unwrap();
    assert!(summary.reprojected_sessions >= 2);
    assert!(summary.updated_sessions >= 2);
    assert_eq!(summary.failed_sessions, 0);

    let snapshot = host.kernel().task_runtime().get(&handle.task_id).unwrap();
    let stage_ids: Vec<&str> = snapshot.stages.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(
        stage_ids,
        vec![
            stages::CONVERSATION_SKILL_BACKFILL_RESYNC,
            stages::CONVERSATION_SKILL_BACKFILL_REPROJECT,
        ]
    );

    let conv_rev_after = load_state_revisions_sqlx(pool)
        .await
        .unwrap()
        .revision(StateDomain::Conversations);
    assert!(conv_rev_after > conv_rev_before);

    // Inline missing session: content_hash stays bit-for-bit identical and $to-spec is backfilled.
    let hash_after: Vec<u8> = sqlx::query_scalar(
        "SELECT t.content_hash FROM conversation_turns t \
         JOIN conversation_sessions s ON s.session_id = t.session_id \
         WHERE s.external_id = 'missing-inline-1' AND t.turn_index = 0",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    assert_eq!(hash_after, hash_before);

    let inline_slugs: Vec<String> = sqlx::query_scalar(
        "SELECT csi.skill_slug FROM conversation_skill_invocations csi \
         JOIN conversation_sessions s ON s.session_id = csi.session_id \
         WHERE s.external_id = 'missing-inline-1'",
    )
    .fetch_all(pool)
    .await
    .unwrap();
    assert_eq!(inline_slugs, vec!["to-spec"]);

    // Verify Option A: rescued `missing = 1` main sessions surface across overview, sessions page, and skill stats!
    sqlx::query(
        "INSERT INTO skill_sources (id, name, origin_type, root_path, enabled, priority, created_at, updated_at) \
         VALUES ('src-missing-check', 'Missing Check', 'git_repo', '/repos/missing-check', 1, 0, '2026-12-26T00:00:00Z', '2026-12-26T00:00:00Z')",
    )
    .execute(pool)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO skills (id, source_id, slug, name, relative_path, stored_path, entry_file, discovered_at, updated_at) \
         VALUES ('sk-to-spec-missing', 'src-missing-check', 'to-spec', 'to-spec', 'skills/to-spec', '/repos/missing-check/skills/to-spec', 'SKILL.md', '2026-12-26T00:00:00Z', '2026-12-26T00:00:00Z')",
    )
    .execute(pool)
    .await
    .unwrap();

    let missing_overview = service
        .conversations()
        .list_conversation_skill_invocation_overview(
            asset_service::conversations::ConversationSkillInvocationOverviewParams {
                query: Some("to-spec".to_string()),
                filter: Some("invoked".to_string()),
            },
        )
        .await
        .unwrap();
    let to_spec_summary = missing_overview
        .skills
        .iter()
        .find(|s| s.skill_id == "sk-to-spec-missing")
        .expect("rescued missing=1 session must surface in overview");
    assert_eq!(to_spec_summary.turn_count, 1);
    assert_eq!(to_spec_summary.session_count, 1);

    let missing_page = service
        .conversations()
        .list_conversation_skill_invocation_sessions(
            asset_service::conversations::ConversationSkillInvocationSessionsParams {
                skill_id: Some("sk-to-spec-missing".to_string()),
                raw_path_key: None,
                include_ambiguous: true,
                query: None,
                limit: Some(10),
                offset: Some(0),
            },
        )
        .await
        .unwrap();
    assert_eq!(missing_page.total_sessions, 1);
    assert!(!missing_page.has_more);
    assert_eq!(missing_page.next_offset, None);
    assert_eq!(
        missing_page.items[0].session_id,
        stable_id(
            "conversation-session",
            &["opencode-missing", "missing-inline-1"]
        )
    );

    let skill_stats = service.skills().get_skill_invocation_stats().await.unwrap();
    let to_spec_stat = skill_stats
        .by_skill_id
        .get("sk-to-spec-missing")
        .expect("rescued missing=1 session must surface in skill invocation stats");
    assert_eq!(to_spec_stat.turn_count, 1);
    assert_eq!(to_spec_stat.session_count, 1);

    // Legacy Codex session: codex.skill card rescued as legacy_card and stripped from turn detail.
    let rescued: Vec<(String, String, Option<String>)> = sqlx::query_as(
        "SELECT csi.skill_slug, csi.syntax_kind, csi.raw_skill_path \
         FROM conversation_skill_invocations csi \
         JOIN conversation_sessions s ON s.session_id = csi.session_id \
         WHERE s.external_id = 'missing-codex-legacy'",
    )
    .fetch_all(pool)
    .await
    .unwrap();
    assert_eq!(
        rescued,
        vec![(
            "legacy-review".to_string(),
            "legacy_card".to_string(),
            Some("/other-pc/skills/legacy-review/SKILL.md".to_string()),
        )]
    );

    let codex_sid = stable_id(
        "conversation-session",
        &["codex-missing", "missing-codex-legacy"],
    );
    let codex_turns = service
        .conversations()
        .list_conversation_turns(ConversationTurnListParams {
            session_id: codex_sid,
            query: None,
            limit: Some(10),
            offset: Some(0),
        })
        .await
        .unwrap();
    assert_eq!(codex_turns.len(), 1);
    assert_eq!(codex_turns[0].turn.prompt, "Review this patch");
    assert!(
        codex_turns[0].parts.iter().all(|part| part
            .content_card
            .as_ref()
            .is_none_or(|card| card.kind != "codex.skill")),
        "legacy codex.skill part must be stripped after rescue"
    );
    // Stripping the legacy codex.skill card modifies TurnDocV1, so content_hash legitimately updates.
    let codex_hash_after: Vec<u8> = sqlx::query_scalar(
        "SELECT t.content_hash FROM conversation_turns t \
         JOIN conversation_sessions s ON s.session_id = t.session_id \
         WHERE s.external_id = 'missing-codex-legacy' AND t.turn_index = 0",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    assert_ne!(codex_hash_after, codex_hash_before);

    // Hidden session (user_visible = 0) must stay excluded.
    let hidden_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM conversation_skill_invocations csi \
         JOIN conversation_sessions s ON s.session_id = csi.session_id \
         WHERE s.external_id = 'hidden-subagent-1'",
    )
    .fetch_one(pool)
    .await
    .unwrap();
    assert_eq!(hidden_count, 0);

    // Second backfill run MUST be strictly idempotent: rescued legacy_card stays intact!
    let handle2 = service
        .conversations()
        .start_conversation_skill_backfill_task()
        .unwrap();
    let summary2 = service
        .conversations()
        .wait_conversation_skill_backfill_task(&handle2)
        .await
        .unwrap();
    assert_eq!(summary2.updated_sessions, 0);
    assert_eq!(summary2.failed_sessions, 0);
    let rescued_after_second: Vec<(String, String, Option<String>)> = sqlx::query_as(
        "SELECT csi.skill_slug, csi.syntax_kind, csi.raw_skill_path \
         FROM conversation_skill_invocations csi \
         JOIN conversation_sessions s ON s.session_id = csi.session_id \
         WHERE s.external_id = 'missing-codex-legacy'",
    )
    .fetch_all(pool)
    .await
    .unwrap();
    assert_eq!(rescued_after_second, rescued);
}

#[tokio::test]
async fn cross_pc_merge_copies_skill_invocations_idempotently_and_never_merges_remappings() {
    let temp = TempHome::new("aiw-536-merge");
    let db_a = temp.root.join("pc-a.sqlite");
    let db_b = temp.root.join("pc-b.sqlite");

    let host_a = AppService::bootstrap_runtime(db_a.clone(), RuntimeRole::Cli)
        .await
        .unwrap();
    let svc_a = AppService::from_runtime(&host_a);
    let host_b = AppService::bootstrap_runtime(db_b.clone(), RuntimeRole::Cli)
        .await
        .unwrap();
    let svc_b = AppService::from_runtime(&host_b);

    // Seed machine-local remapping in PC B (must NEVER be copied into PC A).
    sqlx::query(
        "INSERT INTO skill_sources (id, name, origin_type, root_path, enabled, priority, created_at, updated_at) \
         VALUES ('local-b', 'Local B', 'local_folder', '/pc-b', 1, 0, '2026-12-26T00:00:00Z', '2026-12-26T00:00:00Z')",
    )
    .execute(host_b.kernel().pool())
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO skills (id, source_id, slug, name, relative_path, stored_path, entry_file, discovered_at, updated_at) \
         VALUES ('sk-b', 'local-b', 'local-b-skill', 'local-b-skill', 'local-b-skill', '/pc-b/s', 'SKILL.md', '2026-12-26T00:00:00Z', '2026-12-26T00:00:00Z')",
    )
    .execute(host_b.kernel().pool())
    .await
    .unwrap();
    svc_b
        .skills()
        .save_skill_local_path_remapping("/other/local/SKILL.md".to_string(), "sk-b".to_string())
        .await
        .unwrap();

    // Seed session with skill invocation in PC B.
    let turn_b = NormalizedConversationTurn {
        external_id: Some("t0".to_string()),
        turn_index: 0,
        prompt: "Use $tdd here".to_string(),
        title: None,
        started_at: Some("2026-12-26T01:00:00Z".to_string()),
        ended_at: Some("2026-12-26T01:01:00Z".to_string()),
        model: None,
        prompt_kind: None,
        prompt_tag: None,
        turn_kind: None,
        agent_role: None,
        parent_external_id: None,
        usage: None,
        parts: Vec::new(),
        skill_mentions: vec![asset_service::conversations::NormalizedSkillMention {
            slug: "tdd".to_string(),
            syntax_kind: "dollar".to_string(),
            raw_token: Some("$tdd".to_string()),
            char_start: Some(4),
            char_end: Some(8),
            explicit_path: Some("/pc-b/skills/tdd/SKILL.md".to_string()),
        }],
    };
    seed_stream_and_session(&svc_b, "src-b", "codex", "shared-b", false, vec![turn_b]).await;

    // First merge B -> A copies conversation_skill_invocations, leaves remappings untouched.
    let report1 = svc_a
        .conversations()
        .merge_conversation_database(ConversationDatabaseMergeParams {
            peer_db_path: db_b.display().to_string(),
            dry_run: false,
            yes: true,
        })
        .await
        .unwrap();
    assert_eq!(report1.conversations.sessions_inserted, 1);

    let inv_a: Vec<(String, String, Option<String>)> = sqlx::query_as(
        "SELECT skill_slug, syntax_kind, raw_skill_path FROM conversation_skill_invocations",
    )
    .fetch_all(host_a.kernel().pool())
    .await
    .unwrap();
    assert_eq!(
        inv_a,
        vec![(
            "tdd".to_string(),
            "dollar".to_string(),
            Some("/pc-b/skills/tdd/SKILL.md".to_string()),
        )]
    );
    let remaps_a: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM skill_local_path_remappings")
        .fetch_one(host_a.kernel().pool())
        .await
        .unwrap();
    assert_eq!(remaps_a, 0);

    // Second merge B -> A is idempotent (0 inserted, 0 replaced).
    let report2 = svc_a
        .conversations()
        .merge_conversation_database(ConversationDatabaseMergeParams {
            peer_db_path: db_b.display().to_string(),
            dry_run: false,
            yes: true,
        })
        .await
        .unwrap();
    assert_eq!(report2.conversations.sessions_inserted, 0);
    assert_eq!(report2.conversations.sessions_replaced, 0);

    // Merging from an older pre-#535 peer DB without conversation_skill_invocations succeeds gracefully.
    let db_old = temp.root.join("pc-old.sqlite");
    sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)")
        .execute(host_b.kernel().pool())
        .await
        .unwrap();
    host_b.kernel().pool().close().await;
    drop(svc_b);
    drop(host_b);
    fs::copy(&db_b, &db_old).unwrap();
    let old_pool = sqlx::SqlitePool::connect(&format!("sqlite://{}", db_old.display()))
        .await
        .unwrap();
    sqlx::query("DROP TABLE conversation_skill_invocations")
        .execute(&old_pool)
        .await
        .unwrap();
    sqlx::query("UPDATE conversation_sessions SET updated_at = '2026-12-26T05:00:00Z' WHERE external_id = 'shared-b'")
        .execute(&old_pool)
        .await
        .unwrap();
    sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)")
        .execute(&old_pool)
        .await
        .unwrap();
    old_pool.close().await;

    let report_old = svc_a
        .conversations()
        .merge_conversation_database(ConversationDatabaseMergeParams {
            peer_db_path: db_old.display().to_string(),
            dry_run: false,
            yes: true,
        })
        .await
        .unwrap();
    assert_eq!(report_old.conversations.sessions_replaced, 1);
    let inv_after_old: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM conversation_skill_invocations")
            .fetch_one(host_a.kernel().pool())
            .await
            .unwrap();
    assert_eq!(inv_after_old, 0);
}

#[tokio::test]
async fn cross_pc_merge_is_commutative_when_only_skill_invocations_differ() {
    let temp = TempHome::new("aiw-536-commute");
    let db_a = temp.root.join("pc-a.sqlite");
    let db_b = temp.root.join("pc-b.sqlite");

    let host_a = AppService::bootstrap_runtime(db_a.clone(), RuntimeRole::Cli)
        .await
        .unwrap();
    let svc_a = AppService::from_runtime(&host_a);
    let turn_with_skill = NormalizedConversationTurn {
        external_id: Some("t0".to_string()),
        turn_index: 0,
        prompt: "Use $tdd here".to_string(),
        title: None,
        started_at: Some("2026-12-26T01:00:00Z".to_string()),
        ended_at: Some("2026-12-26T01:01:00Z".to_string()),
        model: None,
        prompt_kind: None,
        prompt_tag: None,
        turn_kind: None,
        agent_role: None,
        parent_external_id: None,
        usage: None,
        parts: Vec::new(),
        skill_mentions: vec![asset_service::conversations::NormalizedSkillMention {
            slug: "tdd".to_string(),
            syntax_kind: "dollar".to_string(),
            raw_token: Some("$tdd".to_string()),
            char_start: Some(4),
            char_end: Some(8),
            explicit_path: Some("/pc-a/skills/tdd/SKILL.md".to_string()),
        }],
    };
    seed_stream_and_session(
        &svc_a,
        "src-shared",
        "codex",
        "same-hash",
        false,
        vec![turn_with_skill],
    )
    .await;

    // Clone PC A byte-for-byte into PC B, then wipe invocations on PC B so session/turn/content_hash match exactly.
    sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)")
        .execute(host_a.kernel().pool())
        .await
        .unwrap();
    let db_a_snapshot = temp.root.join("pc-a-copy.sqlite");
    fs::copy(&db_a, &db_a_snapshot).unwrap();
    fs::copy(&db_a, &db_b).unwrap();

    let host_b = AppService::bootstrap_runtime(db_b.clone(), RuntimeRole::Cli)
        .await
        .unwrap();
    let svc_b = AppService::from_runtime(&host_b);
    sqlx::query("DELETE FROM conversation_skill_invocations")
        .execute(host_b.kernel().pool())
        .await
        .unwrap();
    sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)")
        .execute(host_b.kernel().pool())
        .await
        .unwrap();

    // Merge A -> B (PC B gains invocation) and B -> A (PC A keeps invocation).
    let merge_a_into_b = svc_b
        .conversations()
        .merge_conversation_database(ConversationDatabaseMergeParams {
            peer_db_path: db_a_snapshot.display().to_string(),
            dry_run: false,
            yes: true,
        })
        .await
        .unwrap();
    assert_eq!(merge_a_into_b.conversations.sessions_replaced, 1);

    let db_b_empty = temp.root.join("pc-b-empty.sqlite");
    fs::copy(&db_a, &db_b_empty).unwrap();
    let empty_pool = sqlx::SqlitePool::connect(&format!("sqlite://{}", db_b_empty.display()))
        .await
        .unwrap();
    sqlx::query("DELETE FROM conversation_skill_invocations")
        .execute(&empty_pool)
        .await
        .unwrap();
    sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)")
        .execute(&empty_pool)
        .await
        .unwrap();
    empty_pool.close().await;

    let merge_b_into_a = svc_a
        .conversations()
        .merge_conversation_database(ConversationDatabaseMergeParams {
            peer_db_path: db_b_empty.display().to_string(),
            dry_run: false,
            yes: true,
        })
        .await
        .unwrap();
    assert_eq!(merge_b_into_a.conversations.sessions_replaced, 0);

    let inv_a: Vec<(String, String, Option<String>)> = sqlx::query_as(
        "SELECT skill_slug, syntax_kind, raw_skill_path FROM conversation_skill_invocations ORDER BY turn_index, occurrence_index",
    )
    .fetch_all(host_a.kernel().pool())
    .await
    .unwrap();
    let inv_b: Vec<(String, String, Option<String>)> = sqlx::query_as(
        "SELECT skill_slug, syntax_kind, raw_skill_path FROM conversation_skill_invocations ORDER BY turn_index, occurrence_index",
    )
    .fetch_all(host_b.kernel().pool())
    .await
    .unwrap();
    assert_eq!(inv_a, inv_b);
    assert_eq!(inv_a.len(), 1);
    assert_eq!(inv_a[0].0, "tdd");
}

#[tokio::test]
async fn cross_pc_merge_is_commutative_for_nullable_char_start_legacy_cards() {
    let temp = TempHome::new("aiw-536-commute-null");
    let db_a = temp.root.join("pc-a.sqlite");
    let db_b = temp.root.join("pc-b.sqlite");

    let host_a = AppService::bootstrap_runtime(db_a.clone(), RuntimeRole::Cli)
        .await
        .unwrap();
    let svc_a = AppService::from_runtime(&host_a);
    let turn_alpha = NormalizedConversationTurn {
        external_id: Some("t0".to_string()),
        turn_index: 0,
        prompt: "Review patch".to_string(),
        title: None,
        started_at: Some("2026-12-26T01:00:00Z".to_string()),
        ended_at: Some("2026-12-26T01:01:00Z".to_string()),
        model: None,
        prompt_kind: None,
        prompt_tag: None,
        turn_kind: None,
        agent_role: None,
        parent_external_id: None,
        usage: None,
        parts: Vec::new(),
        skill_mentions: vec![asset_service::conversations::NormalizedSkillMention {
            slug: "alpha".to_string(),
            syntax_kind: "legacy_card".to_string(),
            raw_token: Some("$alpha".to_string()),
            char_start: None,
            char_end: None,
            explicit_path: Some("/pc/skills/alpha/SKILL.md".to_string()),
        }],
    };
    seed_stream_and_session(
        &svc_a,
        "src-null",
        "codex",
        "same-null-hash",
        false,
        vec![turn_alpha],
    )
    .await;
    sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)")
        .execute(host_a.kernel().pool())
        .await
        .unwrap();

    let db_a_snap = temp.root.join("pc-a-snap.sqlite");
    fs::copy(&db_a, &db_a_snap).unwrap();
    fs::copy(&db_a, &db_b).unwrap();

    let host_b = AppService::bootstrap_runtime(db_b.clone(), RuntimeRole::Cli)
        .await
        .unwrap();
    let svc_b = AppService::from_runtime(&host_b);
    sqlx::query(
        "UPDATE conversation_skill_invocations \
         SET skill_slug = 'zeta', raw_token = '$zeta', raw_skill_path = '/pc/skills/zeta/SKILL.md'",
    )
    .execute(host_b.kernel().pool())
    .await
    .unwrap();
    sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)")
        .execute(host_b.kernel().pool())
        .await
        .unwrap();
    let db_b_snap = temp.root.join("pc-b-snap.sqlite");
    fs::copy(&db_b, &db_b_snap).unwrap();

    // Merge A -> B (B keeps 'zeta') and B -> A (A replaces 'alpha' with 'zeta').
    svc_b
        .conversations()
        .merge_conversation_database(ConversationDatabaseMergeParams {
            peer_db_path: db_a_snap.display().to_string(),
            dry_run: false,
            yes: true,
        })
        .await
        .unwrap();
    svc_a
        .conversations()
        .merge_conversation_database(ConversationDatabaseMergeParams {
            peer_db_path: db_b_snap.display().to_string(),
            dry_run: false,
            yes: true,
        })
        .await
        .unwrap();

    let slug_a: Vec<String> = sqlx::query_scalar(
        "SELECT skill_slug FROM conversation_skill_invocations ORDER BY turn_index, occurrence_index",
    )
    .fetch_all(host_a.kernel().pool())
    .await
    .unwrap();
    let slug_b: Vec<String> = sqlx::query_scalar(
        "SELECT skill_slug FROM conversation_skill_invocations ORDER BY turn_index, occurrence_index",
    )
    .fetch_all(host_b.kernel().pool())
    .await
    .unwrap();
    assert_eq!(slug_a, vec!["zeta"]);
    assert_eq!(slug_b, vec!["zeta"]);
}
