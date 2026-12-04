//! #339：市场读路径四态判定与来源三态的唯一实现测试。
//!
//! 这些用例只走纯函数接缝（无 DB、无网络、无环境变量），表驱动覆盖
//! 「四态 × 三种安装来源」，并钉住三条回归：只有 `remote > local` 才能产生
//! `UpdateAvailable`；开发态本地已是最新时 `update_available` 必须为假；
//! 版本字符串解析失败绝不凭空造出一个更新。

use super::*;
use chrono::TimeZone;

fn latest(version: &str) -> RemoteCatalog<'_> {
    RemoteCatalog::Latest(version)
}

fn decide(
    source: InstallSourceKind,
    installed: Option<&str>,
    remote: RemoteCatalog<'_>,
) -> MarketUpdate {
    decide_market_update(MarketUpdateInput {
        install_source: source,
        installed_version: installed,
        remote,
        pending_local_change: false,
    })
}

fn state_of(update: &MarketUpdate) -> &'static str {
    match update.status {
        UpdateStatus::UpToDate => "upToDate",
        UpdateStatus::UpdateAvailable { .. } => "updateAvailable",
        UpdateStatus::AheadOfRemote { .. } => "aheadOfRemote",
        UpdateStatus::Offline { .. } => "offline",
    }
}

#[test]
fn market_read_path_remote_ahead_is_the_only_source_of_an_update() {
    for source in [
        InstallSourceKind::Registry,
        InstallSourceKind::Developer,
        InstallSourceKind::Custom,
    ] {
        let update = decide(source, Some("1.2.3"), latest("1.3.0"));
        assert_eq!(
            update.status,
            UpdateStatus::UpdateAvailable {
                latest: Version::parse("1.3.0").expect("semver")
            },
            "{source:?}: remote > local is the one relationship that may offer an update"
        );
        assert!(update.update_available);
        assert!(!update.ahead_of_remote);
    }
}

#[test]
fn market_read_path_same_version_is_up_to_date_for_every_source() {
    for source in [
        InstallSourceKind::Registry,
        InstallSourceKind::Developer,
        InstallSourceKind::Custom,
    ] {
        let update = decide(source, Some("1.2.3"), latest("1.2.3"));
        assert_eq!(update.status, UpdateStatus::UpToDate, "{source:?}");
        assert!(!update.update_available, "{source:?}");
        assert!(!update.ahead_of_remote, "{source:?}");
    }
}

#[test]
fn market_read_path_developer_build_ahead_of_the_registry_never_offers_an_update() {
    // 回归：#339 要根治的正是「开发态已最新/领先，却提示从市场更新」。
    let update = decide(InstallSourceKind::Developer, Some("2.0.0"), latest("1.5.0"));
    assert_eq!(state_of(&update), "aheadOfRemote");
    assert_eq!(
        update.status,
        UpdateStatus::AheadOfRemote {
            local: Version::parse("2.0.0").expect("semver")
        }
    );
    assert!(
        !update.update_available,
        "a developer build newer than the registry must not advertise an update"
    );
    assert!(update.ahead_of_remote, "the UI still needs the领先 signal");
    assert!(
        update.status.is_actionable(),
        "ahead-of-remote is actionable, but as `keep mine`, not `update`"
    );
}

#[test]
fn market_read_path_build_metadata_never_fakes_an_update() {
    // `1.2.3+build.7` 与 `1.2.3` 在 SemVer 优先级上完全相同。
    // 老实现按字符串比较，于是开发态的 `+hash` 版本永远「可更新」。
    let update = decide(
        InstallSourceKind::Developer,
        Some("1.2.3+build.7"),
        latest("1.2.3"),
    );
    assert_eq!(state_of(&update), "upToDate");
    assert!(!update.update_available);
}

#[test]
fn market_read_path_unparsable_version_never_invents_an_update() {
    for (local, remote) in [
        ("1.2", "1.3.0"),
        ("1.2.3.4", "1.3.0"),
        ("1.2.3", "nightly"),
        ("not-a-version", "1.3.0"),
    ] {
        let update = decide(InstallSourceKind::Developer, Some(local), latest(remote));
        assert_eq!(
            state_of(&update),
            "upToDate",
            "{local} vs {remote}: a parse failure is not evidence of an update"
        );
        assert!(!update.update_available, "{local} vs {remote}");
    }
}

