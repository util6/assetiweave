use asset_core::contracts::{InfraError, InfraResult};
use globset::{Glob, GlobSet, GlobSetBuilder};

pub(super) fn build_glob_set(patterns: &[String], fallback: &[&str]) -> InfraResult<GlobSet> {
    let mut builder = GlobSetBuilder::new();
    let effective: Vec<String> = if patterns.is_empty() {
        fallback
            .iter()
            .map(|pattern| (*pattern).to_string())
            .collect()
    } else {
        patterns.to_vec()
    };
    for pattern in effective {
        builder.add(Glob::new(&pattern).map_err(InfraError::external)?);
    }
    builder.build().map_err(InfraError::external)
}
