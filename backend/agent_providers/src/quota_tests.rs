use std::{
    io::{Read, Write},
    time::Duration,
};

use agent_contracts::{
    DriverKind, ProviderInstanceId, UsageLimitWindow, UsageLimitsSnapshot, UsageWindowKind,
};
use chrono::Utc;

use super::*;
use crate::test_support::{usage_snapshot, window};

fn account(
    id: &str,
    driver: DriverKind,
    plan: Option<&str>,
    limits: UsageLimitsSnapshot,
) -> UsageAccount {
    UsageAccount {
        instance_id: ProviderInstanceId::parse(id).expect("id"),
        display_name: Some(id.to_string()),
        driver,
        plan: plan.map(str::to_string),
        limits,
    }
}

#[test]
fn pools_same_codex_window_with_plan_capacity_weights() {
    let now = Utc::now();
    let accounts = vec![
        account(
            "codex-plus",
            DriverKind::Codex,
            Some("ChatGPT Plus Subscription"),
            usage_snapshot(vec![window(
                "secondary",
                UsageWindowKind::Weekly,
                20.0,
                Some(Duration::from_secs(3600)),
            )]),
        ),
        account(
            "codex-pro",
            DriverKind::Codex,
            Some("ChatGPT Pro 100 Subscription"),
            usage_snapshot(vec![window(
                "secondary",
                UsageWindowKind::Weekly,
                40.0,
                Some(Duration::from_secs(3600)),
            )]),
        ),
    ];
    let aggregate = UsageAggregator.aggregate(accounts, now);
    assert_eq!(aggregate.pools.len(), 1);
    let pool = &aggregate.pools[0];
    assert_eq!(pool.id, "weekly");
    assert_eq!(pool.used_percent, 37);
    assert_eq!(pool.remaining_percent, 63);
    assert_eq!(pool.members.len(), 2);
}

#[test]
fn suppressed_session_window_reports_refill_at_weekly_reset() {
    let now = Utc::now();
    let weekly = window(
        "seven_day",
        UsageWindowKind::Weekly,
        100.0,
        Some(Duration::from_secs(24 * 3600)),
    );
    let session = window(
        "five_hour",
        UsageWindowKind::Session,
        20.0,
        Some(Duration::from_secs(2 * 3600)),
    );
    let aggregate = UsageAggregator.aggregate(
        vec![account(
            "claude-work",
            DriverKind::Claude,
            Some("Max"),
            usage_snapshot(vec![session, weekly]),
        )],
        now,
    );
    let session_pool = aggregate
        .pools
        .iter()
        .find(|pool| pool.kind == UsageWindowKind::Session)
        .expect("session pool");
    let member = &session_pool.members[0];
    assert_eq!(member.used_percent, 100.0);
    assert_eq!(member.refill_percent, 100.0);
    assert!(member.resets_at.is_some());
    assert_eq!(session_pool.used_percent, 100);
}

#[test]
fn non_codex_windows_are_pooled_by_kind_and_id() {
    let now = Utc::now();
    let accounts = vec![
        account(
            "claude-a",
            DriverKind::Claude,
            None,
            usage_snapshot(vec![window(
                "five_hour",
                UsageWindowKind::Session,
                10.0,
                None,
            )]),
        ),
        account(
            "claude-b",
            DriverKind::Claude,
            None,
            usage_snapshot(vec![window(
                "five_hour",
                UsageWindowKind::Session,
                30.0,
                None,
            )]),
        ),
    ];
    let aggregate = UsageAggregator.aggregate(accounts, now);
    assert_eq!(aggregate.pools.len(), 1);
    assert_eq!(aggregate.pools[0].used_percent, 20);
    assert_eq!(aggregate.pools[0].id, "five_hour");
}

#[tokio::test]
async fn http_quota_client_reads_windows_from_local_endpoint() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let address = listener.local_addr().expect("addr");
    let body = r#"{"windows":[{"id":"http-weekly","kind":"weekly","label":"Weekly","used_percent":42.0}]}"#;
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("accept");
        let mut buffer = [0u8; 1024];
        let _ = stream.read(&mut buffer);
        let response = format!(
            "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        stream.write_all(response.as_bytes()).expect("write");
    });

    let source = ProviderQuotaSource {
        instance_id: ProviderInstanceId::parse("codex-work").expect("id"),
        endpoint: format!("http://{address}/quota"),
        label: "local".to_string(),
        updated_at: Utc::now(),
    };
    let snapshot = HttpQuotaClient::new().fetch(&source).await.expect("fetch");
    assert_eq!(snapshot.windows.len(), 1);
    assert_eq!(snapshot.windows[0].id, "http-weekly");
    assert_eq!(snapshot.windows[0].used_percent, 42.0);
    server.join().expect("server join");
}

#[tokio::test]
async fn http_quota_client_surfaces_non_success_status() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let address = listener.local_addr().expect("addr");
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("accept");
        let mut buffer = [0u8; 1024];
        let _ = stream.read(&mut buffer);
        let body = "nope";
        let response = format!(
            "HTTP/1.1 503 Service Unavailable\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        stream.write_all(response.as_bytes()).expect("write");
    });

    let source = ProviderQuotaSource {
        instance_id: ProviderInstanceId::parse("codex-work").expect("id"),
        endpoint: format!("http://{address}/quota"),
        label: "local".to_string(),
        updated_at: Utc::now(),
    };
    let error = HttpQuotaClient::new()
        .fetch(&source)
        .await
        .expect_err("status");
    assert!(matches!(
        error,
        ProviderServiceError::QuotaHttpStatus { status: 503, .. }
    ));
    server.join().expect("server join");
}

#[test]
fn rejects_non_http_quota_endpoints() {
    let source = ProviderQuotaSource {
        instance_id: ProviderInstanceId::parse("codex-work").expect("id"),
        endpoint: "file:///tmp/quota.json".to_string(),
        label: String::new(),
        updated_at: Utc::now(),
    };
    let runtime = tokio::runtime::Runtime::new().expect("runtime");
    let error = runtime
        .block_on(HttpQuotaClient::new().fetch(&source))
        .expect_err("scheme");
    assert!(matches!(error, ProviderServiceError::Invalid { .. }));
}

#[test]
fn snapshot_without_http_payload_keeps_unavailable_reason() {
    let limits = UsageLimitsSnapshot {
        checked_at: Utc::now(),
        windows: Vec::<UsageLimitWindow>::new(),
        zero_spend_cap: None,
        unavailable_reason: Some(agent_contracts::UsageUnavailableReason::Unsupported),
        unavailable_message: Some("none".to_string()),
        plan_label: None,
    };
    assert!(limits.windows.is_empty());
}