#[test]
fn market_read_path_offline_with_cache_is_a_distinct_state() {
    let cached_at = Utc.with_ymd_and_hms(2026, 11, 30, 8, 0, 0).unwrap();
    let update = decide(
        InstallSourceKind::Registry,
        Some("1.2.3"),
        RemoteCatalog::CachedOffline(cached_at),
    );
    assert_eq!(update.status, UpdateStatus::offline(cached_at));
    assert!(
        !update.update_available,
        "an offline catalog is never an update"
    );
    assert!(
        serde_json::to_value(&update.status).expect("serialize offline")["cachedAt"]
            .as_str()
            .is_some(),
        "the cache timestamp must reach the frontend"
    );
}

#[test]
fn market_read_path_without_a_remote_version_is_not_an_update() {
    for installed in [Some("1.2.3"), None] {
        let update = decide(
            InstallSourceKind::Registry,
            installed,
            RemoteCatalog::Unavailable,
        );
        assert_eq!(state_of(&update), "upToDate", "installed={installed:?}");
        assert!(!update.update_available);
    }
}

#[test]
fn market_read_path_pending_workspace_change_only_counts_for_workspace_sources() {
    let pending = |source| {
        decide_market_update(MarketUpdateInput {
            install_source: source,
            installed_version: Some("1.2.3"),
            remote: latest("1.2.3"),
            pending_local_change: true,
        })
    };

    let developer = pending(InstallSourceKind::Developer);
    assert!(
        developer.update_available,
        "a developer workspace with unpromoted content is an actionable change"
    );
    assert_eq!(
        developer.status,
        UpdateStatus::UpToDate,
        "the four-state verdict itself stays version-based"
    );

    for source in [InstallSourceKind::Registry, InstallSourceKind::Custom] {
        let update = pending(source);
        assert!(
            !update.update_available,
            "{source:?}: a stray managed-directory copy must not fabricate an update"
        );
    }
}

#[test]
fn market_read_path_install_source_maps_from_install_origin() {
    assert_eq!(
        InstallSourceKind::from_origin(ConversationAdapterPackageOrigin::ManagedRelease),
        InstallSourceKind::Registry
    );
    assert_eq!(
        InstallSourceKind::from_origin(ConversationAdapterPackageOrigin::BuiltIn),
        InstallSourceKind::Registry
    );
    for origin in [
        ConversationAdapterPackageOrigin::LocalDirectory,
        ConversationAdapterPackageOrigin::DevOverride,
    ] {
        assert_eq!(
            InstallSourceKind::from_origin(origin),
            InstallSourceKind::Developer,
            "{origin:?} is a developer workspace"
        );
    }
    for origin in [
        ConversationAdapterPackageOrigin::GitRef,
        ConversationAdapterPackageOrigin::LegacyExternal,
    ] {
        assert_eq!(
            InstallSourceKind::from_origin(origin),
            InstallSourceKind::Custom,
            "{origin:?} is an external import"
        );
    }
}

#[test]
fn market_read_path_state_labels_match_the_plugin_manager_wire_tags() {
    // 四个状态字符串是前端绑定的契约：必须与 plugin_manager 的 serde tag 一致，
    // 不允许两处各自发明一套拼写。
    let cases = [
        (UpdateStatus::UpToDate, "upToDate"),
        (
            UpdateStatus::UpdateAvailable {
                latest: Version::parse("1.3.0").unwrap(),
            },
            "updateAvailable",
        ),
        (
            UpdateStatus::AheadOfRemote {
                local: Version::parse("2.0.0").unwrap(),
            },
            "aheadOfRemote",
        ),
        (
            UpdateStatus::offline(Utc.with_ymd_and_hms(2026, 11, 30, 8, 0, 0).unwrap()),
            "offline",
        ),
    ];
    for (status, expected) in cases {
        let wire = serde_json::to_value(status).expect("serialize status");
        assert_eq!(wire["state"], expected);
    }
}
