//! Pairing, authentication and status assertions for the local web bridge.

use super::BridgeAuthError;
use crate::protocol::PairRequest;
use crate::server::DEFAULT_BRIDGE_PORT;
use crate::test_support::open_test_bridge;
use crate::token::sha256_hex;
use asset_core::application::AppError;

const CHROME_ORIGIN: &str = "chrome-extension://abcdefghijklmnopabcdefghijklmnop";
const MOZ_ORIGIN: &str = "moz-extension://6c7c1f0e-4a2b-4c3d-9e5f-0a1b2c3d4e5f";

fn pair_request(code: &str) -> PairRequest {
    PairRequest {
        code: code.to_string(),
        browser: "chrome".to_string(),
        profile_label: Some("Default".to_string()),
        extension_version: "1.0.0".to_string(),
    }
}

#[tokio::test]
async fn pair_authenticate_and_revoke_roundtrip_only_persists_token_digest() {
    let bridge = open_test_bridge().await;

    let status = bridge
        .service
        .local_web_bridge_status()
        .await
        .expect("initial status");
    assert!(!status.running);
    assert!(!status.pairing_code_pending);
    assert_eq!(status.paired_instance_count, 0);
    assert_eq!(status.online_instance_count, 0);
    assert_eq!(status.port, DEFAULT_BRIDGE_PORT);
    assert_eq!(
        status.server_id,
        bridge.service.local_web_bridge_server_id()
    );

    let code = bridge.service.generate_local_web_bridge_pairing_code();
    assert_eq!(code.code.len(), 9, "display form is 1234-5678");
    assert!(
        (299..=300).contains(&code.expires_in_seconds),
        "five-minute TTL: {}",
        code.expires_in_seconds
    );
    assert!(
        bridge
            .service
            .local_web_bridge_status()
            .await
            .expect("status with pending code")
            .pairing_code_pending
    );

    let response = bridge
        .service
        .pair_web_companion(&pair_request(&code.code), CHROME_ORIGIN)
        .await
        .expect("pair companion");
    assert_eq!(
        response.server_id,
        bridge.service.local_web_bridge_server_id()
    );
    assert!(!response.token.is_empty());

    let stored_digest: String = sqlx::query_scalar(
        "SELECT token_sha256 FROM web_companion_pairings WHERE instance_id = ?1",
    )
    .bind(&response.instance_id)
    .fetch_one(bridge.pool())
    .await
    .expect("stored token digest");
    assert_eq!(stored_digest, sha256_hex(&response.token));
    assert_ne!(
        stored_digest, response.token,
        "plaintext bearer token must never be persisted"
    );

    let pairing = bridge
        .service
        .authenticate_web_companion(Some(&response.token), Some(CHROME_ORIGIN))
        .await
        .expect("authenticate paired companion");
    assert_eq!(pairing.instance_id, response.instance_id);
    assert_eq!(pairing.locked_origin, CHROME_ORIGIN);

    let wrong_origin = bridge
        .service
        .authenticate_web_companion(Some(&response.token), Some(MOZ_ORIGIN))
        .await
        .expect_err("origin must match the paired origin byte-for-byte");
    assert!(matches!(wrong_origin, BridgeAuthError::Forbidden(_)));

    let missing_token = bridge
        .service
        .authenticate_web_companion(None, Some(CHROME_ORIGIN))
        .await
        .expect_err("missing bearer token must be unauthorized");
    assert!(matches!(missing_token, BridgeAuthError::Unauthorized(_)));

    let invalid_origin = bridge
        .service
        .authenticate_web_companion(Some(&response.token), Some("https://example.com"))
        .await
        .expect_err("non-extension origin must be forbidden");
    assert!(matches!(invalid_origin, BridgeAuthError::Forbidden(_)));

    let instances = bridge
        .service
        .list_web_companion_instances()
        .await
        .expect("list instances");
    assert_eq!(instances.len(), 1);
    assert_eq!(instances[0].instance_id, response.instance_id);
    assert_eq!(instances[0].browser, "chrome");
    assert!(instances[0].online);
    assert!(bridge
        .service
        .has_online_web_companion()
        .await
        .expect("online check"));

    let status = bridge
        .service
        .local_web_bridge_status()
        .await
        .expect("status after pairing");
    assert!(!status.pairing_code_pending);
    assert_eq!(status.paired_instance_count, 1);
    assert_eq!(status.online_instance_count, 1);

    assert!(bridge
        .service
        .revoke_web_companion_instance(&response.instance_id)
        .await
        .expect("revoke instance"));
    assert!(bridge
        .service
        .authenticate_web_companion(Some(&response.token), Some(CHROME_ORIGIN))
        .await
        .is_err());
    assert!(bridge
        .service
        .list_web_companion_instances()
        .await
        .expect("list after revoke")
        .is_empty());
    assert!(!bridge
        .service
        .has_online_web_companion()
        .await
        .expect("offline check"));

    let empty_id = bridge
        .service
        .revoke_web_companion_instance("   ")
        .await
        .expect_err("empty instance id must be rejected");
    assert!(matches!(empty_id, AppError::Validation(_)));
}

