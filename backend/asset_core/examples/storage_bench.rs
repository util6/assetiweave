use asset_core::domain::{
    ConversationPartKind, ConversationPartRole, ConversationRecordKind, ConversationSourceKind,
    ConversationStream, NormalizedConversationPart, NormalizedConversationSession,
    NormalizedConversationTurn,
};
use asset_core::infrastructure::search::conversation::{
    search_generation_index, search_generation_session_ids, ConversationCardQuery,
    ConversationSessionQuery,
};
use asset_core::store::conversations::conversation_repo::{
    import_conversation_sessions_sqlx, list_conversation_sessions_filtered_sqlx,
    load_conversation_block_detail_sqlx, load_conversation_session_detail_sqlx,
    load_session_model_turn_counts_sqlx, resolve_conversation_session_id_prefix_sqlx,
    resolve_conversation_turn_id_prefix_sqlx, resolve_outline_target_sqlx,
    upsert_conversation_stream_sqlx, ConversationSessionListFilter,
};
use asset_core::store::conversations::three_tier::load_session_outline_qa_sqlx;
use asset_core::store::conversations::ConversationsMigrationHook;
use asset_core::store::{open_migrated_database_with_hooks, Database, DatabasePoolProfile};
use chrono::Utc;
use serde::Serialize;
use sqlx::Row;
use sqlx::SqlitePool;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Debug)]
struct BenchArgs {
    db: PathBuf,
    mode: String,
    search_index: Option<PathBuf>,
    scale: usize,
    iterations: usize,
    synthetic_write_count: usize,
    session_id: Option<String>,
    part_id: Option<String>,
    keyword: String,
}

#[derive(Debug, Serialize)]
struct LatencyStats {
    count: usize,
    p50_us: u64,
    p99_us: u64,
    avg_us: u64,
    min_us: u64,
    max_us: u64,
}

#[derive(Debug, Serialize)]
struct DiskMetrics {
    db_bytes: u64,
    page_size: i64,
    page_count: i64,
    freelist_count: i64,
    sessions_count: i64,
    turns_count: i64,
    parts_count: i64,
    search_index_bytes: Option<u64>,
    search_index_files: Option<usize>,
}

#[derive(Debug, Serialize)]
struct ImportMetrics {
    sessions: usize,
    turns: usize,
    parts: usize,
    elapsed_ms: f64,
    turns_per_sec: f64,
    parts_per_sec: f64,
}

#[derive(Debug, Serialize)]
struct ConcurrencyMetrics {
    duration_ms: u64,
    read_count: usize,
    read_errors: usize,
    read_p50_us: u64,
    read_p99_us: u64,
    write_count: usize,
    busy_snapshot_517_count: usize,
    busy_5_count: usize,
    other_write_errors: usize,
}

#[derive(Debug, Serialize)]
struct BenchReport {
    mode: String,
    scale: usize,
    iterations: usize,
    sample_session_id: Option<String>,
    sample_session_turns: Option<i64>,
    sample_part_id: Option<String>,
    disk: DiskMetrics,
    queries: QueryMetrics,
    import: ImportMetrics,
    concurrency: ConcurrencyMetrics,
}

#[derive(Debug, Serialize)]
struct QueryMetrics {
    list_50_with_model_tags: LatencyStats,
    prefix_session_8hex: Option<LatencyStats>,
    prefix_turn_8hex: Option<LatencyStats>,
    prefix_part_8hex: Option<LatencyStats>,
    outline_l1_qa: Option<LatencyStats>,
    outline_session_detail: Option<LatencyStats>,
    card_get: Option<LatencyStats>,
    tantivy_keyword: Option<LatencyStats>,
    tantivy_facet_session_ids: Option<LatencyStats>,
}

