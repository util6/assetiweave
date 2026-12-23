//! Read-only cross-domain ports exposed by the system domain.

use super::error_view::AppErrorView;
use std::collections::HashSet;

#[async_trait::async_trait]
pub trait MemoryReferencePort: Send + Sync {
    async fn referenced_session_ids(&self) -> Result<HashSet<String>, AppErrorView>;
}

#[async_trait::async_trait]
pub trait SourceRootLookupPort: Send + Sync {
    async fn list_registered_repo_roots(&self) -> Result<Vec<String>, AppErrorView>;
}
