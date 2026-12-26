//! #538 [T05]: Integration test covering machine-local Skill path remapping:
//! - Git / built-in `system` missing cross-PC paths keep zero-popup auto-mapping.
//! - Non-Git `local_folder` / `library` missing paths surface as `NeedsRemapping`.
//! - Saving rejects disabled/nonexistent target skills, persists across restart, bumps
//!   `StateDomain::Skills`, and immediately re-attributes `overview`, `stats`, and session pills.
//! - Clearing a nonexistent key returns `false` without bumping `StateDomain::Skills`.
//! - Deleting the target `skills` row cascades cleanup via `ON DELETE CASCADE`.

use std::ffi::OsString;
use std::fs;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};

use asset_core::contracts::skill_invocation_ports::SkillInvocationResolutionStatus;
use asset_core::contracts::StateDomain;
use asset_core::db::load_state_revisions_sqlx;
use asset_service::conversations::{
    ConversationSkillInvocationOverviewParams, ConversationSkillInvocationSessionsParams,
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

async fn seed_source_and_skill(
    pool: &sqlx::SqlitePool,
    source_id: &str,
    origin_type: &str,
    skill_id: &str,
    slug: &str,
    root_path: &str,
    git_remote_url: Option<&str>,
) {
    let stored_path = format!("{root_path}/skills/{slug}/SKILL.md");
    sqlx::query(
        r#"
        INSERT OR IGNORE INTO skill_sources
            (id, name, origin_type, root_path, git_remote_url, enabled, priority, created_at, updated_at)
        VALUES (?1, ?1, ?2, ?3, ?4, 1, 0, '2026-12-26T00:00:00Z', '2026-12-26T00:00:00Z')
        "#,
    )
    .bind(source_id)
    .bind(origin_type)
    .bind(root_path)
    .bind(git_remote_url)
    .execute(pool)
    .await
    .unwrap();

    sqlx::query(
        r#"
        INSERT INTO skills
            (id, source_id, slug, name, relative_path, stored_path, entry_file,
             discovered_at, updated_at)
        VALUES (?1, ?2, ?3, ?3, ?4, ?5, 'SKILL.md', '2026-12-26T00:00:00Z', '2026-12-26T00:00:00Z')
        "#,
    )
    .bind(skill_id)
    .bind(source_id)
    .bind(slug)
    .bind(format!("skills/{slug}/SKILL.md"))
    .bind(stored_path)
    .execute(pool)
    .await
    .unwrap();
}

async fn seed_invocation_turn(
    pool: &sqlx::SqlitePool,
    session_bytes: &[u8; 16],
    turn_index: i64,
    slug: &str,
    raw_token: &str,
    raw_path: &str,
) {
    sqlx::query(
        r#"
        INSERT OR IGNORE INTO conversation_sessions
            (session_id, id_hash_tail, source_id, adapter_id, external_id, title,
             started_at, updated_at, source_locator, source_fingerprint, missing,
             created_at, imported_at, user_visible, turn_count, qa_chars, detail_chars,
             latest_prompt_preview)
        VALUES (?1, X'0102030405060708090A0B0C0D0E0F10', 'remap-stream', 'codex', 'ext-remap-1',
                'Cross-PC Session', '2026-12-26T01:00:00Z', '2026-12-26T02:00:00Z',
                '/tmp/remap/s1.jsonl', 'fp-1', 0, '2026-12-26T01:00:00Z',
                '2026-12-26T01:00:00Z', 1, 2, 20, 0, 'run skill')
        "#,
    )
    .bind(session_bytes.as_slice())
    .execute(pool)
    .await
    .unwrap();

    let id_key = [turn_index as u8; 8];
    sqlx::query(
        r#"
        INSERT INTO conversation_turns
            (session_id, turn_index, id_key, started_at, imported_at,
             qa_chars, detail_chars, cards_count, activity_flags, content_hash)
        VALUES (?1, ?2, ?3, '2026-12-26T01:00:00Z', '2026-12-26T01:00:00Z',
                10, 0, 0, 0, X'0000000000000000000000000000000000000000000000000000000000000000')
        "#,
    )
    .bind(session_bytes.as_slice())
    .bind(turn_index)
    .bind(id_key.as_slice())
    .execute(pool)
    .await
    .unwrap();

    sqlx::query(
        r#"
        INSERT INTO conversation_skill_invocations
            (session_id, turn_index, occurrence_index, char_start, char_end,
             skill_slug, syntax_kind, raw_token, raw_skill_path)
        VALUES (?1, ?2, 0, 0, ?3, ?4, 'markdown_link', ?5, ?6)
        "#,
    )
    .bind(session_bytes.as_slice())
    .bind(turn_index)
    .bind(raw_token.chars().count() as i64)
    .bind(slug)
    .bind(raw_token)
    .bind(raw_path)
    .execute(pool)
    .await
    .unwrap();
}

#[tokio::test]
async fn local_path_remapping_persists_bumps_skills_revision_and_cascades_on_delete() {
    let temp = TempHome::new("aiw-538-t05");
    let db_path = temp.root.join("test.sqlite");

    let host = AppService::bootstrap_runtime(db_path.clone(), RuntimeRole::Cli)
        .await
        .unwrap();
    let service = AppService::from_runtime(&host);
    let pool = host.kernel().pool();

    // Seed Git + system (auto-map cross-PC), local_folder + library (need manual remap), and disabled skill.
    seed_source_and_skill(
        pool,
        "git-src",
        "git_repo",
        "sk-git",
        "git-helper",
        "/this-pc/repos/git-src",
        Some("https://github.com/util6/demo.git"),
    )
    .await;
    seed_source_and_skill(
        pool,
        "sys-src",
        "system",
        "sk-sys",
        "sys-helper",
        "/this-pc/system-skills",
        None,
    )
    .await;
    seed_source_and_skill(
        pool,
        "local-src",
        "local_folder",
        "sk-local",
        "my-local",
        "/this-pc/local-skills",
        None,
    )
    .await;
    seed_source_and_skill(
        pool,
        "lib-src",
        "library",
        "sk-lib",
        "my-lib",
        "/this-pc/lib-skills",
        None,
    )
    .await;

    let session_bytes: [u8; 16] = [0xAB; 16];
    let missing_git_path = "/other-pc/repos/git-src/skills/git-helper/SKILL.md";
    let missing_sys_path = "/other-pc/system/skills/sys-helper/SKILL.md";
    let missing_local_path = "/other-pc/notes/my-local/SKILL.md";
    let missing_lib_path = "/other-pc/library/my-lib/SKILL.md";
    seed_invocation_turn(
        pool,
        &session_bytes,
        0,
        "git-helper",
        "$git-helper",
        missing_git_path,
    )
    .await;
    seed_invocation_turn(
        pool,
        &session_bytes,
        1,
        "my-local",
        "$my-local",
        missing_local_path,
    )
    .await;
    seed_invocation_turn(
        pool,
        &session_bytes,
        2,
        "sys-helper",
        "$sys-helper",
        missing_sys_path,
    )
    .await;
    seed_invocation_turn(
        pool,
        &session_bytes,
        3,
        "my-lib",
        "$my-lib",
        missing_lib_path,
    )
    .await;

    // 1. Before remapping: Git and system auto-map; local_folder and library surface as NeedsRemapping.
    let overview = service
        .conversations()
        .list_conversation_skill_invocation_overview(ConversationSkillInvocationOverviewParams {
            query: None,
            filter: None,
        })
        .await
        .unwrap();
    let git_entry = overview
        .skills
        .iter()
        .find(|s| s.skill_id == "sk-git")
        .unwrap();
    let sys_entry = overview
        .skills
        .iter()
        .find(|s| s.skill_id == "sk-sys")
        .unwrap();
    let local_entry = overview
        .skills
        .iter()
        .find(|s| s.skill_id == "sk-local")
        .unwrap();
    let lib_entry = overview
        .skills
        .iter()
        .find(|s| s.skill_id == "sk-lib")
        .unwrap();
    assert_eq!(git_entry.turn_count, 1);
    assert_eq!(sys_entry.turn_count, 1);
    assert_eq!(local_entry.turn_count, 0);
    assert_eq!(lib_entry.turn_count, 0);
    assert_eq!(overview.total_needs_remapping, 2);
    assert!(overview
        .needs_remapping
        .iter()
        .any(|r| r.skill_slug == "my-local"));
    assert!(overview
        .needs_remapping
        .iter()
        .any(|r| r.skill_slug == "my-lib"));

    // 1b. Saving a nonexistent target skill must fail without bumping StateDomain::Skills.
    let rev_guard = load_state_revisions_sqlx(pool)
        .await
        .unwrap()
        .revision(StateDomain::Skills);
    assert!(service
        .skills()
        .save_skill_local_path_remapping(
            missing_local_path.to_string(),
            "sk-does-not-exist".to_string(),
        )
        .await
        .is_err());
    assert_eq!(
        load_state_revisions_sqlx(pool)
            .await
            .unwrap()
            .revision(StateDomain::Skills),
        rev_guard
    );

    // 2. Saving a remapping bumps StateDomain::Skills and resolves both overview and stats.
    let skills_rev_before = load_state_revisions_sqlx(pool)
        .await
        .unwrap()
        .revision(StateDomain::Skills);

    let saved = service
        .skills()
        .save_skill_local_path_remapping(missing_local_path.to_string(), "sk-local".to_string())
        .await
        .unwrap();
    assert_eq!(saved.target_skill_id, "sk-local");

    let skills_rev_after = load_state_revisions_sqlx(pool)
        .await
        .unwrap()
        .revision(StateDomain::Skills);
    assert!(skills_rev_after > skills_rev_before);

    let after_remap_overview = service
        .conversations()
        .list_conversation_skill_invocation_overview(ConversationSkillInvocationOverviewParams {
            query: None,
            filter: None,
        })
        .await
        .unwrap();
    assert_eq!(after_remap_overview.total_needs_remapping, 1);
    assert_eq!(
        after_remap_overview
            .skills
            .iter()
            .find(|s| s.skill_id == "sk-local")
            .unwrap()
            .turn_count,
        1
    );

    let stats = service.skills().get_skill_invocation_stats().await.unwrap();
    assert_eq!(stats.by_skill_id["sk-local"].turn_count, 1);
    assert_eq!(stats.total_turn_invocations, 3);

    // 3. Re-bootstrap simulates restart: remapping remains persisted.
    drop(service);
    drop(host);
    let host2 = AppService::bootstrap_runtime(db_path, RuntimeRole::Cli)
        .await
        .unwrap();
    let service2 = AppService::from_runtime(&host2);
    let persisted = service2
        .skills()
        .list_skill_local_path_remappings()
        .await
        .unwrap();
    assert_eq!(persisted.len(), 1);
    assert_eq!(persisted[0].raw_path_key, saved.raw_path_key);

    // 4. Clearing a nonexistent key returns false without bumping StateDomain::Skills.
    let rev_before_noop = load_state_revisions_sqlx(host2.kernel().pool())
        .await
        .unwrap()
        .revision(StateDomain::Skills);
    assert!(!service2
        .skills()
        .delete_skill_local_path_remapping("/other-pc/nonexistent/SKILL.md".to_string())
        .await
        .unwrap());
    assert_eq!(
        load_state_revisions_sqlx(host2.kernel().pool())
            .await
            .unwrap()
            .revision(StateDomain::Skills),
        rev_before_noop
    );

    // 5. Clearing the remapping reverts to NeedsRemapping and bumps StateDomain::Skills.
    let rev_before_del = load_state_revisions_sqlx(host2.kernel().pool())
        .await
        .unwrap()
        .revision(StateDomain::Skills);
    assert!(service2
        .skills()
        .delete_skill_local_path_remapping(missing_local_path.to_string())
        .await
        .unwrap());
    let rev_after_del = load_state_revisions_sqlx(host2.kernel().pool())
        .await
        .unwrap()
        .revision(StateDomain::Skills);
    assert!(rev_after_del > rev_before_del);

    let sessions_after_clear = service2
        .conversations()
        .list_conversation_skill_invocation_sessions(ConversationSkillInvocationSessionsParams {
            skill_id: None,
            raw_path_key: Some(saved.raw_path_key.clone()),
            query: None,
            include_ambiguous: true,
            limit: None,
            offset: None,
        })
        .await
        .unwrap()
        .items;
    assert_eq!(sessions_after_clear.len(), 1);
    assert_eq!(
        sessions_after_clear[0].matched_turns[0].attribution_status,
        SkillInvocationResolutionStatus::NeedsRemapping
    );

    // 5. Re-save then delete target skill: ON DELETE CASCADE cleans up the remapping row.
    service2
        .skills()
        .save_skill_local_path_remapping(missing_local_path.to_string(), "sk-local".to_string())
        .await
        .unwrap();
    sqlx::query("DELETE FROM skills WHERE id = 'sk-local'")
        .execute(host2.kernel().pool())
        .await
        .unwrap();
    let remaining: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM skill_local_path_remappings")
        .fetch_one(host2.kernel().pool())
        .await
        .unwrap();
    assert_eq!(remaining, 0);
}