fn parse_args() -> Result<BenchArgs, String> {
    let mut args = std::env::args().skip(1);
    let mut db: Option<PathBuf> = None;
    let mut mode = "real".to_string();
    let mut search_index: Option<PathBuf> = None;
    let mut scale = 1usize;
    let mut iterations = 20usize;
    let mut synthetic_write_count = 30usize;
    let mut session_id: Option<String> = None;
    let mut part_id: Option<String> = None;
    let mut keyword = "session".to_string();

    while let Some(flag) = args.next() {
        let next_val = |args: &mut std::iter::Skip<std::env::Args>, name: &str| {
            args.next()
                .ok_or_else(|| format!("missing value for {name}"))
        };
        match flag.as_str() {
            "--db" => db = Some(PathBuf::from(next_val(&mut args, "--db")?)),
            "--mode" => mode = next_val(&mut args, "--mode")?,
            "--search-index" => {
                search_index = Some(PathBuf::from(next_val(&mut args, "--search-index")?))
            }
            "--scale" => {
                scale = next_val(&mut args, "--scale")?
                    .parse::<usize>()
                    .map_err(|e| format!("invalid --scale: {e}"))?
                    .max(1);
            }
            "--iterations" => {
                iterations = next_val(&mut args, "--iterations")?
                    .parse::<usize>()
                    .map_err(|e| format!("invalid --iterations: {e}"))?
                    .max(1);
            }
            "--synthetic-write-count" => {
                synthetic_write_count = next_val(&mut args, "--synthetic-write-count")?
                    .parse::<usize>()
                    .map_err(|e| format!("invalid --synthetic-write-count: {e}"))?
                    .max(1);
            }
            "--session-id" => session_id = Some(next_val(&mut args, "--session-id")?),
            "--part-id" => part_id = Some(next_val(&mut args, "--part-id")?),
            "--keyword" => keyword = next_val(&mut args, "--keyword")?,
            other => return Err(format!("unknown argument: {other}")),
        }
    }

    let db = db.ok_or_else(|| "missing required --db <path>".to_string())?;
    if mode != "real" && mode != "synthetic" {
        return Err(format!(
            "unsupported --mode {mode}, expected real|synthetic"
        ));
    }

    Ok(BenchArgs {
        db,
        mode,
        search_index,
        scale,
        iterations,
        synthetic_write_count,
        session_id,
        part_id,
        keyword,
    })
}

fn compute_stats(mut samples_us: Vec<u64>) -> LatencyStats {
    if samples_us.is_empty() {
        return LatencyStats {
            count: 0,
            p50_us: 0,
            p99_us: 0,
            avg_us: 0,
            min_us: 0,
            max_us: 0,
        };
    }
    samples_us.sort_unstable();
    let len = samples_us.len();
    let p50_idx = ((len - 1) * 50) / 100;
    let p99_idx = ((len - 1) * 99) / 100;
    let sum: u128 = samples_us.iter().map(|v| *v as u128).sum();
    LatencyStats {
        count: len,
        p50_us: samples_us[p50_idx],
        p99_us: samples_us[p99_idx],
        avg_us: (sum / len as u128) as u64,
        min_us: samples_us[0],
        max_us: samples_us[len - 1],
    }
}

fn short_hex_8(full_id: &str) -> String {
    let tail = full_id.rsplit('-').next().unwrap_or(full_id);
    tail.chars().take(8).collect()
}

fn dir_size_and_files(root: &Path) -> (u64, usize) {
    let mut bytes = 0u64;
    let mut files = 0usize;
    let Ok(entries) = std::fs::read_dir(root) else {
        return (0, 0);
    };
    for entry in entries.flatten() {
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.is_file() {
            bytes += meta.len();
            files += 1;
        } else if meta.is_dir() {
            let (sub_b, sub_f) = dir_size_and_files(&entry.path());
            bytes += sub_b;
            files += sub_f;
        }
    }
    (bytes, files)
}

fn make_synthetic_stream(stream_id: &str) -> ConversationStream {
    let now = Utc::now().to_rfc3339();
    ConversationStream {
        id: stream_id.to_string(),
        adapter_id: "codex".to_string(),
        name: "Bench Synthetic Stream".to_string(),
        kind: ConversationSourceKind::Directory,
        location: "/tmp/bench-synthetic".to_string(),
        config_json: None,
        created_at: now.clone(),
        updated_at: now,
    }
}

