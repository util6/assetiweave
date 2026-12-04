use std::path::PathBuf;

use super::*;

const CANARY: &str = "tok-LIVE-3f9a";

fn every_variant() -> Vec<(PluginError, PluginErrorKind, &'static str)> {
    vec![
        (
            PluginError::network("connection refused"),
            PluginErrorKind::NetworkUnreachable,
            "plugin_network_unreachable",
        ),
        (
            PluginError::http_status(503, "https://registry.test/index.json"),
            PluginErrorKind::HttpStatus,
            "plugin_http_status",
        ),
        (
            PluginError::response_too_large(8 * 1024 * 1024),
            PluginErrorKind::ResponseTooLarge,
            "plugin_response_too_large",
        ),
        (
            PluginError::protocol("304 without a cached copy"),
            PluginErrorKind::Protocol,
            "plugin_protocol_violation",
        ),
        (
            PluginError::checksum_mismatch("sha256:aa11", "sha256:bb22"),
            PluginErrorKind::ChecksumMismatch,
            "plugin_checksum_mismatch",
        ),
        (
            PluginError::path_traversal_denied("../escape"),
            PluginErrorKind::PathTraversalDenied,
            "plugin_path_traversal_denied",
        ),
        (
            PluginError::corrupt_archive("central directory not found"),
            PluginErrorKind::CorruptArchive,
            "plugin_corrupt_archive",
        ),
        (
            PluginError::corrupt_state("/tmp/home/plugins.json", "expected value at line 1"),
            PluginErrorKind::CorruptState,
            "plugin_corrupt_state",
        ),
        (
            PluginError::disk_io("/tmp/plugins", "permission denied"),
            PluginErrorKind::DiskIo,
            "plugin_disk_io",
        ),
        (
            PluginError::invalid_version("local", "1.2", "expected major.minor.patch"),
            PluginErrorKind::InvalidVersion,
            "plugin_invalid_version",
        ),
        (
            PluginError::invalid_input("namespace", "must not be empty"),
            PluginErrorKind::InvalidInput,
            "plugin_invalid_input",
        ),
        (
            PluginError::unsupported_schema(2, 1),
            PluginErrorKind::UnsupportedSchema,
            "plugin_unsupported_schema",
        ),
    ]
}

#[test]
fn every_variant_is_matchable_by_kind_and_code() {
    for (error, kind, code) in every_variant() {
        assert_eq!(error.kind(), kind, "kind mismatch for {error:?}");
        assert_eq!(error.code(), code, "code mismatch for {error:?}");
    }
}

#[test]
fn kinds_partition_the_variants_one_to_one() {
    let kinds: Vec<PluginErrorKind> = every_variant()
        .into_iter()
        .map(|(error, _, _)| error.kind())
        .collect();
    for (index, kind) in kinds.iter().enumerate() {
        assert!(
            !kinds[index + 1..].contains(kind),
            "kind {kind:?} is shared by two variants"
        );
    }
}

#[test]
fn retryability_tracks_transience_not_category_alone() {
    assert!(PluginError::network("timeout").is_retryable());
    assert!(PluginError::http_status(503, "https://h.test").is_retryable());
    assert!(PluginError::http_status(429, "https://h.test").is_retryable());
    assert!(!PluginError::http_status(404, "https://h.test").is_retryable());
    assert!(!PluginError::checksum_mismatch("a", "b").is_retryable());
    assert!(!PluginError::corrupt_archive("bad").is_retryable());
    assert!(!PluginError::path_traversal_denied("../x").is_retryable());
    assert!(!PluginError::invalid_version("local", "x", "bad").is_retryable());
}

#[test]
fn display_never_carries_credentials() {
    let leaky_url = format!("https://user:{CANARY}@registry.test/index.json?token={CANARY}");
    let errors = [
        PluginError::network(format!("Authorization: Bearer {CANARY}")),
        PluginError::http_status(401, &leaky_url),
        PluginError::protocol(format!("bad handshake with Bearer {CANARY}")),
        PluginError::corrupt_archive(format!("Cookie: session={CANARY}")),
        PluginError::disk_io("/tmp/x", format!("token={CANARY}")),
        PluginError::invalid_input("field", format!("secret={CANARY}")),
        PluginError::invalid_version("local", "1.2", format!("echoed Bearer {CANARY}")),
    ];

    for error in errors {
        let rendered = error.to_string();
        assert!(!rendered.contains(CANARY), "Display leaked: {rendered}");
        let debugged = format!("{error:?}");
        assert!(!debugged.contains(CANARY), "Debug leaked: {debugged}");
    }
}

#[test]
fn display_stays_actionable() {
    assert_eq!(
        PluginError::http_status(404, "https://registry.test/index.json").to_string(),
        "plugin request returned HTTP 404 for https://registry.test/index.json"
    );
    assert_eq!(
        PluginError::checksum_mismatch("sha256:aa11", "sha256:bb22").to_string(),
        "plugin checksum mismatch: expected sha256:aa11, got sha256:bb22"
    );
    assert!(PluginError::path_traversal_denied("../escape")
        .to_string()
        .contains("../escape"));
}

#[test]
fn registry_errors_map_onto_the_classification() {
    use RegistryError as R;

    let cases: Vec<(R, PluginErrorKind)> = vec![
        (
            R::Transport {
                namespace: "n".into(),
                message: "connection reset".into(),
            },
            PluginErrorKind::NetworkUnreachable,
        ),
        (
            R::OfflineWithoutCache {
                namespace: "n".into(),
                reason: "dns failure".into(),
            },
            PluginErrorKind::NetworkUnreachable,
        ),
        (
            R::HttpStatus {
                namespace: "n".into(),
                status: 500,
                url: "https://h.test/i.json".into(),
            },
            PluginErrorKind::HttpStatus,
        ),
        (
            R::DocumentTooLarge {
                namespace: "n".into(),
                limit: 10,
            },
            PluginErrorKind::ResponseTooLarge,
        ),
        (
            R::UnexpectedNotModified {
                namespace: "n".into(),
            },
            PluginErrorKind::Protocol,
        ),
        (
            R::InvalidNamespace {
                namespace: "N".into(),
                reason: "uppercase".into(),
            },
            PluginErrorKind::InvalidInput,
        ),
        (R::HomeNotResolved, PluginErrorKind::InvalidInput),
        (
            R::LocalSourceNotFound {
                path: PathBuf::from("/nowhere"),
            },
            PluginErrorKind::DiskIo,
        ),
        (
            R::Serialization {
                path: PathBuf::from("/m.json"),
                message: "eof".into(),
            },
            PluginErrorKind::CorruptState,
        ),
        (
            R::ClientBuild {
                message: "tls".into(),
            },
            PluginErrorKind::InvalidInput,
        ),
    ];

    for (registry, kind) in cases {
        let mapped: PluginError = registry.into();
        assert_eq!(mapped.kind(), kind, "mismatch for {mapped:?}");
    }
}

#[test]
fn registry_transport_errors_are_redacted_when_mapped() {
    let registry = RegistryError::Transport {
        namespace: "com.assetiweave.market".into(),
        message: format!("GET https://h.test/i.json?api_key={CANARY} failed"),
    };

    let mapped: PluginError = registry.into();

    assert!(!mapped.to_string().contains(CANARY), "mapping leaked");
    assert!(mapped.to_string().contains("com.assetiweave.market"));
}