#[tokio::test]
async fn pairing_code_is_single_use_and_invalid_origin_does_not_consume_it() {
    let bridge = open_test_bridge().await;
    let code = bridge.service.generate_local_web_bridge_pairing_code();
    let request = pair_request(&code.code);

    let bad_origin = bridge
        .service
        .pair_web_companion(&request, "https://evil.example")
        .await
        .expect_err("non-extension origin must be rejected");
    assert!(matches!(bad_origin, BridgeAuthError::Forbidden(_)));
    assert!(
        bridge
            .service
            .local_web_bridge_status()
            .await
            .expect("status")
            .pairing_code_pending,
        "an origin rejection must not consume the pending pairing code"
    );

    bridge
        .service
        .pair_web_companion(&request, CHROME_ORIGIN)
        .await
        .expect("pair with the pending code");

    let reused = bridge
        .service
        .pair_web_companion(&request, CHROME_ORIGIN)
        .await
        .expect_err("pairing code is single-use");
    assert!(matches!(reused, BridgeAuthError::Unauthorized(_)));
    assert_eq!(
        bridge
            .service
            .list_web_companion_instances()
            .await
            .expect("list")
            .len(),
        1
    );
}

#[tokio::test]
async fn pair_requires_a_pending_code_and_non_empty_browser() {
    let bridge = open_test_bridge().await;
    let no_code = bridge
        .service
        .pair_web_companion(&pair_request("1234-5678"), CHROME_ORIGIN)
        .await
        .expect_err("no pending pairing code");
    assert!(matches!(no_code, BridgeAuthError::Unauthorized(_)));
    assert!(no_code.message().contains("no pairing code is pending"));

    let code = bridge.service.generate_local_web_bridge_pairing_code();
    let mut request = pair_request(&code.code);
    request.browser = "   ".to_string();
    let empty_browser = bridge
        .service
        .pair_web_companion(&request, CHROME_ORIGIN)
        .await
        .expect_err("empty browser must be rejected");
    assert!(matches!(empty_browser, BridgeAuthError::Forbidden(_)));
    assert!(
        bridge
            .service
            .local_web_bridge_status()
            .await
            .expect("status")
            .pairing_code_pending,
        "a browser validation failure must not consume the pairing code"
    );
}

#[tokio::test]
async fn two_browser_profiles_pair_and_revoke_independently() {
    let bridge = open_test_bridge().await;

    let chrome_code = bridge.service.generate_local_web_bridge_pairing_code();
    let chrome = bridge
        .service
        .pair_web_companion(&pair_request(&chrome_code.code), CHROME_ORIGIN)
        .await
        .expect("pair chrome profile");

    let moz_code = bridge.service.generate_local_web_bridge_pairing_code();
    let mut moz_request = pair_request(&moz_code.code);
    moz_request.browser = "firefox".to_string();
    moz_request.profile_label = Some("Work".to_string());
    let moz = bridge
        .service
        .pair_web_companion(&moz_request, MOZ_ORIGIN)
        .await
        .expect("pair firefox profile");

    assert_eq!(
        bridge
            .service
            .list_web_companion_instances()
            .await
            .expect("list")
            .len(),
        2
    );

    assert!(bridge
        .service
        .revoke_web_companion_instance(&chrome.instance_id)
        .await
        .expect("revoke chrome"));
    assert!(bridge
        .service
        .authenticate_web_companion(Some(&chrome.token), Some(CHROME_ORIGIN))
        .await
        .is_err());
    let survivor = bridge
        .service
        .authenticate_web_companion(Some(&moz.token), Some(MOZ_ORIGIN))
        .await
        .expect("firefox profile survives");
    assert_eq!(survivor.instance_id, moz.instance_id);
    let remaining = bridge
        .service
        .list_web_companion_instances()
        .await
        .expect("list after revoke");
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].instance_id, moz.instance_id);
    assert_eq!(remaining[0].profile_label.as_deref(), Some("Work"));
}

#[tokio::test]
async fn each_runtime_owns_an_independent_state_and_server_id() {
    let first = open_test_bridge().await;
    let second = open_test_bridge().await;

    assert_ne!(
        first.service.local_web_bridge_server_id(),
        second.service.local_web_bridge_server_id()
    );

    let code = first.service.generate_local_web_bridge_pairing_code();
    assert!(
        first
            .service
            .local_web_bridge_status()
            .await
            .expect("first status")
            .pairing_code_pending
    );
    assert!(
        !second
            .service
            .local_web_bridge_status()
            .await
            .expect("second status")
            .pairing_code_pending
    );
    first
        .service
        .pair_web_companion(&pair_request(&code.code), CHROME_ORIGIN)
        .await
        .expect("pair on first runtime");
    assert!(second
        .service
        .list_web_companion_instances()
        .await
        .expect("second list")
        .is_empty());
}