fn build_synthetic_sessions(
    prefix: &str,
    count: usize,
    turns_per_session: usize,
    parts_per_turn: usize,
    fingerprint_salt: &str,
) -> Vec<NormalizedConversationSession> {
    let ts = "2026-12-19T12:00:00Z".to_string();
    (0..count)
        .map(|s_idx| {
            let turns = (0..turns_per_session)
                .map(|t_idx| {
                    let parts = (0..parts_per_turn)
                        .map(|p_idx| NormalizedConversationPart {
                            role: if p_idx % 2 == 0 {
                                ConversationPartRole::Assistant
                            } else {
                                ConversationPartRole::Tool
                            },
                            kind: match p_idx % 3 {
                                0 => ConversationPartKind::Text,
                                1 => ConversationPartKind::Command,
                                _ => ConversationPartKind::Tool,
                            },
                            text: Some(format!(
                                "Synthetic session {s_idx} turn {t_idx} part {p_idx} payload {}",
                                "detail ".repeat(16)
                            )),
                            language: None,
                            command: (p_idx % 3 == 1)
                                .then(|| format!("git status --short # {s_idx}-{t_idx}-{p_idx}")),
                            cwd: Some("/tmp/project".to_string()),
                            status: Some("completed".to_string()),
                            exit_code: Some(0),
                            command_label: None,
                            source_execution_id: Some(format!("exec-{s_idx}-{t_idx}-{p_idx}")),
                            content_card: None,
                            metadata_json: Some(r#"{"signal":"ambient"}"#.to_string()),
                        })
                        .collect();
                    NormalizedConversationTurn {
                        external_id: Some(format!("{prefix}-t-{s_idx}-{t_idx}")),
                        turn_index: t_idx as i64,
                        prompt: format!(
                            "Investigate benchmark latency for session {s_idx} turn {t_idx}"
                        ),
                        title: Some(format!("Turn {t_idx}")),
                        started_at: Some(ts.clone()),
                        ended_at: Some(ts.clone()),
                        model: Some("gpt-5".to_string()),
                        parts,
                        ..Default::default()
                    }
                })
                .collect();
            NormalizedConversationSession {
                external_id: format!("{prefix}-s-{s_idx}"),
                title: Some(format!("Synthetic Bench Session {s_idx}")),
                project_path: Some("/tmp/project".to_string()),
                started_at: Some(ts.clone()),
                updated_at: Some(ts.clone()),
                source_locator: Some(format!("/tmp/bench/{prefix}-{s_idx}.jsonl")),
                source_fingerprint: Some(format!("fp-{fingerprint_salt}-{s_idx}")),
                turns,
                execution_origin: Some("user".to_string()),
                execution_purpose: None,
                user_visible: Some(true),
            }
        })
        .collect()
}

async fn collect_disk_metrics(
    pool: &SqlitePool,
    db_path: &Path,
    search_index: Option<&Path>,
) -> Result<DiskMetrics, String> {
    let db_bytes = std::fs::metadata(db_path).map(|m| m.len()).unwrap_or(0);
    let page_size: i64 = sqlx::query_scalar("PRAGMA page_size")
        .fetch_one(pool)
        .await
        .map_err(|e| e.to_string())?;
    let page_count: i64 = sqlx::query_scalar("PRAGMA page_count")
        .fetch_one(pool)
        .await
        .map_err(|e| e.to_string())?;
    let freelist_count: i64 = sqlx::query_scalar("PRAGMA freelist_count")
        .fetch_one(pool)
        .await
        .map_err(|e| e.to_string())?;
    let sessions_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM conversation_sessions")
        .fetch_one(pool)
        .await
        .map_err(|e| e.to_string())?;
    let turns_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM conversation_turns")
        .fetch_one(pool)
        .await
        .map_err(|e| e.to_string())?;
    let parts_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM conversation_part_index")
        .fetch_one(pool)
        .await
        .map_err(|e| e.to_string())?;

    let (search_index_bytes, search_index_files) = match search_index {
        Some(path) if path.is_dir() => {
            let (b, f) = dir_size_and_files(path);
            (Some(b), Some(f))
        }
        _ => (None, None),
    };

    Ok(DiskMetrics {
        db_bytes,
        page_size,
        page_count,
        freelist_count,
        sessions_count,
        turns_count,
        parts_count,
        search_index_bytes,
        search_index_files,
    })
}

async fn pick_samples(
    pool: &SqlitePool,
    override_session: Option<&str>,
    override_part: Option<&str>,
) -> Result<(Option<(String, i64)>, Option<String>, Option<String>), String> {
    use asset_core::domain::conversations::id::{
        derive_part_id, derive_turn_id, format_canonical_session_id,
        parse_canonical_session_id_parts, SessionIdBytes, SessionIdTail,
    };

    let session = if let Some(id) = override_session {
        let Some((head, _)) = parse_canonical_session_id_parts(id) else {
            return Ok((None, None, None));
        };
        let count: i64 = sqlx::query_scalar(
            "SELECT turn_count FROM conversation_sessions WHERE session_id = ?1",
        )
        .bind(head.as_slice())
        .fetch_one(pool)
        .await
        .map_err(|e| e.to_string())?;
        Some((id.to_string(), count))
    } else {
        let row = sqlx::query(
            "SELECT session_id, id_hash_tail, turn_count FROM conversation_sessions \
             WHERE turn_count BETWEEN 25 AND 35 ORDER BY turn_count DESC LIMIT 1",
        )
        .fetch_optional(pool)
        .await
        .map_err(|e| e.to_string())?;
        let row = match row {
            Some(r) => Some(r),
            None => sqlx::query(
                "SELECT session_id, id_hash_tail, turn_count FROM conversation_sessions \
                 ORDER BY turn_count DESC LIMIT 1",
            )
            .fetch_optional(pool)
            .await
            .map_err(|e| e.to_string())?,
        };
        row.and_then(|r| {
            let sid: Vec<u8> = r.try_get("session_id").ok()?;
            let tail: Vec<u8> = r.try_get("id_hash_tail").ok()?;
            let cnt: i64 = r.try_get("turn_count").ok()?;
            let head = SessionIdBytes::try_from(sid.as_slice()).ok()?;
            let tail = SessionIdTail::try_from(tail.as_slice()).ok()?;
            Some((
                format_canonical_session_id(ConversationRecordKind::Session, &head, &tail),
                cnt,
            ))
        })
    };

    let turn_id: Option<String> = if let Some((ref sid, _)) = session {
        if let Some((head, _)) = parse_canonical_session_id_parts(sid) {
            let idx: Option<i64> = sqlx::query_scalar(
                "SELECT turn_index FROM conversation_turns WHERE session_id = ?1 ORDER BY turn_index ASC LIMIT 1",
            )
            .bind(head.as_slice())
            .fetch_optional(pool)
            .await
            .map_err(|e| e.to_string())?;
            idx.map(|i| derive_turn_id("conversation-turn", sid, i))
        } else {
            None
        }
    } else {
        None
    };

    let part_id = if let Some(id) = override_part {
        Some(id.to_string())
    } else {
        let row = sqlx::query(
            "SELECT pi.session_id, s.id_hash_tail, pi.turn_index, pi.part_index \
             FROM conversation_part_index pi \
             JOIN conversation_sessions s ON s.session_id = pi.session_id \
             LIMIT 1",
        )
        .fetch_optional(pool)
        .await
        .map_err(|e| e.to_string())?;
        row.and_then(|r| {
            let sid: Vec<u8> = r.try_get("session_id").ok()?;
            let tail: Vec<u8> = r.try_get("id_hash_tail").ok()?;
            let t_idx: i64 = r.try_get("turn_index").ok()?;
            let p_idx: i64 = r.try_get("part_index").ok()?;
            let head = SessionIdBytes::try_from(sid.as_slice()).ok()?;
            let tail = SessionIdTail::try_from(tail.as_slice()).ok()?;
            let canonical_sid =
                format_canonical_session_id(ConversationRecordKind::Session, &head, &tail);
            let canonical_tid = derive_turn_id("conversation-turn", &canonical_sid, t_idx);
            Some(derive_part_id("conversation-part", &canonical_tid, p_idx))
        })
    };

    Ok((session, turn_id, part_id))
}

async fn run_list_50(pool: &SqlitePool) -> Result<(), String> {
    let sessions = list_conversation_sessions_filtered_sqlx(
        pool,
        ConversationSessionListFilter {
            limit: 50,
            offset: 0,
            ..Default::default()
        },
    )
    .await
    .map_err(|e| e.to_string())?;
    let ids: Vec<String> = sessions.into_iter().map(|s| s.session.id).collect();
    let _ = load_session_model_turn_counts_sqlx(pool, ConversationRecordKind::Session, &ids)
        .await
        .map_err(|e| e.to_string())?;
    Ok(())
}

async fn run_concurrency_stress(db: &Database, duration: Duration) -> ConcurrencyMetrics {
    let write_pool = db.write_pool().expect("write pool");
    let read_pool = db.read_pool();
    let stream = make_synthetic_stream("bench-concurrency-stream");
    let _ = upsert_conversation_stream_sqlx(write_pool, &stream).await;

    let stop = Arc::new(AtomicBool::new(false));
    let start = Instant::now();

    let writer_pool_1 = write_pool.clone();
    let writer_stop_1 = stop.clone();
    let stream_1 = stream.clone();
    let writer_1 = tokio::spawn(async move {
        let mut writes = 0usize;
        let mut busy_517 = 0usize;
        let mut busy_5 = 0usize;
        let mut other = 0usize;
        let mut round = 0usize;
        while !writer_stop_1.load(Ordering::Relaxed) {
            let batch = build_synthetic_sessions("conc-w1", 2, 2, 6, &format!("w1-{round}"));
            round += 1;
            match import_conversation_sessions_sqlx(&writer_pool_1, &stream_1, &batch, false).await
            {
                Ok(_) => writes += 1,
                Err(err) => {
                    let msg = err.to_string();
                    if msg.contains("517") || msg.contains("SQLITE_BUSY_SNAPSHOT") {
                        busy_517 += 1;
                    } else if msg.contains("code: 5") || msg.contains("database is locked") {
                        busy_5 += 1;
                    } else {
                        other += 1;
                    }
                }
            }
        }
        (writes, busy_517, busy_5, other)
    });

    let writer_pool_2 = write_pool.clone();
    let writer_stop_2 = stop.clone();
    let stream_2 = stream.clone();
    let writer_2 = tokio::spawn(async move {
        let mut writes = 0usize;
        let mut busy_517 = 0usize;
        let mut busy_5 = 0usize;
        let mut other = 0usize;
        let mut round = 0usize;
        while !writer_stop_2.load(Ordering::Relaxed) {
            let batch = build_synthetic_sessions("conc-w2", 2, 2, 6, &format!("w2-{round}"));
            round += 1;
            match import_conversation_sessions_sqlx(&writer_pool_2, &stream_2, &batch, false).await
            {
                Ok(_) => writes += 1,
                Err(err) => {
                    let msg = err.to_string();
                    if msg.contains("517") || msg.contains("SQLITE_BUSY_SNAPSHOT") {
                        busy_517 += 1;
                    } else if msg.contains("code: 5") || msg.contains("database is locked") {
                        busy_5 += 1;
                    } else {
                        other += 1;
                    }
                }
            }
        }
        (writes, busy_517, busy_5, other)
    });

    let mut read_samples = Vec::new();
    let mut read_errors = 0usize;
    let mut interval = tokio::time::interval(Duration::from_millis(20)); // ~50 QPS target
    while start.elapsed() < duration {
        interval.tick().await;
        let t0 = Instant::now();
        match run_list_50(read_pool).await {
            Ok(()) => read_samples.push(t0.elapsed().as_micros() as u64),
            Err(_) => read_errors += 1,
        }
    }
    stop.store(true, Ordering::Relaxed);

    let (w1, b517_1, b5_1, o1) = writer_1.await.unwrap_or((0, 0, 0, 1));
    let (w2, b517_2, b5_2, o2) = writer_2.await.unwrap_or((0, 0, 0, 1));
    let read_stats = compute_stats(read_samples);

    ConcurrencyMetrics {
        duration_ms: start.elapsed().as_millis() as u64,
        read_count: read_stats.count,
        read_errors,
        read_p50_us: read_stats.p50_us,
        read_p99_us: read_stats.p99_us,
        write_count: w1 + w2,
        busy_snapshot_517_count: b517_1 + b517_2,
        busy_5_count: b5_1 + b5_2,
        other_write_errors: o1 + o2,
    }
}

// Explicit host/env/process entrypoint boundary (ADR-0029 T05).
#[allow(clippy::disallowed_methods)]
#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = parse_args()?;
    if let Some(parent) = args.db.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }

    let db = open_migrated_database_with_hooks(
        &args.db,
        DatabasePoolProfile::ResidentHost,
        &[&ConversationsMigrationHook::default()],
    )
    .await?;
    let read_pool = db.read_pool();
    let write_pool = db.write_pool()?;

    if args.mode == "synthetic" {
        let stream = make_synthetic_stream("bench-fixture-stream");
        upsert_conversation_stream_sqlx(write_pool, &stream).await?;
        let sessions = build_synthetic_sessions("fixture", args.scale * 100, 4, 15, "v1");
        for chunk in sessions.chunks(25) {
            import_conversation_sessions_sqlx(write_pool, &stream, chunk, false).await?;
        }
    }

    let disk = collect_disk_metrics(read_pool, &args.db, args.search_index.as_deref()).await?;
    let (session_sample, turn_id, part_id) = pick_samples(
        read_pool,
        args.session_id.as_deref(),
        args.part_id.as_deref(),
    )
    .await?;

    run_list_50(read_pool).await?;
    let mut list_samples = Vec::with_capacity(args.iterations);
    for _ in 0..args.iterations {
        let t0 = Instant::now();
        run_list_50(read_pool).await?;
        list_samples.push(t0.elapsed().as_micros() as u64);
    }

    let prefix_session_8hex = if let Some((ref sid, _)) = session_sample {
        let frag = short_hex_8(sid);
        let _ = resolve_conversation_session_id_prefix_sqlx(read_pool, &frag).await;
        let mut samples = Vec::with_capacity(args.iterations);
        for _ in 0..args.iterations {
            let t0 = Instant::now();
            let _ = resolve_conversation_session_id_prefix_sqlx(read_pool, &frag).await;
            samples.push(t0.elapsed().as_micros() as u64);
        }
        Some(compute_stats(samples))
    } else {
        None
    };

    let prefix_turn_8hex = if let Some(ref tid) = turn_id {
        let frag = short_hex_8(tid);
        let _ = resolve_conversation_turn_id_prefix_sqlx(read_pool, &frag).await;
        let mut samples = Vec::with_capacity(args.iterations);
        for _ in 0..args.iterations {
            let t0 = Instant::now();
            let _ = resolve_conversation_turn_id_prefix_sqlx(read_pool, &frag).await;
            samples.push(t0.elapsed().as_micros() as u64);
        }
        Some(compute_stats(samples))
    } else {
        None
    };

    let prefix_part_8hex = if let Some(ref pid) = part_id {
        let frag = short_hex_8(pid);
        let part_iters = args.iterations.min(5);
        let mut samples = Vec::with_capacity(part_iters);
        for _ in 0..part_iters {
            let t0 = Instant::now();
            let _ = resolve_outline_target_sqlx(read_pool, &frag).await;
            samples.push(t0.elapsed().as_micros() as u64);
        }
        Some(compute_stats(samples))
    } else {
        None
    };

    let outline_l1_qa = if let Some((ref sid, _)) = session_sample {
        let _ = load_session_outline_qa_sqlx(read_pool, ConversationRecordKind::Session, sid).await;
        let mut samples = Vec::with_capacity(args.iterations);
        for _ in 0..args.iterations {
            let t0 = Instant::now();
            let _ =
                load_session_outline_qa_sqlx(read_pool, ConversationRecordKind::Session, sid).await;
            samples.push(t0.elapsed().as_micros() as u64);
        }
        Some(compute_stats(samples))
    } else {
        None
    };

    let outline_session_detail = if let Some((ref sid, _)) = session_sample {
        let _ = load_conversation_session_detail_sqlx(read_pool, sid).await;
        let mut samples = Vec::with_capacity(args.iterations);
        for _ in 0..args.iterations {
            let t0 = Instant::now();
            let _ = load_conversation_session_detail_sqlx(read_pool, sid).await;
            samples.push(t0.elapsed().as_micros() as u64);
        }
        Some(compute_stats(samples))
    } else {
        None
    };

    let card_get = if let Some(ref pid) = part_id {
        let _ =
            load_conversation_block_detail_sqlx(read_pool, ConversationRecordKind::Session, pid)
                .await;
        let mut samples = Vec::with_capacity(args.iterations);
        for _ in 0..args.iterations {
            let t0 = Instant::now();
            let _ = load_conversation_block_detail_sqlx(
                read_pool,
                ConversationRecordKind::Session,
                pid,
            )
            .await;
            samples.push(t0.elapsed().as_micros() as u64);
        }
        Some(compute_stats(samples))
    } else {
        None
    };

    let (tantivy_keyword, tantivy_facet_session_ids) = match args.search_index.as_deref() {
        Some(path) if path.is_dir() => {
            let card_query = ConversationCardQuery {
                query: args.keyword.clone(),
                record_kind: "session".to_string(),
                card_kinds: Vec::new(),
                semantic_roles: Vec::new(),
                include_prompts: true,
                include_cards: true,
                include_answers: true,
                limit: 30,
                offset: 0,
                adapter_id: None,
                source_id: None,
                project_path: None,
            };
            let _ = search_generation_index(path, &card_query);
            let t_iters = args.iterations.min(10);
            let mut kw_samples = Vec::with_capacity(t_iters);
            for _ in 0..t_iters {
                let t0 = Instant::now();
                let _ = search_generation_index(path, &card_query);
                kw_samples.push(t0.elapsed().as_micros() as u64);
            }

            let session_query = ConversationSessionQuery {
                query: args.keyword.clone(),
                record_kind: "session".to_string(),
                adapter_id: None,
                source_id: None,
                project_path: None,
                aggregate_to_parent: true,
            };
            let _ = search_generation_session_ids(path, &session_query);
            let mut facet_samples = Vec::with_capacity(t_iters);
            for _ in 0..t_iters {
                let t0 = Instant::now();
                let _ = search_generation_session_ids(path, &session_query);
                facet_samples.push(t0.elapsed().as_micros() as u64);
            }
            (
                Some(compute_stats(kw_samples)),
                Some(compute_stats(facet_samples)),
            )
        }
        _ => (None, None),
    };

    // Write benchmarks run last on the isolated clone / synthetic DB.
    let import_stream = make_synthetic_stream("bench-import-stream");
    upsert_conversation_stream_sqlx(write_pool, &import_stream).await?;
    let import_sessions =
        build_synthetic_sessions("imp", args.synthetic_write_count, 5, 15, "imp1");
    let import_turns = import_sessions.iter().map(|s| s.turns.len()).sum::<usize>();
    let import_parts = import_sessions
        .iter()
        .flat_map(|s| s.turns.iter())
        .map(|t| t.parts.len())
        .sum::<usize>();
    let t0 = Instant::now();
    import_conversation_sessions_sqlx(write_pool, &import_stream, &import_sessions, false).await?;
    let import_elapsed = t0.elapsed();
    let import_secs = import_elapsed.as_secs_f64().max(1e-6);

    let concurrency = run_concurrency_stress(&db, Duration::from_secs(2)).await;

    let report = BenchReport {
        mode: args.mode,
        scale: args.scale,
        iterations: args.iterations,
        sample_session_id: session_sample.as_ref().map(|(id, _)| id.clone()),
        sample_session_turns: session_sample.as_ref().map(|(_, cnt)| *cnt),
        sample_part_id: part_id,
        disk,
        queries: QueryMetrics {
            list_50_with_model_tags: compute_stats(list_samples),
            prefix_session_8hex,
            prefix_turn_8hex,
            prefix_part_8hex,
            outline_l1_qa,
            outline_session_detail,
            card_get,
            tantivy_keyword,
            tantivy_facet_session_ids,
        },
        import: ImportMetrics {
            sessions: import_sessions.len(),
            turns: import_turns,
            parts: import_parts,
            elapsed_ms: import_elapsed.as_secs_f64() * 1000.0,
            turns_per_sec: import_turns as f64 / import_secs,
            parts_per_sec: import_parts as f64 / import_secs,
        },
        concurrency,
    };

    println!("{}", serde_json::to_string(&report)?);
    read_pool.close().await;
    write_pool.close().await;
    Ok(())
}
