//! Namespace validation.
//!
//! A registry namespace doubles as a directory name under
//! `$ASSETIWEAVE_HOME/cache/plugin-registry/`, so it is validated with the same
//! whitelist the catalog already uses for package ids (`[a-z0-9-_.]`, no `.` /
//! `..`), extended with an edge rule so a namespace can never be read as a
//! hidden or option-like path segment.

use crate::error::RegistryError;

/// Longest accepted namespace, in bytes.
const MAX_NAMESPACE_LEN: usize = 128;

pub(crate) fn validate_namespace(namespace: &str) -> Result<(), RegistryError> {
    let reject = |reason: &str| {
        Err(RegistryError::InvalidNamespace {
            namespace: namespace.to_string(),
            reason: reason.to_string(),
        })
    };

    if namespace.trim().is_empty() {
        return reject("namespace must not be empty");
    }
    if namespace.len() > MAX_NAMESPACE_LEN {
        return reject("namespace must be at most 128 bytes");
    }
    if namespace == "." || namespace == ".." {
        return reject("namespace must not be a directory traversal segment");
    }
    if !namespace
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_' | '.'))
    {
        return reject("namespace may only contain [a-z0-9-_.]");
    }
    let edge_is_alphanumeric = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit();
    let first = namespace.chars().next().unwrap_or(' ');
    let last = namespace.chars().next_back().unwrap_or(' ');
    if !edge_is_alphanumeric(first) || !edge_is_alphanumeric(last) {
        return reject("namespace must start and end with a lowercase letter or digit");
    }
    Ok(())
}

#[cfg(test)]
#[path = "namespace_tests.rs"]
mod tests;
