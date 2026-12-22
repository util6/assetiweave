//! Shared physical mount-state labels, issue predicates and table cell styling.

use crate::render::kit::{self, Tone};
use asset_service::skills::{AssetMountStatus, PhysicalMountStateDto};
use comfy_table::Cell;

/// Stable snake_case label for a physical mount state (JSON contract value).
pub(crate) fn physical_state_label(state: PhysicalMountStateDto) -> &'static str {
    match state {
        PhysicalMountStateDto::Mounted => "mounted",
        PhysicalMountStateDto::NotMounted => "not_mounted",
        PhysicalMountStateDto::Conflict => "conflict",
        PhysicalMountStateDto::Broken => "broken",
    }
}

/// Whether a serialized physical mount state represents a conflict/broken issue.
pub(crate) fn mount_state_is_issue(state: &str) -> bool {
    matches!(state, "conflict" | "broken")
}

/// Whether a physical mount status snapshot represents an issue.
pub(crate) fn status_is_issue(status: &AssetMountStatus) -> bool {
    mount_state_is_issue(physical_state_label(status.state))
}

/// Consistent human-table styling for physical mount states.
pub(crate) fn state_cell(state: &str) -> Cell {
    match state {
        "mounted" => kit::status_cell(state, Tone::Ok),
        "conflict" | "broken" => kit::status_cell(state, Tone::Error),
        _ => kit::status_cell(state, Tone::Neutral),
    }
}
