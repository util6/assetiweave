//! `provider market` 双模式契约（#381）。

use super::*;
use crate::view_models::provider::test_support::{catalog, distribution, market_entry};
use agent_providers::{AcpMarketEntry, AcpMarketSourceState, RuntimeForm};
use plugin_manager::UpdateStatus;

fn human(view: &MarketListViewModel) -> String {
    let ctx = OutputContext::new(crate::args::OutputFormat::Table, false, false);
    let mut buffer: Vec<u8> = Vec::new();
    view.render_human(&mut buffer, &ctx).expect("render");
    String::from_utf8(buffer).expect("utf8")
}

fn installed_entry(id: &str, update: UpdateStatus) -> AcpMarketEntry {
    let mut entry = market_entry(id, vec![distribution(RuntimeForm::Npx, true)]);
    entry.installed = true;
    entry.managed = true;
    entry.local_version = Some("1.0.0".to_string());
    entry.update = Some(update);
    entry
}

#[test]
fn market_projects_update_verdicts_to_stable_codes() {
    let offline_at = chrono::Utc::now();
    let entries = vec![
        installed_entry("up-to-date", UpdateStatus::UpToDate),
        installed_entry(
            "behind",
            UpdateStatus::UpdateAvailable {
                latest: semver_like("2.0.0"),
            },
        ),
        installed_entry("cached", UpdateStatus::offline(offline_at)),
        market_entry("fresh", Vec::new()),
    ];
    let view =
        MarketListViewModel::from_catalog(&catalog(entries, AcpMarketSourceState::Remote), false);
    let labels: Vec<&str> = view.entries.iter().map(|entry| entry.update).collect();
    assert_eq!(
        labels,
        ["up_to_date", "update_available", "offline", "unknown"]
    );
}

fn semver_like(raw: &str) -> semver::Version {
    raw.parse().expect("semver")
}

#[test]
fn market_filters_by_query_and_distribution() {
    let entries = vec![
        market_entry(
            "mock-acp",
            vec![distribution(RuntimeForm::BinaryArchive, true)],
        ),
        market_entry("npx-acp", vec![distribution(RuntimeForm::Npx, true)]),
    ];
    let catalog = catalog(entries, AcpMarketSourceState::Remote);

    let by_query = MarketListViewModel::from_catalog(&catalog, false).filtered(Some("MOCK"), None);
    assert_eq!(by_query.entries.len(), 1);
    assert_eq!(by_query.entries[0].id, "mock-acp");

    let by_form = MarketListViewModel::from_catalog(&catalog, false).filtered(None, Some("npx"));
    assert_eq!(by_form.entries.len(), 1);
    assert_eq!(by_form.entries[0].id, "npx-acp");

    let unmatched =
        MarketListViewModel::from_catalog(&catalog, false).filtered(Some("nothing"), None);
    assert!(unmatched.entries.is_empty());
}

#[test]
fn forced_offline_reads_are_reported_as_offline() {
    let view = MarketListViewModel::from_catalog(
        &catalog(
            vec![market_entry("mock-acp", Vec::new())],
            AcpMarketSourceState::Remote,
        ),
        true,
    );
    assert!(view.offline);
    assert_eq!(view.source, "remote");
}

#[test]
fn market_human_output_has_a_table_and_a_next_step() {
    let view = MarketListViewModel::from_catalog(
        &catalog(
            vec![market_entry(
                "mock-acp",
                vec![distribution(RuntimeForm::BinaryArchive, true)],
            )],
            AcpMarketSourceState::CachedOffline,
        ),
        false,
    );
    let text = human(&view);
    assert!(text.contains("ACP market: cached_offline"), "{text}");
    assert!(text.contains("Total: 1 marketplace entries"), "{text}");
    assert!(
        text.contains("aiwc provider install mock-acp --dry-run"),
        "{text}"
    );
}

#[test]
fn market_json_contract_is_stable() {
    let view = MarketListViewModel::from_catalog(
        &catalog(
            vec![market_entry(
                "mock-acp",
                vec![distribution(RuntimeForm::Npx, true)],
            )],
            AcpMarketSourceState::Remote,
        ),
        false,
    );
    let json = view.to_json_data();
    let mut keys: Vec<&str> = json
        .as_object()
        .expect("object")
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "count",
            "entries",
            "fetchedAt",
            "notice",
            "offline",
            "source"
        ]
    );

    let entry = &json["entries"][0];
    let mut entry_keys: Vec<&str> = entry
        .as_object()
        .expect("entry object")
        .keys()
        .map(String::as_str)
        .collect();
    entry_keys.sort_unstable();
    assert_eq!(
        entry_keys,
        [
            "description",
            "distributions",
            "id",
            "installed",
            "localVersion",
            "managed",
            "name",
            "update",
            "version"
        ]
    );

    let form = &entry["distributions"][0];
    let mut form_keys: Vec<&str> = form
        .as_object()
        .expect("distribution object")
        .keys()
        .map(String::as_str)
        .collect();
    form_keys.sort_unstable();
    assert_eq!(
        form_keys,
        ["archive", "available", "kind", "package", "platforms"]
    );
}

#[test]
fn market_entry_detail_wraps_the_same_entry_shape() {
    let entry = market_entry(
        "mock-acp",
        vec![distribution(RuntimeForm::BinaryArchive, true)],
    );
    let view = MarketEntryViewModel {
        entry: MarketEntryView::from_entry(&entry),
    };
    let json = view.to_json_data();
    assert_eq!(json["entry"]["id"], "mock-acp");
    let ctx = OutputContext::new(crate::args::OutputFormat::Table, false, false);
    let mut buffer: Vec<u8> = Vec::new();
    view.render_human(&mut buffer, &ctx).expect("render");
    let text = String::from_utf8(buffer).expect("utf8");
    assert!(text.contains("Distributions"), "{text}");
    assert!(
        text.contains("aiwc provider install mock-acp --dry-run"),
        "{text}"
    );
}

#[test]
fn refresh_view_reports_count_and_source() {
    let view = MarketRefreshViewModel::from_catalog(&catalog(
        vec![market_entry("a", Vec::new()), market_entry("b", Vec::new())],
        AcpMarketSourceState::Revalidated,
    ));
    let json = view.to_json_data();
    assert_eq!(json["count"], 2);
    assert_eq!(json["source"], "revalidated");
    assert_eq!(json["offline"], false);
}
