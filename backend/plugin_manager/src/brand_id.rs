//! Brand-ID normalization primitive.
//!
//! Marketplace package ids were historically published under the GitHub-scoped
//! namespace `io.github.util6.*` and are now published under the brand namespace
//! `com.assetiweave.*`. The old id is still present in user databases, on disk
//! (installation directories) and in `plugins.json`, so **one** primitive owns
//! the rewrite and every migration path reuses it:
//!
//! | Consumer | How it uses these constants |
//! | --- | --- |
//! | SQLite migration | `replace(extension_id, LEGACY_ID_PREFIX, BRAND_ID_PREFIX)` |
//! | on-disk directory rename | `path.strip_prefix(LEGACY_ID_ROOT)` then re-join under the brand id |
//! | `plugins.json` (see [`crate::enabled_store`]) | [`normalize_plugin_id`] on read |
//!
//! The rule is a **prefix** rewrite, never a substring one:
//!
//! ```text
//! io.github.util6.<rest>  ->  com.assetiweave.<rest>
//! io.github.util6         ->  com.assetiweave
//! ```
//!
//! A match requires the legacy root to be followed by `.` or to end the id, so
//! `io.github.util6x.agent` and `com.example.io.github.util6.agent` are left
//! alone. Because the brand prefix is never itself the legacy prefix, applying
//! the rewrite twice is the same as applying it once.

use std::borrow::Cow;

/// Namespace the brand publishes under, with the trailing dot.
pub const BRAND_ID_PREFIX: &str = "com.assetiweave.";
/// Namespace the brand publishes under, without the trailing dot.
pub const BRAND_ID_ROOT: &str = "com.assetiweave";
/// Legacy GitHub-scoped namespace, with the trailing dot.
pub const LEGACY_ID_PREFIX: &str = "io.github.util6.";
/// Legacy GitHub-scoped namespace, without the trailing dot.
pub const LEGACY_ID_ROOT: &str = "io.github.util6";

/// Rewrites a legacy `io.github.util6.*` id to its `com.assetiweave.*` form.
///
/// Surrounding whitespace is trimmed. Ids that are already branded, belong to a
/// third party, or merely *contain* the legacy prefix are returned untouched, in
/// which case the result borrows the input. The rewrite is idempotent.
///
/// ```
/// use plugin_manager::normalize_plugin_id;
///
/// assert_eq!(
///     normalize_plugin_id("io.github.util6.antigravity-session"),
///     "com.assetiweave.antigravity-session"
/// );
/// assert_eq!(
///     normalize_plugin_id("com.assetiweave.antigravity-session"),
///     "com.assetiweave.antigravity-session"
/// );
/// ```
pub fn normalize_plugin_id(id: &str) -> Cow<'_, str> {
    let trimmed = id.trim();
    let Some(rest) = trimmed.strip_prefix(LEGACY_ID_ROOT) else {
        return borrow_untrimmed(id, trimmed);
    };
    if rest.is_empty() {
        return Cow::Owned(BRAND_ID_ROOT.to_string());
    }
    let Some(rest) = rest.strip_prefix('.') else {
        // `io.github.util6x.*` is a different publisher, not a legacy id.
        return borrow_untrimmed(id, trimmed);
    };
    Cow::Owned(format!("{BRAND_ID_PREFIX}{rest}"))
}

/// Whether `id` is exactly a legacy `io.github.util6` namespace reference.
///
/// Unlike [`normalize_plugin_id`] this performs no trimming: it answers the
/// literal question a migration shim asks before deciding to rename a directory
/// or rewrite a row.
pub fn is_legacy_brand_id(id: &str) -> bool {
    id.strip_prefix(LEGACY_ID_ROOT)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
}

fn borrow_untrimmed<'a>(original: &'a str, trimmed: &'a str) -> Cow<'a, str> {
    if original.len() == trimmed.len() {
        Cow::Borrowed(original)
    } else {
        Cow::Borrowed(trimmed)
    }
}

#[cfg(test)]
#[path = "brand_id_tests.rs"]
mod tests;
