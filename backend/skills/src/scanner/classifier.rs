use crate::catalog::{AssetFormat, AssetKind, Source};
use std::path::Path;

pub(super) fn classify_asset(
    source: &Source,
    path: &Path,
    relative_path: &str,
    format: AssetFormat,
) -> AssetKind {
    let context = super::detector::DetectionCtx {
        relative_path,
        format,
    };
    if let Some((_, _, detection)) = super::detector::detect(&context) {
        return detection.kind;
    }
    if let Some(default_kind) = source.default_kind {
        return default_kind;
    }
    if path.extension().and_then(|extension| extension.to_str()) == Some("md") {
        return AssetKind::Custom;
    }
    AssetKind::Unclassified
}

pub(super) fn detect_format(path: &Path) -> AssetFormat {
    let extension = path
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or("");
    crate::catalog::detect_format_from_extension(extension)
}
