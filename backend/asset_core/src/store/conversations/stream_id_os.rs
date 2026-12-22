//! Host OS username discovery for portable stream ID validation.
//!
//! Kept in the Store boundary layer so the Domain layer stays free of process
//! environment reads (ADR-0016 domain purity).

/// Reads the current host OS usernames from `USER` / `USERNAME`.
// Explicit host/env/process boundary (ADR-0029 T05).
#[allow(clippy::disallowed_methods)]
pub fn host_os_usernames() -> Vec<String> {
    ["USER", "USERNAME"]
        .into_iter()
        .filter_map(|key| std::env::var(key).ok())
        .collect()
}
