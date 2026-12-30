use std::path::Path;

use super::{ExtensionError, InspectedPackage, PackageKind};

/// Domain-specific package interpretation stays outside the kernel.
pub trait DomainPackageSystem: Send + Sync {
    fn kind(&self) -> PackageKind;
    fn inspect(&self, dir: &Path) -> Result<InspectedPackage, ExtensionError>;
}
